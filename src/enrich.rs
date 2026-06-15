//! P2-1: geo/ASN enrichment of node IPs via the ip-api.com batch endpoint.
//!
//! Only the *public VPNGate relay IPs* (not user traffic) are sent to the
//! lookup service. Results are cached on disk (`ip_cache.json`) for 7 days so a
//! refresh cycle does not re-query ip-api. The enriched `ip_type` field powers
//! the `routing_ip_type` selector restriction.

use std::{collections::HashMap, time::Duration};

use anyhow::Context;
use serde_json::Value;
use tracing::warn;

use crate::{
    model::CachedIpInfo,
    store::{AppState, save_nodes, unix_now},
};

const CACHE_TTL_SECS: i64 = 7 * 24 * 3600;
const BATCH_URL: &str = "http://ip-api.com/batch\
    ?fields=status,query,country,regionName,city,isp,org,as,asname,proxy,hosting,mobile\
    &lang=zh-CN";

/// Enrich any nodes whose IP info is missing or stale, then write the enriched
/// fields back onto the nodes. Safe to call repeatedly — the cache short-circuits.
pub async fn enrich_nodes(state: &AppState) {
    if !state.cfg.enrich_enabled {
        return;
    }
    let mut cache = load_cache(&state.cfg.ip_cache_file()).await;
    let now = unix_now();

    // Find IPs needing a fresh lookup.
    let to_query: Vec<String> = {
        let nodes = state.nodes.read().await;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for n in nodes.iter() {
            let ip = if !n.ip.is_empty() {
                &n.ip
            } else {
                &n.remote_host
            };
            if ip.is_empty() {
                continue;
            }
            let fresh = cache
                .get(ip)
                .map(|c| now - c.cached_at < CACHE_TTL_SECS)
                .unwrap_or(false);
            if !fresh && seen.insert(ip.clone()) {
                out.push(ip.clone());
            }
        }
        out
    };

    if to_query.is_empty() {
        apply_cache(state, &cache).await;
        return;
    }

    for chunk in to_query.chunks(100) {
        match query_batch(chunk).await {
            Ok(map) => cache.extend(map),
            Err(err) => {
                warn!("enrich batch failed: {err}");
                break;
            }
        }
    }
    let _ = save_cache(&state.cfg.ip_cache_file(), &cache).await;
    apply_cache(state, &cache).await;
}

/// Copy cached fields onto nodes whose IP is known, persisting once if changed.
async fn apply_cache(state: &AppState, cache: &HashMap<String, CachedIpInfo>) {
    // Snapshot under the write lock and persist after releasing it, so readers
    // are not blocked on the disk write. See `probe::probe_node` for rationale.
    let snapshot = {
        let mut nodes = state.nodes.write().await;
        let mut changed = false;
        for n in nodes.iter_mut() {
            let ip = if !n.ip.is_empty() {
                &n.ip
            } else {
                &n.remote_host
            };
            let Some(info) = cache.get(ip) else {
                continue;
            };
            if n.owner != info.owner
                || n.asn != info.asn
                || n.location != info.location
                || n.ip_type != info.ip_type
            {
                n.owner = info.owner.clone();
                n.asn = info.asn.clone();
                n.as_name = info.as_name.clone();
                n.location = info.location.clone();
                n.ip_type = info.ip_type.clone();
                n.quality = info.quality.clone();
                changed = true;
            }
        }
        if changed {
            Some(nodes.clone())
        } else {
            None
        }
    };
    if let Some(nodes) = snapshot {
        let _ = save_nodes(&state.cfg, &nodes).await;
    }
}

async fn query_batch(ips: &[String]) -> anyhow::Result<HashMap<String, CachedIpInfo>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?;
    let resp = client
        .post(BATCH_URL)
        .json(ips)
        .send()
        .await?
        .error_for_status()?;
    let items: Vec<Value> = resp.json().await.context("decode ip-api batch")?;
    let now = unix_now();
    let mut out = HashMap::new();
    for item in items {
        if item.get("status").and_then(|s| s.as_str()) != Some("success") {
            continue;
        }
        let query = item
            .get("query")
            .and_then(|q| q.as_str())
            .unwrap_or_default()
            .to_string();
        if query.is_empty() {
            continue;
        }
        out.insert(
            query,
            CachedIpInfo {
                owner: str_field(&item, &["org", "isp"]),
                asn: str_field(&item, &["as"]),
                as_name: str_field(&item, &["asname"]),
                location: join_location(&item),
                ip_type: classify_type(&item),
                quality: classify_quality(&item),
                cached_at: now,
            },
        );
    }
    Ok(out)
}

fn str_field(item: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = item.get(k).and_then(|v| v.as_str())
            && !s.is_empty()
        {
            return s.to_string();
        }
    }
    String::new()
}

fn flag(item: &Value, key: &str) -> bool {
    item.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn classify_type(item: &Value) -> String {
    if flag(item, "mobile") {
        "mobile".into()
    } else if flag(item, "hosting") || flag(item, "proxy") {
        "hosting".into()
    } else {
        "residential".into()
    }
}

fn classify_quality(item: &Value) -> String {
    if flag(item, "proxy") {
        "proxy".into()
    } else if flag(item, "hosting") {
        "datacenter".into()
    } else if flag(item, "mobile") {
        "mobile".into()
    } else {
        "normal".into()
    }
}

fn join_location(item: &Value) -> String {
    let parts: Vec<&str> = ["country", "regionName", "city"]
        .iter()
        .filter_map(|k| item.get(k).and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
        .collect();
    parts.join(" ")
}

async fn load_cache(path: &std::path::Path) -> HashMap<String, CachedIpInfo> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => HashMap::new(),
    }
}

async fn save_cache(
    path: &std::path::Path,
    cache: &HashMap<String, CachedIpInfo>,
) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    let text = serde_json::to_string_pretty(cache)?;
    tokio::fs::write(&tmp, text).await?;
    tokio::fs::rename(tmp, path).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_residential_vs_hosting() {
        assert_eq!(classify_type(&json!({})), "residential");
        assert_eq!(classify_type(&json!({"hosting": true})), "hosting");
        assert_eq!(classify_type(&json!({"proxy": true})), "hosting");
        assert_eq!(classify_type(&json!({"mobile": true})), "mobile");
    }

    #[test]
    fn joins_location_dropping_empty() {
        assert_eq!(
            join_location(&json!({"country": "日本", "regionName": "", "city": "东京"})),
            "日本 东京"
        );
    }
}
