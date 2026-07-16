use std::{path::PathBuf, time::Duration};

use anyhow::{Context, bail};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tracing::{info, warn};

use crate::{
    egress::EgressRoute,
    model::{ActiveEgress, ConnectionPhase, Node, NodeStatus, ProviderId},
    selection,
    store::{AppState, save_nodes, save_runtime, unix_now},
    transition::{TransitionTicket, is_cancelled},
};

#[derive(Default)]
pub struct OpenVpnRuntime {
    child: Option<Child>,
    config_file: Option<PathBuf>,
}

pub(crate) async fn connect_node_locked(
    state: &AppState,
    node_id: &str,
    ticket: &mut TransitionTicket,
) -> anyhow::Result<String> {
    let node = {
        let nodes = state.nodes.read().await;
        nodes
            .iter()
            .find(|n| n.id == node_id)
            .cloned()
            .with_context(|| format!("node not found: {node_id}"))?
    };

    state
        .log("INFO", "openvpn", format!("connecting {node_id}"))
        .await;
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::StoppingPrevious,
            12,
            "Stopping the previous OpenVPN session",
        )
        .await;
    stop_openvpn_locked(state)
        .await
        .context("stop previous OpenVPN session")?;
    if ticket.is_cancelled() {
        return Err(ticket.cancellation_error());
    }
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::Preparing,
            24,
            format!("Preparing VPNGate route {node_id}"),
        )
        .await;
    let config_file = state.cfg.configs_dir().join(format!("{}.conf", node.id));
    if let Err(err) = tokio::fs::write(&config_file, &node.config_text).await {
        let err = anyhow::Error::from(err).context("write OpenVPN configuration");
        mark_failed(state, &node, err.to_string(), ticket.id()).await;
        return Err(err);
    }

    cleanup_stale_managed_process(state).await?;
    cleanup_tunnel_device(state).await;
    if ticket.is_cancelled() {
        return Err(ticket.cancellation_error());
    }
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::Starting,
            34,
            "Starting OpenVPN",
        )
        .await;

    let mut child = match spawn_openvpn(state, &config_file).await {
        Ok(child) => child,
        Err(err) => {
            mark_failed(state, &node, err.to_string(), ticket.id()).await;
            return Err(err);
        }
    };
    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            terminate_child(state, &mut child).await.ok();
            let err = anyhow::anyhow!("openvpn stdout not captured");
            mark_failed(state, &node, err.to_string(), ticket.id()).await;
            return Err(err);
        }
    };
    let mut lines = BufReader::new(stdout).lines();
    let mut tail: Vec<String> = Vec::new();
    let deadline = state.cfg.connect_timeout;
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::Connecting,
            42,
            format!("Connecting to {}:{}", node.remote_host, node.remote_port),
        )
        .await;
    let ready = timeout(deadline, async {
        loop {
            let line = tokio::select! {
                _ = ticket.cancelled() => return Err(ticket.cancellation_error()),
                line = lines.next_line() => line?,
            };
            let Some(line) = line else {
                bail!("openvpn exited before initialization");
            };
            let lower = line.to_ascii_lowercase();
            info!(target: "openvpn", "{line}");
            if tail.len() >= 24 {
                tail.remove(0);
            }
            tail.push(line.clone());
            if let Some((phase, percent, message)) = openvpn_milestone(&lower) {
                state
                    .transition_progress(ticket.id(), phase, percent, message)
                    .await;
            }
            if lower.contains("initialization sequence completed") {
                return anyhow::Ok(());
            }
            if lower.contains("auth_failed")
                || lower.contains("authentication failed")
                || lower.contains("cannot open tun")
                || lower.contains("cannot allocate tun")
                || lower.contains("fatal error")
            {
                bail!("openvpn failed: {line}");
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
                    "Installing and verifying the tunnel route",
                )
                .await;
            if let Err(err) = setup_policy_routing(&state.cfg.tunnel_device).await {
                terminate_child(state, &mut child).await.ok();
                mark_failed(state, &node, err.to_string(), ticket.id()).await;
                return Err(err);
            }
            if ticket.is_cancelled() {
                terminate_child(state, &mut child).await.ok();
                cleanup_policy_routing().await.ok();
                cleanup_tunnel_device(state).await;
                return Err(ticket.cancellation_error());
            }

            // Make the interface available to the local relay only while this
            // transition is still current. Runtime status remains not-ready,
            // so the route is not committed until a real public request has
            // passed through the tunnel.
            {
                let Some(_route_guard) = state.transitions.guard_current(ticket.id()).await else {
                    terminate_child(state, &mut child).await.ok();
                    cleanup_policy_routing().await.ok();
                    cleanup_tunnel_device(state).await;
                    return Err(ticket.cancellation_error());
                };
                *state.egress_route.write().await = EgressRoute::Interface {
                    device: state.cfg.tunnel_device.clone(),
                    dns_over_tunnel: state.cfg.dns_over_tun,
                    dns_server: state.cfg.dns_server.clone(),
                };
            }
            state
                .transition_progress(
                    ticket.id(),
                    ConnectionPhase::Verifying,
                    96,
                    "Checking the public exit through the tunnel",
                )
                .await;
            let verified_exit = tokio::select! {
                _ = ticket.cancelled() => Err(ticket.cancellation_error()),
                result = selection::check_exit_ip(state) => result,
            };
            let exit_ip = match verified_exit {
                Ok((ip, _latency_ms)) => ip,
                Err(err) if is_cancelled(&err) => {
                    terminate_child(state, &mut child).await.ok();
                    cleanup_policy_routing().await.ok();
                    cleanup_tunnel_device(state).await;
                    return Err(err);
                }
                Err(err) => {
                    terminate_child(state, &mut child).await.ok();
                    cleanup_policy_routing().await.ok();
                    cleanup_tunnel_device(state).await;
                    let message = format!("tunnel exit verification failed: {err}");
                    mark_failed(state, &node, message.clone(), ticket.id()).await;
                    return Err(anyhow::anyhow!(message));
                }
            };

            let Some(_commit_guard) = state.transitions.guard_current(ticket.id()).await else {
                terminate_child(state, &mut child).await.ok();
                cleanup_policy_routing().await.ok();
                cleanup_tunnel_device(state).await;
                return Err(ticket.cancellation_error());
            };
            let health_tx = state.tunnel_health_tx.clone();
            let exit_state = state.clone();
            tokio::spawn(async move {
                while let Ok(Some(line)) = lines.next_line().await {
                    info!(target: "openvpn", "{line}");
                }
                // OpenVPN exited on its own → the tunnel is down. Notify the
                // watchdog so it can fail over to a healthy node.
                let _ = health_tx.send(false);
                exit_state
                    .log("WARNING", "openvpn", "tunnel process exited")
                    .await;
            });

            let _ = state.tunnel_health_tx.send(true);

            {
                let mut guard = state.openvpn.lock().await;
                guard.child = Some(child);
                guard.config_file = Some(config_file);
            }

            {
                let mut nodes = state.nodes.write().await;
                for item in nodes.iter_mut() {
                    if item.id == node.id {
                        item.status = NodeStatus::Active;
                        item.last_error = None;
                    } else if matches!(item.status, NodeStatus::Active) {
                        item.status = NodeStatus::New;
                    }
                }
                save_nodes(&state.cfg, &nodes).await.ok();
            }

            {
                let mut runtime = state.runtime.write().await;
                runtime.active_node_id = Some(node.id.clone());
                runtime.active_egress = ActiveEgress {
                    provider: ProviderId::Vpngate,
                    label: format!("VPNGate · {}", node.country_short),
                    country: Some(node.country_short.clone()),
                    node_id: Some(node.id.clone()),
                    since: unix_now(),
                };
                runtime.connecting = false;
                runtime.egress_ready = true;
                runtime.last_message = format!("connected {}", node.id);
                runtime.last_diagnosis = None;
                save_runtime(&state.cfg, &runtime).await.ok();
            }
            state
                .log(
                    "INFO",
                    "openvpn",
                    format!("connected {} with verified exit {exit_ip}", node.id),
                )
                .await;

            Ok(format!("connected {}", node.id))
        }
        Ok(Err(err)) if is_cancelled(&err) => {
            terminate_child(state, &mut child).await.ok();
            cleanup_policy_routing().await.ok();
            cleanup_tunnel_device(state).await;
            state
                .log(
                    "INFO",
                    "openvpn",
                    format!("cancelled connection to {node_id}"),
                )
                .await;
            Err(err)
        }
        Ok(Err(err)) => {
            terminate_child(state, &mut child).await.ok();
            cleanup_tunnel_device(state).await;
            set_failure_diagnosis(state, &tail, ticket.id()).await;
            mark_failed(state, &node, err.to_string(), ticket.id()).await;
            Err(err)
        }
        Err(_) => {
            terminate_child(state, &mut child).await.ok();
            cleanup_tunnel_device(state).await;
            let msg = format!("openvpn timeout after {}s", deadline.as_secs());
            set_failure_diagnosis(state, &tail, ticket.id()).await;
            mark_failed(state, &node, msg.clone(), ticket.id()).await;
            bail!(msg)
        }
    }
}

/// P2-3: attach a categorized diagnosis (derived from the OpenVPN log tail) to
/// the runtime status so the UI can show an actionable hint instead of a raw
/// error string.
async fn set_failure_diagnosis(state: &AppState, tail: &[String], operation_id: u64) {
    let diag = crate::diagnostics::diagnose_openvpn_failure(&tail.join("\n"));
    let Some(_commit_guard) = state.transitions.guard_current(operation_id).await else {
        return;
    };
    let mut runtime = state.runtime.write().await;
    runtime.last_diagnosis = Some(diag);
    let _ = save_runtime(&state.cfg, &runtime).await;
}

/// Stop the active OpenVPN session assuming the caller already holds the
/// connect lock (used by `connect_node` before starting a fresh session).
pub(crate) async fn stop_openvpn_locked(state: &AppState) -> anyhow::Result<()> {
    let _ = state.tunnel_health_tx.send(false);
    cleanup_policy_routing().await.ok();
    let (mut child, config_file) = {
        let mut guard = state.openvpn.lock().await;
        (guard.child.take(), guard.config_file.take())
    };
    if let Some(child) = child.as_mut() {
        terminate_child(state, child).await?;
    }
    cleanup_stale_managed_process(state).await?;
    cleanup_tunnel_device(state).await;
    if let Some(path) = config_file {
        tokio::fs::remove_file(path).await.ok();
    }
    {
        let mut nodes = state.nodes.write().await;
        for item in nodes.iter_mut() {
            if matches!(item.status, NodeStatus::Active) {
                item.status = NodeStatus::New;
            }
        }
        save_nodes(&state.cfg, &nodes).await.ok();
    }

    Ok(())
}

async fn spawn_openvpn(state: &AppState, config_file: &PathBuf) -> anyhow::Result<Child> {
    let mut cmd = Command::new(&state.cfg.openvpn_cmd);
    cmd.arg("--config")
        .arg(config_file)
        .arg("--dev")
        .arg(&state.cfg.tunnel_device)
        .arg("--dev-type")
        .arg("tun")
        .arg("--route-nopull")
        .arg("--pull-filter")
        .arg("ignore")
        .arg("route-ipv6")
        .arg("--pull-filter")
        .arg("ignore")
        .arg("ifconfig-ipv6")
        .arg("--route-delay")
        .arg("2")
        .arg("--connect-retry-max")
        .arg("1")
        .arg("--connect-timeout")
        .arg("15")
        .arg("--auth-user-pass")
        .arg(state.cfg.auth_file())
        .arg("--auth-nocache")
        .arg("--writepid")
        .arg(state.cfg.openvpn_pid_file())
        .arg("--data-ciphers")
        .arg("AES-128-CBC:AES-256-GCM:AES-128-GCM:CHACHA20-POLY1305")
        .arg("--verb")
        .arg("3")
        .kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit());

    cmd.spawn().context("failed to spawn openvpn")
}

async fn terminate_child(state: &AppState, child: &mut Child) -> anyhow::Result<()> {
    if child.try_wait()?.is_none() {
        child.start_kill().context("signal OpenVPN process")?;
        timeout(Duration::from_secs(5), child.wait())
            .await
            .context("timed out waiting for OpenVPN to exit")??;
    }
    tokio::fs::remove_file(state.cfg.openvpn_pid_file())
        .await
        .ok();
    Ok(())
}

#[cfg(target_os = "linux")]
async fn cleanup_stale_managed_process(state: &AppState) -> anyhow::Result<()> {
    let pid_file = state.cfg.openvpn_pid_file();
    let Ok(text) = tokio::fs::read_to_string(&pid_file).await else {
        return Ok(());
    };
    let pid: u32 = match text.trim().parse() {
        Ok(pid) => pid,
        Err(_) => {
            tokio::fs::remove_file(pid_file).await.ok();
            return Ok(());
        }
    };
    let proc_dir = PathBuf::from(format!("/proc/{pid}"));
    if tokio::fs::metadata(&proc_dir).await.is_err() {
        tokio::fs::remove_file(pid_file).await.ok();
        return Ok(());
    }
    let command = tokio::fs::read(proc_dir.join("cmdline")).await?;
    let command = String::from_utf8_lossy(&command).replace('\0', " ");
    let config_root = state.cfg.configs_dir().to_string_lossy().to_string();
    if !command.contains("openvpn")
        || !command.contains(&state.cfg.tunnel_device)
        || !command.contains(&config_root)
    {
        bail!("refusing to stop pid {pid}: OpenVPN pid file is not owned by Véspero");
    }
    state
        .log(
            "WARNING",
            "openvpn",
            format!("reclaiming stale OpenVPN pid {pid}"),
        )
        .await;
    let _ = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .await;
    for _ in 0..20 {
        if tokio::fs::metadata(&proc_dir).await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if tokio::fs::metadata(&proc_dir).await.is_ok() {
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .status()
            .await;
    }
    tokio::fs::remove_file(pid_file).await.ok();
    Ok(())
}

#[cfg(not(target_os = "linux"))]
async fn cleanup_stale_managed_process(_state: &AppState) -> anyhow::Result<()> {
    Ok(())
}

async fn cleanup_tunnel_device(state: &AppState) {
    run(
        "ip",
        &["link", "delete", "dev", &state.cfg.tunnel_device],
        false,
    )
    .await
    .ok();
}

fn openvpn_milestone(line: &str) -> Option<(ConnectionPhase, u8, &'static str)> {
    if line.contains("initialization sequence completed") {
        Some((ConnectionPhase::Verifying, 92, "OpenVPN tunnel established"))
    } else if line.contains("tun/tap device")
        || line.contains("net_iface_up")
        || line.contains("ifconfig pool")
    {
        Some((
            ConnectionPhase::ConfiguringTunnel,
            84,
            "Configuring the TUN interface",
        ))
    } else if line.contains("push_reply") || line.contains("pull: received control message") {
        Some((
            ConnectionPhase::ConfiguringTunnel,
            76,
            "Receiving tunnel configuration",
        ))
    } else if line.contains("peer connection initiated") || line.contains("control channel: tls") {
        Some((
            ConnectionPhase::Authenticating,
            66,
            "Secure session authenticated",
        ))
    } else if line.contains("verify ok") || line.contains("tls: initial packet") {
        Some((
            ConnectionPhase::Authenticating,
            58,
            "Authenticating the VPN peer",
        ))
    } else if line.contains("connection established") || line.contains("link remote") {
        Some((
            ConnectionPhase::Connecting,
            50,
            "Transport connection established",
        ))
    } else {
        None
    }
}

async fn mark_failed(state: &AppState, node: &Node, message: String, operation_id: u64) {
    warn!("{message}");
    state.log("ERROR", "openvpn", message.clone()).await;
    let blacklist_until = unix_now() + state.cfg.blacklist_ttl.as_secs() as i64;
    let Some(_commit_guard) = state.transitions.guard_current(operation_id).await else {
        return;
    };
    {
        let mut nodes = state.nodes.write().await;
        if let Some(item) = nodes.iter_mut().find(|n| n.id == node.id) {
            item.status = NodeStatus::Failed;
            item.last_error = Some(message.clone());
            // P1-4: temporarily skip this node so the selector / watchdog
            // fail over to a different exit instead of hammering the dead one.
            item.blacklisted_until = Some(blacklist_until);
        }
        save_nodes(&state.cfg, &nodes).await.ok();
    }
    {
        let mut runtime = state.runtime.write().await;
        runtime.connecting = false;
        runtime.active_node_id = None;
        runtime.active_egress = ActiveEgress {
            provider: ProviderId::Vpngate,
            label: format!("VPNGate · {}", node.country_short),
            country: Some(node.country_short.clone()),
            node_id: Some(node.id.clone()),
            since: unix_now(),
        };
        runtime.egress_ready = false;
        runtime.last_message = message.clone();
        save_runtime(&state.cfg, &runtime).await.ok();
    }
    *state.egress_route.write().await = EgressRoute::Blocked { reason: message };
}

async fn setup_policy_routing(dev: &str) -> anyhow::Result<()> {
    run("ip", &["rule", "del", "table", "100"], false)
        .await
        .ok();
    run("ip", &["route", "flush", "table", "100"], false)
        .await
        .ok();
    run(
        "ip",
        &["route", "add", "default", "dev", dev, "table", "100"],
        true,
    )
    .await?;
    run("ip", &["rule", "add", "oif", dev, "table", "100"], true).await?;
    run("sysctl", &["-w", "net.ipv4.conf.all.rp_filter=2"], false)
        .await
        .ok();
    run(
        "sysctl",
        &["-w", "net.ipv4.conf.default.rp_filter=2"],
        false,
    )
    .await
    .ok();
    run(
        "sysctl",
        &["-w", &format!("net.ipv4.conf.{dev}.rp_filter=2")],
        false,
    )
    .await
    .ok();
    Ok(())
}

async fn cleanup_policy_routing() -> anyhow::Result<()> {
    run("ip", &["rule", "del", "table", "100"], false)
        .await
        .ok();
    run("ip", &["route", "flush", "table", "100"], false)
        .await
        .ok();
    Ok(())
}

async fn run(program: &str, args: &[&str], required: bool) -> anyhow::Result<()> {
    let output = Command::new(program).args(args).output().await;
    match output {
        Ok(output) if output.status.success() || !required => Ok(()),
        Ok(output) => bail!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ),
        Err(_err) if !required => Ok(()),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::openvpn_milestone;
    use crate::model::ConnectionPhase;

    #[test]
    fn openvpn_log_milestones_advance_without_regressing_the_protocol_order() {
        let transport = openvpn_milestone("tcp connection established").unwrap();
        let auth = openvpn_milestone("peer connection initiated").unwrap();
        let tunnel = openvpn_milestone("tun/tap device vespero0 opened").unwrap();
        let ready = openvpn_milestone("initialization sequence completed").unwrap();

        assert_eq!(transport.0, ConnectionPhase::Connecting);
        assert_eq!(auth.0, ConnectionPhase::Authenticating);
        assert_eq!(tunnel.0, ConnectionPhase::ConfiguringTunnel);
        assert_eq!(ready.0, ConnectionPhase::Verifying);
        assert!(transport.1 < auth.1 && auth.1 < tunnel.1 && tunnel.1 < ready.1);
    }
}
