use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{process::Command, sync::RwLock, time::timeout};

use crate::{
    model::{ActiveEgress, ProviderDescriptor, ProviderId, SelectEgressRequest},
    openvpn,
    store::AppState,
    tor,
};

/// The actual route used by the fixed local HTTP/SOCKS5 listener. The value is
/// snapshotted once for every new connection, so switching an egress does not
/// tear down already-established traffic.
#[derive(Clone, Debug, Default)]
pub enum EgressRoute {
    #[default]
    Direct,
    Interface {
        device: String,
        dns_over_tunnel: bool,
        dns_server: String,
    },
    Socks5 {
        server: SocketAddr,
    },
    Blocked {
        reason: String,
    },
}

pub type SharedEgressRoute = Arc<RwLock<EgressRoute>>;

pub async fn descriptors(state: &AppState) -> Vec<ProviderDescriptor> {
    let (openvpn_ok, tor_ok) = tokio::join!(
        command_available(&state.cfg.openvpn_cmd),
        command_available(&state.cfg.tor_cmd)
    );
    vec![
        ProviderDescriptor {
            id: ProviderId::Direct,
            name: "Direct",
            kind: "local",
            description: "Use the host network without an additional upstream.",
            available: true,
            unavailable_reason: None,
            supports_countries: false,
            supports_nodes: false,
            tcp_only: false,
        },
        ProviderDescriptor {
            id: ProviderId::Vpngate,
            name: "VPNGate",
            kind: "community",
            description: "Choose a public VPNGate relay and bind traffic to its OpenVPN tunnel.",
            available: openvpn_ok,
            unavailable_reason: (!openvpn_ok)
                .then(|| format!("OpenVPN command not found: {}", state.cfg.openvpn_cmd)),
            supports_countries: true,
            supports_nodes: true,
            tcp_only: false,
        },
        ProviderDescriptor {
            id: ProviderId::Tor,
            name: "Tor",
            kind: "network",
            description: "Run one local Tor client and request an exit country for TCP traffic.",
            available: tor_ok,
            unavailable_reason: (!tor_ok)
                .then(|| format!("Tor command not found: {}", state.cfg.tor_cmd)),
            supports_countries: true,
            supports_nodes: false,
            tcp_only: true,
        },
    ]
}

pub async fn select(
    state: &AppState,
    request: SelectEgressRequest,
) -> anyhow::Result<ActiveEgress> {
    let _guard = state.connect_lock.lock().await;
    match request.provider {
        ProviderId::Direct => {
            openvpn::stop_openvpn_locked(state).await?;
            tor::stop_tor_locked(state).await?;
            activate_direct(state, "direct egress selected").await;
        }
        ProviderId::Vpngate => {
            let node_id = request
                .node_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| anyhow::anyhow!("node_id is required for the VPNGate provider"))?;
            if !state
                .nodes
                .read()
                .await
                .iter()
                .any(|node| node.id == node_id)
            {
                anyhow::bail!("VPNGate node not found: {node_id}");
            }
            tor::stop_tor_locked(state).await?;
            openvpn::connect_node_locked(state, node_id).await?;
        }
        ProviderId::Tor => {
            let country = tor::normalize_country(request.country.as_deref())?;
            openvpn::stop_openvpn_locked(state).await?;
            tor::start_tor_locked(state, country.as_deref()).await?;
        }
    }
    Ok(state.runtime.read().await.active_egress.clone())
}

pub async fn activate_direct(state: &AppState, message: &str) {
    *state.egress_route.write().await = EgressRoute::Direct;
    let active = ActiveEgress {
        since: crate::store::unix_now(),
        ..ActiveEgress::default()
    };
    {
        let mut runtime = state.runtime.write().await;
        runtime.active_node_id = None;
        runtime.active_egress = active;
        runtime.egress_ready = true;
        runtime.connecting = false;
        runtime.last_message = message.to_string();
        crate::store::save_runtime(&state.cfg, &runtime).await.ok();
    }
    state.log("INFO", "egress", message).await;
}

pub async fn block(state: &AppState, provider: ProviderId, label: String, reason: String) {
    *state.egress_route.write().await = EgressRoute::Blocked {
        reason: reason.clone(),
    };
    let mut runtime = state.runtime.write().await;
    runtime.active_node_id = None;
    runtime.active_egress = ActiveEgress {
        provider,
        label,
        country: None,
        node_id: None,
        since: crate::store::unix_now(),
    };
    runtime.egress_ready = false;
    runtime.last_message = reason;
    crate::store::save_runtime(&state.cfg, &runtime).await.ok();
}

async fn command_available(command: &str) -> bool {
    timeout(
        Duration::from_secs(3),
        Command::new(command).arg("--version").output(),
    )
    .await
    .is_ok_and(|result| result.is_ok())
}
