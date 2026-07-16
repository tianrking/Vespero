use std::{path::Path, process::Stdio, time::Duration};

use anyhow::{Context, bail};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tracing::{info, warn};

use crate::{
    egress::EgressRoute,
    model::{ActiveEgress, ConnectionPhase, ProviderId},
    store::{AppState, save_runtime, unix_now},
    transition::{TransitionTicket, is_cancelled},
};

#[derive(Default)]
pub struct TorRuntime {
    child: Option<Child>,
    country: Option<String>,
}

pub async fn start_tor_locked(
    state: &AppState,
    requested_country: Option<&str>,
    ticket: &mut TransitionTicket,
) -> anyhow::Result<()> {
    let country = normalize_country(requested_country)?;
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::StoppingPrevious,
            12,
            "Stopping the previous Tor session",
        )
        .await;
    stop_tor_locked(state).await?;
    if ticket.is_cancelled() {
        return Err(ticket.cancellation_error());
    }
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::Preparing,
            24,
            "Preparing the Tor client",
        )
        .await;

    if let Err(err) = tokio::fs::create_dir_all(state.cfg.tor_dir()).await {
        let err = anyhow::Error::from(err).context("create Tor data directory");
        fail(state, err.to_string(), country, ticket.id()).await;
        return Err(err);
    }
    let torrc = render_torrc(
        &state.cfg.tor_dir(),
        &state.cfg.tor_socks_addr.to_string(),
        country.as_deref(),
    );
    if let Err(err) = tokio::fs::write(state.cfg.torrc_file(), torrc).await {
        let err = anyhow::Error::from(err).context("write Tor configuration");
        fail(state, err.to_string(), country, ticket.id()).await;
        return Err(err);
    }

    if ticket.is_cancelled() {
        return Err(ticket.cancellation_error());
    }
    state
        .transition_progress(ticket.id(), ConnectionPhase::Starting, 34, "Starting Tor")
        .await;

    let child_result = Command::new(&state.cfg.tor_cmd)
        .arg("-f")
        .arg(state.cfg.torrc_file())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("failed to spawn Tor command: {}", state.cfg.tor_cmd));
    let mut child = match child_result {
        Ok(child) => child,
        Err(err) => {
            fail(state, err.to_string(), country.clone(), ticket.id()).await;
            return Err(err);
        }
    };

    if let Some(stderr) = child.stderr.take() {
        let stderr_state = state.clone();
        tokio::spawn(async move {
            let mut stderr_lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = stderr_lines.next_line().await {
                warn!(target: "tor", "{line}");
                stderr_state.log("WARNING", "tor", line).await;
            }
        });
    }

    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            terminate_child(&mut child).await.ok();
            let err = anyhow::anyhow!("Tor stdout was not captured");
            fail(state, err.to_string(), country, ticket.id()).await;
            return Err(err);
        }
    };
    let mut lines = BufReader::new(stdout).lines();
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::Connecting,
            40,
            "Bootstrapping the Tor circuit",
        )
        .await;
    let ready = timeout(state.cfg.tor_bootstrap_timeout, async {
        loop {
            let line = tokio::select! {
                _ = ticket.cancelled() => return Err(ticket.cancellation_error()),
                line = lines.next_line() => line?,
            };
            let Some(line) = line else {
                bail!("Tor exited before bootstrap completed");
            };
            info!(target: "tor", "{line}");
            let lower = line.to_ascii_lowercase();
            if let Some(percent) = tor_bootstrap_percent(&lower) {
                let overall = 40 + (percent.min(100) * 52 / 100) as u8;
                state
                    .transition_progress(
                        ticket.id(),
                        ConnectionPhase::Connecting,
                        overall,
                        format!("Tor bootstrap {percent}%"),
                    )
                    .await;
            }
            if lower.contains("bootstrapped 100%") {
                return anyhow::Ok(());
            }
            if lower.contains("[err]")
                || lower.contains("failed to parse/validate config")
                || lower.contains("failed to bind")
            {
                bail!("Tor failed: {line}");
            }
        }
    })
    .await;

    match ready {
        Ok(Ok(())) => {
            state
                .transition_progress(
                    ticket.id(),
                    ConnectionPhase::Verifying,
                    94,
                    "Verifying the Tor SOCKS upstream",
                )
                .await;
            if ticket.is_cancelled() {
                terminate_child(&mut child).await.ok();
                return Err(ticket.cancellation_error());
            }
            let Some(_commit_guard) = state.transitions.guard_current(ticket.id()).await else {
                terminate_child(&mut child).await.ok();
                return Err(ticket.cancellation_error());
            };
            let exit_state = state.clone();
            let session_id = ticket.id();
            tokio::spawn(async move {
                while let Ok(Some(line)) = lines.next_line().await {
                    info!(target: "tor", "{line}");
                }
                warn!(target: "tor", "Tor process exited; blocking new relay connections");
                crate::egress::block_if_active_session(
                    &exit_state,
                    ProviderId::Tor,
                    session_id,
                    "Tor · unavailable".to_string(),
                    "Tor exited; select another egress".to_string(),
                )
                .await;
            });

            {
                let mut runtime = state.tor.lock().await;
                runtime.child = Some(child);
                runtime.country = country.clone();
            }
            *state.egress_route.write().await = EgressRoute::Socks5 {
                server: state.cfg.tor_socks_addr,
            };
            let label = country
                .as_deref()
                .map(|code| format!("Tor · {code}"))
                .unwrap_or_else(|| "Tor · Automatic".to_string());
            {
                let mut runtime = state.runtime.write().await;
                runtime.active_node_id = None;
                runtime.connecting = false;
                runtime.active_egress = ActiveEgress {
                    provider: ProviderId::Tor,
                    label: label.clone(),
                    country,
                    node_id: None,
                    since: unix_now(),
                };
                runtime.egress_ready = true;
                runtime.last_message = format!("{label} is active");
                runtime.last_diagnosis = None;
                save_runtime(&state.cfg, &runtime).await.ok();
            }
            state.log("INFO", "tor", format!("{label} is active")).await;
            Ok(())
        }
        Ok(Err(err)) if is_cancelled(&err) => {
            terminate_child(&mut child).await.ok();
            state.log("INFO", "tor", "Tor bootstrap cancelled").await;
            Err(err)
        }
        Ok(Err(err)) => {
            terminate_child(&mut child).await.ok();
            fail(state, err.to_string(), country, ticket.id()).await;
            Err(err)
        }
        Err(_) => {
            terminate_child(&mut child).await.ok();
            let message = format!(
                "Tor bootstrap timed out after {}s",
                state.cfg.tor_bootstrap_timeout.as_secs()
            );
            fail(state, message.clone(), country, ticket.id()).await;
            bail!(message)
        }
    }
}

pub async fn stop_tor_locked(state: &AppState) -> anyhow::Result<()> {
    let mut child = {
        let mut runtime = state.tor.lock().await;
        runtime.country = None;
        runtime.child.take()
    };
    if let Some(child) = child.as_mut() {
        terminate_child(child).await?;
    }
    Ok(())
}

async fn terminate_child(child: &mut Child) -> anyhow::Result<()> {
    if child.try_wait()?.is_none() {
        child.start_kill().context("signal Tor process")?;
        timeout(Duration::from_secs(5), child.wait())
            .await
            .context("timed out waiting for Tor to exit")??;
    }
    Ok(())
}

async fn fail(state: &AppState, message: String, country: Option<String>, operation_id: u64) {
    warn!(target: "tor", "{message}");
    let Some(_commit_guard) = state.transitions.guard_current(operation_id).await else {
        return;
    };
    *state.egress_route.write().await = EgressRoute::Blocked {
        reason: message.clone(),
    };
    {
        let mut runtime = state.runtime.write().await;
        runtime.connecting = false;
        runtime.active_node_id = None;
        runtime.active_egress = ActiveEgress {
            provider: ProviderId::Tor,
            label: country
                .as_deref()
                .map(|code| format!("Tor · {code}"))
                .unwrap_or_else(|| "Tor · Automatic".to_string()),
            country,
            node_id: None,
            since: unix_now(),
        };
        runtime.egress_ready = false;
        runtime.last_message = message.clone();
        save_runtime(&state.cfg, &runtime).await.ok();
    }
    state.log("ERROR", "tor", message).await;
}

pub(crate) fn normalize_country(country: Option<&str>) -> anyhow::Result<Option<String>> {
    let Some(country) = country.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if country.len() != 2 || !country.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        bail!("Tor country must be a two-letter ISO 3166-1 code");
    }
    Ok(Some(country.to_ascii_uppercase()))
}

fn render_torrc(data_dir: &Path, socks_addr: &str, country: Option<&str>) -> String {
    let data_dir = data_dir
        .to_string_lossy()
        .replace('\\', "/")
        .replace('"', "\\\"");
    let mut text = format!(
        "ClientOnly 1\nAvoidDiskWrites 1\nSafeLogging 1\nDataDirectory \"{data_dir}\"\nSocksPort {socks_addr}\nLog notice stdout\n"
    );
    if let Some(country) = country {
        text.push_str(&format!("ExitNodes {{{country}}}\nStrictNodes 1\n"));
    }
    text
}

fn tor_bootstrap_percent(line: &str) -> Option<u16> {
    let line = line.to_ascii_lowercase();
    let marker = "bootstrapped ";
    let start = line.find(marker)? + marker.len();
    let end = line[start..].find('%')? + start;
    line[start..end].trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{normalize_country, render_torrc, tor_bootstrap_percent};
    use std::path::Path;

    #[test]
    fn country_codes_are_normalized_and_validated() {
        assert_eq!(
            normalize_country(Some(" de ")).unwrap().as_deref(),
            Some("DE")
        );
        assert_eq!(normalize_country(Some("")).unwrap(), None);
        assert!(normalize_country(Some("deu")).is_err());
        assert!(normalize_country(Some("d1")).is_err());
    }

    #[test]
    fn torrc_only_pins_an_exit_when_requested() {
        let automatic = render_torrc(Path::new("/tmp/vespero"), "127.0.0.1:19050", None);
        assert!(!automatic.contains("ExitNodes"));
        let pinned = render_torrc(Path::new("/tmp/vespero"), "127.0.0.1:19050", Some("JP"));
        assert!(pinned.contains("ExitNodes {JP}"));
        assert!(pinned.contains("StrictNodes 1"));
    }

    #[test]
    fn bootstrap_percentage_is_extracted_from_tor_logs() {
        assert_eq!(
            tor_bootstrap_percent(
                "Bootstrapped 45% (requesting_descriptors): Asking for relay descriptors"
            ),
            Some(45)
        );
        assert_eq!(tor_bootstrap_percent("unrelated log line"), None);
    }
}
