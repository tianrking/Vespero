//! Shared selection and health helpers used by both the HTTP handlers in
//! `server.rs` and the background watchdog. Keeping them here avoids duplicating
//! the "pick the best node" and "is the tunnel actually alive?" logic.

use crate::{
    model::{Node, NodeStatus, RouteIpType, RouteMode},
    store::{AppState, unix_now},
};

/// Effective latency used to rank candidates: the probe's measured round-trip
/// when we have one (ground truth), otherwise the catalog-reported ping as a
/// fallback for nodes that have not been probed yet. Failed nodes never reach
/// the ranking — they are filtered out earlier — so a `None` latency simply
/// means "not yet probed".
fn effective_latency(n: &Node) -> i64 {
    n.latency_ms.map(|ms| ms as i64).unwrap_or(n.ping)
}

/// Sort key picking the best candidate: nodes with a positive latency first,
/// then ascending latency (lower = faster), then descending score (higher =
/// more popular). `min_by_key` selects the minimum, i.e. the best node.
fn rank_key(n: &Node) -> (bool, i64, i64) {
    let lat = effective_latency(n);
    (lat <= 0, lat, -n.score)
}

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
        .filter(|n| n.blacklisted_until.map(|t| t <= now).unwrap_or(true))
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
        .min_by_key(|&n| rank_key(n))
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
    let mut failures = Vec::new();
    for endpoint in [
        "https://api.ipify.org",
        "https://ifconfig.me/ip",
        "https://icanhazip.com",
    ] {
        let result = async {
            let response = client.get(endpoint).send().await?.error_for_status()?;
            let body = response.text().await?;
            parse_public_ip(&body)
        }
        .await;
        match result {
            Ok(ip) => {
                let latency_ms = started.elapsed().as_millis();
                state
                    .log("INFO", "health", format!("exit ip checked: {ip}"))
                    .await;
                return Ok((ip.to_string(), latency_ms));
            }
            Err(err) => failures.push(format!("{endpoint}: {err}")),
        }
    }
    anyhow::bail!("all exit IP services failed: {}", failures.join("; "))
}

fn parse_public_ip(body: &str) -> anyhow::Result<std::net::IpAddr> {
    body.trim()
        .parse()
        .map_err(|err| anyhow::anyhow!("invalid IP response: {err}"))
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

    #[test]
    fn effective_latency_prefers_measured_over_catalog() {
        // A measured round-trip overrides the (possibly stale) catalog ping.
        let mut probed = node("a", NodeStatus::Available, 200, 100);
        probed.latency_ms = Some(50);
        assert_eq!(effective_latency(&probed), 50);

        // Without a measurement we fall back to the catalog ping.
        let unprobed = node("b", NodeStatus::Available, 200, 100);
        assert_eq!(effective_latency(&unprobed), 200);

        // Missing both leaves 0, which the ranker then deprioritizes.
        let unknown = node("c", NodeStatus::Available, 0, 100);
        assert_eq!(effective_latency(&unknown), 0);
    }

    #[test]
    fn public_ip_response_is_trimmed_and_validated() {
        assert_eq!(
            parse_public_ip("203.0.113.8\n").unwrap(),
            "203.0.113.8".parse::<std::net::IpAddr>().unwrap()
        );
        assert_eq!(
            parse_public_ip("2001:db8::8").unwrap(),
            "2001:db8::8".parse::<std::net::IpAddr>().unwrap()
        );
        assert!(parse_public_ip("not an address").is_err());
    }

    #[test]
    fn rank_key_uses_measured_latency_to_order_candidates() {
        // slow: great catalog ping (10) but a bad real measurement (500).
        let mut slow = node("slow", NodeStatus::Available, 10, 100);
        slow.latency_ms = Some(500);
        // fast: mediocre catalog ping (300) but a good real measurement (40).
        let mut fast = node("fast", NodeStatus::Available, 300, 100);
        fast.latency_ms = Some(40);

        // Ranked by the measurement, fast beats slow despite a worse catalog ping.
        assert!(rank_key(&fast) < rank_key(&slow));
    }

    #[test]
    fn rank_key_falls_back_to_catalog_ping_for_unprobed_nodes() {
        // Neither node has been probed, so the catalog ping must decide.
        let a = node("a", NodeStatus::Available, 20, 100);
        let b = node("b", NodeStatus::Available, 80, 100);
        assert!(rank_key(&a) < rank_key(&b));
    }

    #[test]
    fn rank_key_pushes_unknown_latency_behind_known() {
        // A node with no latency at all ranks behind a slower-but-known node,
        // even when its score is vastly higher.
        let unknown = node("u", NodeStatus::Available, 0, 999);
        let known = node("k", NodeStatus::Available, 500, 1);
        assert!(rank_key(&known) < rank_key(&unknown));
    }

    #[test]
    fn rank_key_breaks_latency_ties_by_score() {
        // Equal latency: the higher-score node wins (smaller key, -score).
        let mut lo = node("lo", NodeStatus::Available, 100, 50);
        lo.latency_ms = Some(100);
        let mut hi = node("hi", NodeStatus::Available, 100, 200);
        hi.latency_ms = Some(100);
        assert!(rank_key(&hi) < rank_key(&lo));
    }
}
