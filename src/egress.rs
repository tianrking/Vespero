use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{process::Command, sync::RwLock, time::timeout};

use crate::{
    model::{ActiveEgress, ConnectionPhase, ProviderDescriptor, ProviderId, SelectEgressRequest},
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
    select_inner(state, request, true)
        .await?
        .ok_or_else(|| anyhow::anyhow!("connection request was not scheduled"))
}

/// Start a watchdog transition only when no user-driven transition is active.
/// This prevents a late failover from cancelling a route the user just chose.
pub async fn select_background(
    state: &AppState,
    request: SelectEgressRequest,
) -> anyhow::Result<Option<ActiveEgress>> {
    select_inner(state, request, false).await
}

async fn select_inner(
    state: &AppState,
    mut request: SelectEgressRequest,
    preempt: bool,
) -> anyhow::Result<Option<ActiveEgress>> {
    let target = match request.provider {
        ProviderId::Direct => ActiveEgress {
            since: crate::store::unix_now(),
            ..ActiveEgress::default()
        },
        ProviderId::Vpngate => {
            let node_id = request
                .node_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| anyhow::anyhow!("node_id is required for the VPNGate provider"))?;
            let node = state
                .nodes
                .read()
                .await
                .iter()
                .find(|node| node.id == node_id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("VPNGate node not found: {node_id}"))?;
            ActiveEgress {
                provider: ProviderId::Vpngate,
                label: format!("VPNGate · {}", node.country_short),
                country: Some(node.country_short),
                node_id: Some(node.id),
                since: crate::store::unix_now(),
            }
        }
        ProviderId::Tor => {
            let country = tor::normalize_country(request.country.as_deref())?;
            request.country = country.clone();
            ActiveEgress {
                provider: ProviderId::Tor,
                label: country
                    .as_deref()
                    .map(|code| format!("Tor · {code}"))
                    .unwrap_or_else(|| "Tor · Automatic".to_string()),
                country,
                node_id: None,
                since: crate::store::unix_now(),
            }
        }
    };
    let Some(mut ticket) = state
        .begin_transition(
            target.clone(),
            format!("Queued switch to {}", target.label),
            preempt,
        )
        .await
    else {
        return Ok(None);
    };
    let _guard = state.connect_lock.lock().await;
    if ticket.is_cancelled() {
        return Err(ticket.cancellation_error());
    }
    state
        .transition_progress(
            ticket.id(),
            ConnectionPhase::StoppingPrevious,
            8,
            format!("Leaving the previous route for {}", target.label),
        )
        .await;

    let result = match request.provider {
        ProviderId::Direct => match openvpn::stop_openvpn_locked(state).await {
            Ok(()) => match tor::stop_tor_locked(state).await {
                Ok(()) => {
                    if ticket.is_cancelled() {
                        Err(ticket.cancellation_error())
                    } else {
                        activate_direct(state, "direct egress selected", &ticket).await
                    }
                }
                Err(err) => Err(err),
            },
            Err(err) => Err(err),
        },
        ProviderId::Vpngate => {
            let node_id = target
                .node_id
                .as_deref()
                .expect("VPNGate target was validated before transition start");
            match tor::stop_tor_locked(state).await {
                Ok(()) => openvpn::connect_node_locked(state, node_id, &mut ticket)
                    .await
                    .map(|_| ()),
                Err(err) => Err(err),
            }
        }
        ProviderId::Tor => match openvpn::stop_openvpn_locked(state).await {
            Ok(()) => tor::start_tor_locked(state, request.country.as_deref(), &mut ticket).await,
            Err(err) => Err(err),
        },
    };

    match result {
        Ok(()) => {
            let completed = state
                .finish_transition(
                    ticket.id(),
                    ConnectionPhase::Connected,
                    format!("{} is active", target.label),
                )
                .await;
            if completed {
                Ok(Some(target))
            } else {
                Err(ticket.cancellation_error())
            }
        }
        Err(err) => {
            let completed = if crate::transition::is_cancelled(&err) {
                state
                    .finish_transition(
                        ticket.id(),
                        ConnectionPhase::Cancelled,
                        "Connection request cancelled",
                    )
                    .await
            } else {
                state
                    .finish_transition(ticket.id(), ConnectionPhase::Failed, err.to_string())
                    .await
            };
            if !completed && ticket.is_cancelled() {
                return Err(ticket.cancellation_error());
            }
            Err(err)
        }
    }
}

pub async fn activate_direct(
    state: &AppState,
    message: &str,
    ticket: &crate::transition::TransitionTicket,
) -> anyhow::Result<()> {
    let Some(_commit_guard) = state.transitions.guard_current(ticket.id()).await else {
        return Err(ticket.cancellation_error());
    };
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
    Ok(())
}

pub async fn block_if_active_session(
    state: &AppState,
    provider: ProviderId,
    operation_id: u64,
    label: String,
    reason: String,
) {
    let _guard = state.connect_lock.lock().await;
    let mut runtime = state.runtime.write().await;
    if runtime.active_egress.provider != provider
        || !runtime.egress_ready
        || runtime.connection.operation_id != operation_id
    {
        return;
    }
    *state.egress_route.write().await = EgressRoute::Blocked {
        reason: reason.clone(),
    };
    runtime.active_node_id = None;
    runtime.active_egress = ActiveEgress {
        provider,
        label,
        country: None,
        node_id: None,
        since: crate::store::unix_now(),
    };
    runtime.egress_ready = false;
    runtime.connecting = false;
    runtime.last_message = reason.clone();
    runtime.connection.phase = ConnectionPhase::Failed;
    runtime.connection.message = reason;
    runtime.connection.cancellable = false;
    runtime.connection.updated_at = crate::store::unix_now();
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
