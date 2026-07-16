//! P0-1: background watchdog that keeps the tunnel alive.
//!
//! It combines two signals:
//!   * the `tunnel_health_tx` watch channel, which the OpenVPN stdout reader
//!     flips to `false` the instant the child process exits (prompt detection);
//!   * a periodic ground-truth probe (`selection::check_exit_ip`) that routes a
//!     real request through our own relay — this catches the case where the
//!     OpenVPN process is alive but the tunnel is silently black-holed.
//!
//! When both agree the tunnel is dead, it blacklists the node and fails over to
//! the next best candidate (`selection::select_node` → `openvpn::connect_node`).

use std::{future::Future, pin::Pin, time::Duration};

use tracing::{info, warn};

use crate::{
    egress,
    model::{NodeStatus, ProviderId, SelectEgressRequest},
    selection, server,
    store::{AppState, save_nodes, unix_now},
};

const MAX_SWITCH_ATTEMPTS: u32 = 3;
const RESCHEDULE_DELAY: Duration = Duration::from_secs(20);

pub async fn run_watchdog(state: AppState) {
    let mut rx = state.tunnel_health_tx.subscribe();
    let interval = state.cfg.health_interval;
    let threshold = state.cfg.health_fail_threshold;
    let mut fail_count: u32 = 0;
    info!(
        target: "watchdog",
        "started (probe interval={}s, fail threshold={threshold})",
        interval.as_secs()
    );

    loop {
        let runtime = state.runtime.read().await.clone();
        if runtime.active_egress.provider != ProviderId::Vpngate
            || !runtime.egress_ready
            || runtime.active_node_id.is_none()
        {
            // No active tunnel — nothing to guard. Wait for a connect to flip
            // health true, or poll again after the probe interval.
            let _ = tokio::time::timeout(interval, rx.changed()).await;
            fail_count = 0;
            continue;
        }

        let tunnel_down = tokio::select! {
            changed = rx.changed() => changed.is_ok() && !*rx.borrow(),
            _ = tokio::time::sleep(interval) => {
                match selection::check_exit_ip(&state).await {
                    Ok((ip, ms)) => {
                        if fail_count != 0 {
                            info!(target: "watchdog", "tunnel recovered: exit ip {ip} ({ms}ms)");
                        }
                        fail_count = 0;
                        false
                    }
                    Err(err) => {
                        fail_count += 1;
                        warn!(
                            target: "watchdog",
                            "exit-ip probe failed ({fail_count}/{threshold}): {err}"
                        );
                        fail_count >= threshold
                    }
                }
            }
        };

        if tunnel_down {
            let runtime = state.runtime.read().await;
            let still_active = runtime.active_egress.provider == ProviderId::Vpngate
                && runtime.egress_ready
                && runtime.active_node_id.is_some();
            drop(runtime);
            if !still_active {
                fail_count = 0;
                continue;
            }
            warn!(target: "watchdog", "tunnel down — initiating failover");
            state
                .log("WARNING", "watchdog", "tunnel down — failing over")
                .await;
            failover(&state, 0).await;
            fail_count = 0;
        }
    }
}

/// Recursively select and connect a replacement node, up to `MAX_SWITCH_ATTEMPTS`.
///
/// Returns a boxed `Send` future so the recursion has a finite type — direct
/// async recursion would otherwise produce an infinite-sized future and fail
/// the `Send` bound required by `tokio::spawn`.
fn failover(state: &AppState, attempt: u32) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
    Box::pin(async move {
        if attempt >= MAX_SWITCH_ATTEMPTS {
            let msg = "failover exhausted attempts; refreshing catalog and retrying later";
            warn!(target: "watchdog", "{msg}");
            state.log("WARNING", "watchdog", msg).await;
            let bg = state.clone();
            tokio::spawn(async move {
                tokio::time::sleep(RESCHEDULE_DELAY).await;
                let _ = server::do_refresh(&bg).await;
                failover(&bg, 0).await;
            });
            return;
        }

        // Blacklist the node that just died so the selector skips it.
        if let Some(id) = state.runtime.read().await.active_node_id.clone() {
            let until = unix_now() + state.cfg.blacklist_ttl.as_secs() as i64;
            // Persist after releasing the write lock so readers are not blocked
            // on the disk write. See probe::probe_node for rationale.
            let snapshot = {
                let mut nodes = state.nodes.write().await;
                if let Some(n) = nodes.iter_mut().find(|n| n.id == id) {
                    n.blacklisted_until = Some(until);
                    n.status = NodeStatus::Failed;
                    n.last_error = Some("watchdog: tunnel down".to_string());
                }
                nodes.clone()
            };
            let _ = save_nodes(&state.cfg, &snapshot).await;
        }

        match selection::select_node(state).await {
            Some(id) => match egress::select_background(
                state,
                SelectEgressRequest {
                    provider: ProviderId::Vpngate,
                    node_id: Some(id.clone()),
                    country: None,
                },
            )
            .await
            {
                Ok(Some(_)) => info!(target: "watchdog", "failed over to {id}"),
                Ok(None) => {
                    info!(target: "watchdog", "failover skipped because a user switch is active");
                }
                Err(err) => {
                    if crate::transition::is_cancelled(&err) {
                        info!(target: "watchdog", "failover cancelled by a newer user selection");
                        return;
                    }
                    warn!(target: "watchdog", "connect {id} failed: {err}");
                    failover(state, attempt + 1).await;
                }
            },
            None => {
                warn!(target: "watchdog", "no candidate available; disconnecting and refreshing");
                state
                    .log("WARNING", "watchdog", "no candidate; refreshing catalog")
                    .await;
                let _ = egress::select_background(
                    state,
                    SelectEgressRequest {
                        provider: ProviderId::Direct,
                        node_id: None,
                        country: None,
                    },
                )
                .await;
                let bg = state.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(RESCHEDULE_DELAY).await;
                    let _ = server::do_refresh(&bg).await;
                    failover(&bg, 0).await;
                });
            }
        }
    })
}
