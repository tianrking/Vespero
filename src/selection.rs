//! Shared selection and health helpers used by both the HTTP handlers in
//! `server.rs` and the background watchdog. Keeping them here avoids duplicating
//! the "pick the best node" and "is the tunnel actually alive?" logic.

use crate::{
    model::{Node, NodeStatus, RouteIpType, RouteMode},
    store::{AppState, unix_now},
};

/// Pick the best node id according to the current settings, or `None` if no
/// candidate matches. Filters out failed and temporarily blacklisted nodes.
pub async fn select_node(state: &AppState) -> Option<String> {
    let settings = state.settings.read().await.clone();
    if !settings.connection_enabled {
        return None;
    }
    let nodes = state.nodes.read().await;
    let now = unix_now();
    let mut candidates: Vec<&Node> = nodes
        .iter()
        .filter(|n| !matches!(n.status, NodeStatus::Failed))
        .filter(|n| {
            n.blacklisted_until
                .map(|t| t <= now)
                .unwrap_or(true)
        })
        .collect();

    match settings.route_mode {
        RouteMode::Auto => {}
        RouteMode::FixedCountry => {
            if !settings.country.is_empty() {
                candidates.retain(|n| {
                    n.country_short.eq_ignore_ascii_case(&settings.country)
                        || n.country.eq_ignore_ascii_case(&settings.country)
                });
            }
        }
        RouteMode::FixedNode => {
            candidates.retain(|n| n.id == settings.fixed_node_id);
        }
        RouteMode::Favorites => {
            let favs: Vec<&Node> = candidates
                .iter()
                .copied()
                .filter(|n| settings.favorite_node_ids.contains(&n.id))
                .collect();
            if !favs.is_empty() || !settings.fallback_to_any {
                candidates = favs;
            }
        }
    }

    // P2-1: optional IP-type restriction (residential / hosting).
    if settings.routing_ip_type != RouteIpType::All {
        candidates.retain(|n| ip_type_matches(&n.ip_type, settings.routing_ip_type));
    }

    candidates
        .into_iter()
        .min_by_key(|n| (n.ping <= 0, n.ping, -n.score))
        .map(|n| n.id.clone())
}

fn ip_type_matches(node_type: &str, want: RouteIpType) -> bool {
    let node_type = node_type.to_ascii_lowercase();
    match want {
        RouteIpType::All => true,
        RouteIpType::Residential => node_type == "residential" || node_type == "mobile",
        RouteIpType::Hosting => node_type == "hosting",
    }
}

/// Check the real exit IP by routing a request through our own local relay.
/// Returns `(ip, latency_ms)`. Used by `/api/exit_ip` and by the watchdog as a
/// ground-truth liveness check.
pub async fn check_exit_ip(state: &AppState) -> anyhow::Result<(String, u128)> {
    let proxy_url = format!("socks5h://{}", state.cfg.relay_addr);
    let client = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all(proxy_url)?)
        .timeout(std::time::Duration::from_secs(8))
        .build()?;
    let started = std::time::Instant::now();
    let ip = client
        .get("https://api.ipify.org")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let latency_ms = started.elapsed().as_millis();
    state
        .log("INFO", "health", format!("exit ip checked: {ip}"))
        .await;
    Ok((ip.trim().to_string(), latency_ms))
}

/// Lightweight check that the local relay listener is accepting connections.
pub async fn relay_listening(state: &AppState) -> bool {
    tokio::net::TcpStream::connect(state.cfg.relay_addr)
        .await
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Node;

    fn node(id: &str, status: NodeStatus, ping: i64, score: i64) -> Node {
        Node {
            id: id.to_string(),
            country: "Japan".to_string(),
            country_short: "JP".to_string(),
            host_name: String::new(),
            ip: format!("10.0.0.{id}"),
            remote_host: format!("10.0.0.{id}"),
            remote_port: 443,
            proto: "tcp".to_string(),
            score,
            ping,
            speed: 0,
            sessions: 0,
            config_text: String::new(),
            latency_ms: None,
            status,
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

    #[test]
    fn ip_type_filter_classifies_correctly() {
        assert!(ip_type_matches("residential", RouteIpType::Residential));
        assert!(ip_type_matches("mobile", RouteIpType::Residential));
        assert!(!ip_type_matches("hosting", RouteIpType::Residential));
        assert!(ip_type_matches("hosting", RouteIpType::Hosting));
        assert!(!ip_type_matches("residential", RouteIpType::Hosting));
        assert!(ip_type_matches("anything", RouteIpType::All));
    }

    #[test]
    fn node_construction_carries_new_fields() {
        let n = node("1", NodeStatus::New, 10, 100);
        assert_eq!(n.blacklisted_until, None);
        assert!(n.owner.is_empty());
        assert!(n.ip_type.is_empty());
    }
}
