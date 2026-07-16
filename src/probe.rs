//! P1-1: concurrent reachability probing.
//!
//! TCP nodes are tested with a cheap `connect()` latency probe. UDP nodes (when
//! `deep_probe` is on) are verified the only reliable way — by briefly spinning
//! up a throwaway OpenVPN tunnel on a leased tun device and watching for the
//! "Initialization Sequence Completed" handshake. Each probe is independent, so
//! `probe_nodes` fans them out with `buffer_unordered`.

use std::{
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::timeout,
};

use crate::{
    model::{Node, NodeStatus, NodeTestResult},
    store::{AppState, save_nodes},
};

/// Test a single node and persist the result onto its `Node` entry.
pub async fn probe_node(state: &AppState, id: &str) -> Option<NodeTestResult> {
    let node = {
        let nodes = state.nodes.read().await;
        nodes.iter().find(|n| n.id == id).cloned()
    }?;
    let result = measure(state, &node).await;

    let suppress_status = node.proto.eq_ignore_ascii_case("udp") && !state.cfg.deep_probe;
    // Update in-memory state under a short-lived write lock, snapshot it, and
    // only THEN persist. Holding the lock across `save_nodes` (a full JSON
    // serialize + atomic rename) blocks every reader — the HTTP API,
    // `select_node`, and the watchdog — on each probe's disk write; in a batch
    // probe that serializes N full-file writes against the single writer.
    let snapshot = {
        let mut nodes = state.nodes.write().await;
        if let Some(item) = nodes.iter_mut().find(|n| n.id == id) {
            item.latency_ms = result.latency_ms;
            if !suppress_status {
                item.status = if result.ok {
                    NodeStatus::Available
                } else {
                    NodeStatus::Failed
                };
                item.last_error = if result.ok {
                    None
                } else {
                    Some(result.message.clone())
                };
            }
        }
        nodes.clone()
    };
    let _ = save_nodes(&state.cfg, &snapshot).await;
    state
        .log(
            if result.ok { "INFO" } else { "WARNING" },
            "test",
            format!("{}: {}", result.id, result.message),
        )
        .await;
    Some(result)
}

/// Probe many nodes concurrently (bounded by `concurrency`).
pub async fn probe_nodes(
    state: &AppState,
    ids: &[String],
    concurrency: usize,
) -> Vec<NodeTestResult> {
    use futures::stream::{self, StreamExt};
    let concurrency = concurrency.clamp(1, 16);
    let results: Vec<Option<NodeTestResult>> = stream::iter(ids.iter().cloned())
        .map(|id| async move { probe_node(state, &id).await })
        .buffer_unordered(concurrency)
        .collect()
        .await;
    results.into_iter().flatten().collect()
}

async fn measure(state: &AppState, node: &Node) -> NodeTestResult {
    let is_udp = node.proto.eq_ignore_ascii_case("udp");
    if is_udp && !state.cfg.deep_probe {
        return NodeTestResult {
            id: node.id.clone(),
            ok: false,
            latency_ms: None,
            message: "udp preflight disabled; verified on connect".to_string(),
        };
    }
    if is_udp {
        return probe_via_openvpn(state, node).await;
    }
    probe_via_tcp(node).await
}

async fn probe_via_tcp(node: &Node) -> NodeTestResult {
    let started = Instant::now();
    let target = format!("{}:{}", node.remote_host, node.remote_port);
    match timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect(&target),
    )
    .await
    {
        Ok(Ok(_)) => NodeTestResult {
            id: node.id.clone(),
            ok: true,
            latency_ms: Some(started.elapsed().as_millis()),
            message: "tcp reachable".to_string(),
        },
        Ok(Err(err)) => NodeTestResult {
            id: node.id.clone(),
            ok: false,
            latency_ms: None,
            message: err.to_string(),
        },
        Err(_) => NodeTestResult {
            id: node.id.clone(),
            ok: false,
            latency_ms: None,
            message: "tcp timeout".to_string(),
        },
    }
}

async fn probe_via_openvpn(state: &AppState, node: &Node) -> NodeTestResult {
    let Some(lease) = TunLease::acquire(&state.tun_pool) else {
        return NodeTestResult {
            id: node.id.clone(),
            ok: false,
            latency_ms: None,
            message: "no probe tun device available (pool exhausted)".to_string(),
        };
    };
    let started = Instant::now();
    let config_path = state
        .cfg
        .configs_dir()
        .join(format!("probe-{}.conf", lease.name()));
    let outcome = run_openvpn_probe(state, node, lease.name(), &config_path).await;
    let _ = tokio::fs::remove_file(&config_path).await;
    // Drop the lease last so the tun device is released (and cleaned up) only
    // after OpenVPN has been killed inside `run_openvpn_probe`.
    drop(lease);

    let latency_ms = if outcome.is_ok() {
        Some(started.elapsed().as_millis())
    } else {
        None
    };
    let message = match &outcome {
        Ok(_) => "openvpn handshake completed".to_string(),
        Err(err) => err.to_string(),
    };
    NodeTestResult {
        id: node.id.clone(),
        ok: outcome.is_ok(),
        latency_ms,
        message,
    }
}

async fn run_openvpn_probe(
    state: &AppState,
    node: &Node,
    dev: &str,
    config_path: &std::path::Path,
) -> anyhow::Result<()> {
    tokio::fs::write(config_path, &node.config_text)
        .await
        .context("write probe config")?;
    let mut cmd = Command::new(&state.cfg.openvpn_cmd);
    cmd.arg("--config")
        .arg(config_path)
        .arg("--dev")
        .arg(dev)
        .arg("--dev-type")
        .arg("tun")
        .arg("--route-nopull")
        .arg("--connect-retry-max")
        .arg("1")
        .arg("--connect-timeout")
        .arg(state.cfg.probe_timeout.as_secs().to_string())
        .arg("--auth-user-pass")
        .arg(state.cfg.auth_file())
        .arg("--auth-nocache")
        .arg("--verb")
        .arg("3")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().context("spawn openvpn for probe")?;
    let stdout = child.stdout.take().context("openvpn stdout not captured")?;
    let mut lines = BufReader::new(stdout).lines();
    let deadline = state.cfg.probe_timeout;

    let outcome = timeout(deadline, async {
        while let Some(line) = lines.next_line().await? {
            let lower = line.to_ascii_lowercase();
            if lower.contains("initialization sequence completed") {
                return Ok(());
            }
            if lower.contains("auth_failed")
                || lower.contains("authentication failed")
                || lower.contains("cannot open tun")
                || lower.contains("cannot allocate tun")
                || lower.contains("fatal error")
                || lower.contains("tls key negotiation failed")
                || lower.contains("connection refused")
            {
                bail!("openvpn: {line}");
            }
        }
        bail!("openvpn exited before initialization");
    })
    .await;

    // Always tear down the probe tunnel; ignore its exit status.
    let _ = child.kill().await;
    let _ = child.wait().await;

    match outcome {
        Ok(inner) => inner,
        Err(_) => bail!("openvpn handshake timeout after {}s", deadline.as_secs()),
    }
}

/// A leased temporary tun device name drawn from `AppState.tun_pool`. Returning
/// it on drop recycles the name and best-effort deletes the kernel interface.
struct TunLease {
    name: String,
    pool: Arc<std::sync::Mutex<Vec<String>>>,
}

impl TunLease {
    fn acquire(pool: &Arc<std::sync::Mutex<Vec<String>>>) -> Option<Self> {
        let name = pool.lock().ok()?.pop()?;
        Some(Self {
            name,
            pool: pool.clone(),
        })
    }

    fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for TunLease {
    fn drop(&mut self) {
        if let Ok(mut pool) = self.pool.lock() {
            pool.push(self.name.clone());
        }
        // Best-effort: remove any lingering tun interface OpenVPN left behind.
        let _ = std::process::Command::new("ip")
            .args(["link", "del", &self.name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::probe_node;
    use crate::config::Config;
    use crate::model::{Node, NodeStatus};
    use crate::store::AppState;
    use std::path::PathBuf;
    use std::time::Duration;

    /// Minimal `Config` rooted at `data_dir`. `deep_probe` is off so no test
    /// ever spawns a real OpenVPN process; the TCP probe path is exercised
    /// against in-process loopback sockets.
    fn test_cfg(data_dir: PathBuf) -> Config {
        Config {
            data_dir,
            web_dir: PathBuf::new(),
            catalog_url: String::new(),
            control_addr: "127.0.0.1:0".parse().unwrap(),
            relay_addr: "127.0.0.1:0".parse().unwrap(),
            tunnel_device: "vgltest0".to_string(),
            api_token: None,
            openvpn_cmd: "openvpn".to_string(),
            openvpn_user: "vpn".to_string(),
            openvpn_pass: "vpn".to_string(),
            refresh_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(5),
            max_nodes: 100,
            upstream_proxy: None,
            relay_user: None,
            relay_pass: None,
            relay_max_connections: 16,
            blacklist_ttl: Duration::from_secs(60),
            health_interval: Duration::from_secs(30),
            health_fail_threshold: 2,
            dns_over_tun: false,
            dns_server: "1.1.1.1".to_string(),
            deep_probe: false,
            probe_concurrency: 4,
            probe_timeout: Duration::from_secs(2),
            enrich_enabled: false,
            tor_cmd: "tor".to_string(),
            tor_socks_addr: "127.0.0.1:19050".parse().unwrap(),
            tor_bootstrap_timeout: Duration::from_secs(5),
        }
    }

    fn bare_node(id: &str) -> Node {
        Node {
            id: id.to_string(),
            country: String::new(),
            country_short: String::new(),
            host_name: String::new(),
            ip: String::new(),
            remote_host: String::new(),
            remote_port: 0,
            proto: "tcp".to_string(),
            score: 0,
            ping: 0,
            speed: 0,
            sessions: 0,
            config_text: String::new(),
            latency_ms: None,
            status: NodeStatus::New,
            last_error: None,
            blacklisted_until: None,
            owner: String::new(),
            asn: String::new(),
            as_name: String::new(),
            location: String::new(),
            ip_type: String::new(),
            quality: String::new(),
        }
    }

    /// Per-test scratch dir under the system temp folder. The `suffix` keeps
    /// the two tests from sharing a directory when run in one process.
    fn test_data_dir(suffix: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "vespero-probe-test-{}-{suffix}",
            std::process::id()
        ));
        p
    }

    #[tokio::test]
    async fn probe_node_marks_reachable_tcp_available_and_persists() {
        let dir = test_data_dir("available");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::new(test_cfg(dir.clone()));

        // Bind a local listener the probe's TCP connect will reach.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let mut node = bare_node("tcp-reachable");
        node.remote_host = "127.0.0.1".to_string();
        node.remote_port = port;
        {
            let mut nodes = state.nodes.write().await;
            nodes.push(node);
        }

        let result = probe_node(&state, "tcp-reachable")
            .await
            .expect("probe must return a result for a known node id");
        assert!(result.ok, "a node with a live local listener must probe ok");
        let latency = result
            .latency_ms
            .expect("a reachable probe must report a latency");
        assert!(
            latency < 5_000,
            "local connect latency must be small: {latency}ms"
        );

        // In-memory state is updated.
        let nodes = state.nodes.read().await;
        let stored = nodes
            .iter()
            .find(|n| n.id == "tcp-reachable")
            .expect("probed node must still be present");
        assert!(matches!(stored.status, NodeStatus::Available));
        assert!(stored.last_error.is_none());
        assert_eq!(stored.latency_ms, Some(latency));
        drop(nodes);

        // The snapshot was persisted to disk after the lock was released.
        let persisted = tokio::fs::read_to_string(state.cfg.nodes_file())
            .await
            .expect("probe must persist the node list");
        assert!(
            persisted.contains("tcp-reachable"),
            "persisted nodes.json must include the probed node"
        );

        drop(listener);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn probe_node_marks_unreachable_tcp_failed_and_persists() {
        let dir = test_data_dir("failed");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::new(test_cfg(dir.clone()));

        // Reserve a loopback port then release it so it is, with overwhelming
        // likelihood, closed — a connect then fails fast with ECONNREFUSED
        // rather than hanging until the 5s probe timeout.
        let probe_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = probe_listener.local_addr().unwrap().port();
        drop(probe_listener);

        let mut node = bare_node("tcp-closed");
        node.remote_host = "127.0.0.1".to_string();
        node.remote_port = closed_port;
        {
            let mut nodes = state.nodes.write().await;
            nodes.push(node);
        }

        let result = probe_node(&state, "tcp-closed")
            .await
            .expect("probe must return a result for a known node id");
        assert!(!result.ok, "a node with no listener must fail the probe");
        assert!(
            result.latency_ms.is_none(),
            "a failed probe reports no latency"
        );

        let nodes = state.nodes.read().await;
        let stored = nodes
            .iter()
            .find(|n| n.id == "tcp-closed")
            .expect("probed node must still be present");
        assert!(matches!(stored.status, NodeStatus::Failed));
        assert!(
            stored.last_error.is_some(),
            "a failed probe must record an error message"
        );
        drop(nodes);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
