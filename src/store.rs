use std::{path::Path, sync::Arc};

use tokio::sync::{Mutex, RwLock, watch};

use crate::{
    config::Config,
    egress::{EgressRoute, SharedEgressRoute},
    model::{
        ActiveEgress, ConnectionPhase, ConnectionProgress, GatewaySettings, LogEntry, Node,
        RuntimeStatus,
    },
    openvpn::OpenVpnRuntime,
    tor::TorRuntime,
    transition::{TransitionCoordinator, TransitionTicket},
};

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub nodes: Arc<RwLock<Vec<Node>>>,
    pub runtime: Arc<RwLock<RuntimeStatus>>,
    pub settings: Arc<RwLock<GatewaySettings>>,
    pub logs: Arc<RwLock<Vec<LogEntry>>>,
    pub openvpn: Arc<Mutex<OpenVpnRuntime>>,
    pub tor: Arc<Mutex<TorRuntime>>,
    pub egress_route: SharedEgressRoute,
    /// P0-3: serializes connect/disconnect so two concurrent connects cannot
    /// fight over the single tun device.
    pub connect_lock: Arc<Mutex<()>>,
    /// Cancels an in-flight provider switch before the next switch waits for
    /// the process lock. Operation ids also prevent stale completions from
    /// overwriting a newer selection.
    pub transitions: Arc<TransitionCoordinator>,
    /// P0-1: watch channel set `true` when a tunnel is up, `false` the instant
    /// the OpenVPN child exits. The watchdog subscribes for prompt failover.
    pub tunnel_health_tx: watch::Sender<bool>,
    /// P1-1: pool of temporary tun device names used by deep UDP probes.
    pub tun_pool: Arc<std::sync::Mutex<Vec<String>>>,
}

impl AppState {
    pub fn new(cfg: Config) -> Self {
        let relay_addr = cfg.relay_addr.to_string();
        let control_addr = cfg.control_addr.to_string();
        let auth_enabled = cfg.api_token.is_some();
        let mut runtime = RuntimeStatus::new(relay_addr, control_addr, auth_enabled);
        runtime.relay_auth_enabled = cfg.relay_user.is_some() && cfg.relay_pass.is_some();
        let tun_pool = Arc::new(std::sync::Mutex::new(
            (0..6).map(|i| format!("vesp{i}")).collect::<Vec<_>>(),
        ));
        Self {
            cfg: Arc::new(cfg),
            nodes: Arc::new(RwLock::new(Vec::new())),
            runtime: Arc::new(RwLock::new(runtime)),
            settings: Arc::new(RwLock::new(GatewaySettings::default())),
            logs: Arc::new(RwLock::new(Vec::new())),
            openvpn: Arc::new(Mutex::new(OpenVpnRuntime::default())),
            tor: Arc::new(Mutex::new(TorRuntime::default())),
            egress_route: Arc::new(RwLock::new(EgressRoute::Direct)),
            connect_lock: Arc::new(Mutex::new(())),
            transitions: Arc::new(TransitionCoordinator::default()),
            tunnel_health_tx: watch::channel(false).0,
            tun_pool,
        }
    }
}

impl AppState {
    pub async fn log(&self, level: &str, module: &str, message: impl Into<String>) {
        let mut logs = self.logs.write().await;
        logs.push(LogEntry {
            ts: unix_now(),
            level: level.to_string(),
            module: module.to_string(),
            message: message.into(),
        });
        if logs.len() > 1000 {
            let extra = logs.len() - 1000;
            logs.drain(0..extra);
        }
    }

    pub async fn begin_transition(
        &self,
        target: ActiveEgress,
        message: impl Into<String>,
        preempt: bool,
    ) -> Option<TransitionTicket> {
        let (ticket, _transition_guard) = self.transitions.begin(preempt).await?;
        let now = unix_now();
        let message = message.into();
        *self.egress_route.write().await = EgressRoute::Blocked {
            reason: message.clone(),
        };
        {
            let mut runtime = self.runtime.write().await;
            runtime.active_node_id = None;
            runtime.active_egress = target.clone();
            runtime.egress_ready = false;
            runtime.connecting = true;
            runtime.last_message = message.clone();
            runtime.last_diagnosis = None;
            runtime.connection = ConnectionProgress {
                operation_id: ticket.id(),
                phase: ConnectionPhase::Queued,
                percent: 3,
                provider: target.provider,
                label: target.label,
                country: target.country,
                node_id: target.node_id,
                message,
                cancellable: true,
                started_at: now,
                updated_at: now,
            };
            save_runtime(&self.cfg, &runtime).await.ok();
        }
        Some(ticket)
    }

    pub async fn transition_progress(
        &self,
        operation_id: u64,
        phase: ConnectionPhase,
        percent: u8,
        message: impl Into<String>,
    ) {
        let Some(_transition_guard) = self.transitions.guard_current(operation_id).await else {
            return;
        };
        let message = message.into();
        let mut runtime = self.runtime.write().await;
        runtime.connecting = !matches!(
            phase,
            ConnectionPhase::Ready
                | ConnectionPhase::Connected
                | ConnectionPhase::Cancelled
                | ConnectionPhase::Failed
        );
        runtime.last_message = message.clone();
        runtime.connection.phase = phase;
        runtime.connection.percent = percent.min(100);
        runtime.connection.message = message;
        runtime.connection.cancellable = runtime.connecting;
        runtime.connection.updated_at = unix_now();
        save_runtime(&self.cfg, &runtime).await.ok();
    }

    pub async fn finish_transition(
        &self,
        operation_id: u64,
        phase: ConnectionPhase,
        message: impl Into<String>,
    ) -> bool {
        let Some(mut transition_guard) = self.transitions.guard_current(operation_id).await else {
            return false;
        };
        let message = message.into();
        let mut runtime = self.runtime.write().await;
        runtime.connecting = false;
        runtime.last_message = message.clone();
        runtime.connection.phase = phase;
        runtime.connection.percent = if matches!(phase, ConnectionPhase::Connected) {
            100
        } else {
            runtime.connection.percent
        };
        runtime.connection.message = message;
        runtime.connection.cancellable = false;
        runtime.connection.updated_at = unix_now();
        save_runtime(&self.cfg, &runtime).await.ok();
        transition_guard.finish();
        true
    }
}

pub async fn ensure_dirs(cfg: &Config) -> anyhow::Result<()> {
    tokio::fs::create_dir_all(&cfg.data_dir).await?;
    tokio::fs::create_dir_all(cfg.configs_dir()).await?;
    let auth = cfg.auth_file();
    if tokio::fs::metadata(&auth).await.is_err() {
        tokio::fs::write(
            &auth,
            format!("{}\n{}\n", cfg.openvpn_user, cfg.openvpn_pass),
        )
        .await?;
        set_private_permissions(&auth).await?;
    }
    Ok(())
}

#[cfg(unix)]
async fn set_private_permissions(path: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut perms = tokio::fs::metadata(path).await?.permissions();
    perms.set_mode(0o600);
    tokio::fs::set_permissions(path, perms).await?;
    Ok(())
}

#[cfg(not(unix))]
async fn set_private_permissions(_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

pub async fn load_nodes(cfg: &Config) -> anyhow::Result<Vec<Node>> {
    match tokio::fs::read_to_string(cfg.nodes_file()).await {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err.into()),
    }
}

pub async fn load_settings(cfg: &Config) -> anyhow::Result<GatewaySettings> {
    match tokio::fs::read_to_string(cfg.settings_file()).await {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(GatewaySettings::default()),
        Err(err) => Err(err.into()),
    }
}

pub async fn save_nodes(cfg: &Config, nodes: &[Node]) -> anyhow::Result<()> {
    write_json_atomic(&cfg.nodes_file(), nodes).await
}

pub async fn save_runtime(cfg: &Config, runtime: &RuntimeStatus) -> anyhow::Result<()> {
    write_json_atomic(&cfg.state_file(), runtime).await
}

pub async fn save_settings(cfg: &Config, settings: &GatewaySettings) -> anyhow::Result<()> {
    write_json_atomic(&cfg.settings_file(), settings).await
}

async fn write_json_atomic<T: serde::Serialize + ?Sized>(
    path: &Path,
    value: &T,
) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    let text = serde_json::to_string_pretty(value)?;
    tokio::fs::write(&tmp, text).await?;
    tokio::fs::rename(tmp, path).await?;
    Ok(())
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
