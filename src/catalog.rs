use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use base64::Engine;
use csv::StringRecord;
use reqwest::header::{ACCEPT, CACHE_CONTROL, PRAGMA, USER_AGENT};
use tokio::process::Command;

use crate::{
    config::Config,
    model::{Node, NodeStatus},
};

pub async fn fetch_nodes(cfg: &Config) -> anyhow::Result<Vec<Node>> {
    let text = fetch_catalog_text(cfg).await?;

    parse_catalog_csv(&text, cfg.max_nodes)
}

async fn fetch_catalog_text(cfg: &Config) -> anyhow::Result<String> {
    let mut builder = reqwest::Client::builder()
        .http1_only()
        .user_agent("Mozilla/5.0 (compatible; Vespero/0.1; +https://github.com/tianrking/Vespero)")
        // The public catalog is roughly a megabyte and occasionally stalls or
        // returns a transient 5xx. Leave enough room for slower VPS routes;
        // the curl fallback below adds bounded retries for those transient
        // failures.
        .timeout(std::time::Duration::from_secs(25));
    // P1-3: route the catalog fetch through an upstream proxy when configured,
    // for VPS hosts where vpngate.net is blocked or polluted.
    if let Some(proxy_url) = &cfg.upstream_proxy {
        builder = builder.proxy(reqwest::Proxy::all(proxy_url)?);
    }
    let client = builder.build()?;
    let reqwest_result = match client
        .get(&cfg.catalog_url)
        .header(USER_AGENT, "Mozilla/5.0 (compatible; Vespero/0.1)")
        .header(ACCEPT, "text/plain, text/csv, */*")
        .header(CACHE_CONTROL, "no-cache")
        .header(PRAGMA, "no-cache")
        .send()
        .await
    {
        Ok(res) => match res.error_for_status() {
            Ok(res) => res.text().await,
            Err(err) => Err(err),
        },
        Err(err) => Err(err),
    };

    match reqwest_result {
        Ok(text) => Ok(text),
        Err(reqwest_err) => fetch_catalog_text_with_curl(cfg)
            .await
            .with_context(|| format!("reqwest fetch failed first: {reqwest_err}")),
    }
}

async fn fetch_catalog_text_with_curl(cfg: &Config) -> anyhow::Result<String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-fsSL")
        .arg("--http1.1")
        .arg("--max-time")
        .arg("30")
        .arg("--retry")
        .arg("2")
        .arg("--retry-delay")
        .arg("1")
        .arg("--retry-all-errors")
        .arg("-A")
        .arg("Mozilla/5.0 (compatible; Vespero/0.1)");
    // P1-3: keep the curl fallback consistent with the reqwest path.
    if let Some(proxy_url) = &cfg.upstream_proxy {
        cmd.arg("--proxy").arg(proxy_url);
    }
    cmd.arg(&cfg.catalog_url);
    let output = cmd
        .output()
        .await
        .context("failed to run curl fallback for catalog fetch")?;
    if !output.status.success() {
        bail!(
            "curl fallback failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

pub fn parse_catalog_csv(text: &str, max_nodes: usize) -> anyhow::Result<Vec<Node>> {
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('*'))
        .map(|line| line.to_string())
        .collect();
    if lines.is_empty() {
        bail!("upstream catalog returned an empty list");
    }
    if let Some(first) = lines.first_mut()
        && first.starts_with('#')
    {
        *first = first.trim_start_matches('#').to_string();
    }

    let csv_text = lines.join("\n");
    let mut reader = csv::Reader::from_reader(csv_text.as_bytes());
    let headers = reader.headers()?.clone();
    let mut nodes = Vec::new();

    for rec in reader.records().take(max_nodes) {
        let rec = rec?;
        if let Some(node) = row_to_node(&headers, &rec)? {
            nodes.push(node);
        }
    }

    if nodes.is_empty() {
        bail!("upstream catalog did not contain usable tunnel entries");
    }
    nodes.sort_by_key(|n| (n.ping <= 0, n.ping, -n.score));
    Ok(nodes)
}

fn row_to_node(headers: &StringRecord, rec: &StringRecord) -> anyhow::Result<Option<Node>> {
    let get = |name: &str| -> &str {
        headers
            .iter()
            .position(|h| h == name)
            .and_then(|idx| rec.get(idx))
            .unwrap_or("")
    };

    let encoded = get("OpenVPN_ConfigData_Base64");
    if encoded.is_empty() {
        return Ok(None);
    }
    let config_bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .context("failed to decode OpenVPN config")?;
    let config_text = String::from_utf8_lossy(&config_bytes).to_string();

    let (remote_host, remote_port, proto) = parse_remote(&config_text, get("IP"));
    if remote_host.is_empty() || remote_port == 0 {
        return Ok(None);
    }

    let country_short = get("CountryShort").to_string();
    let ip = get("IP").to_string();
    let id = safe_id(&format!(
        "{}_{}_{}_{}",
        if country_short.is_empty() {
            "XX"
        } else {
            &country_short
        },
        if ip.is_empty() { &remote_host } else { &ip },
        remote_port,
        proto
    ));

    Ok(Some(Node {
        id,
        country: get("CountryLong").to_string(),
        country_short,
        host_name: get("HostName").to_string(),
        ip,
        remote_host,
        remote_port,
        proto,
        score: parse_i64(get("Score")),
        ping: parse_i64(get("Ping")),
        speed: parse_i64(get("Speed")),
        sessions: parse_i64(get("NumVpnSessions")),
        config_text,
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
    }))
}

pub fn parse_remote(config: &str, fallback_host: &str) -> (String, u16, String) {
    let mut host = fallback_host.to_string();
    let mut port: u16 = 0;
    // Proto is resolved with OpenVPN's precedence: a per-endpoint inline proto
    // on the chosen `remote` beats the global `proto` directive.
    let mut global_proto: Option<String> = None;
    let mut remote_proto: Option<String> = None;
    // OpenVPN walks multiple `remote` lines in order for failover; the first is
    // the primary endpoint, so we capture it and ignore the rest. Previously
    // the loop overwrote on every `remote`, silently picking the last.
    let mut remote_seen = false;

    for raw in config.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        match keyword.to_ascii_lowercase().as_str() {
            "proto" => {
                if let Some(p) = parts.next() {
                    global_proto = Some(p.to_ascii_lowercase());
                }
            }
            "remote" if !remote_seen => {
                remote_seen = true;
                if let Some(h) = parts.next() {
                    host = h.to_string();
                }
                // OpenVPN defaults the remote port to 1194 when omitted; the
                // old `parts.len() >= 3` guard dropped such endpoints entirely.
                port = parts
                    .next()
                    .and_then(|v| v.parse::<u16>().ok())
                    .unwrap_or(1194);
                if let Some(p) = parts.next() {
                    remote_proto = Some(p.to_ascii_lowercase());
                }
            }
            _ => {}
        }
    }

    let proto = remote_proto
        .or(global_proto)
        .unwrap_or_else(|| "unknown".to_string());
    (host, port, proto)
}

fn safe_id(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches(['_', '.', '-']);
    if trimmed.is_empty() {
        format!(
            "node_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        )
    } else {
        trimmed.to_string()
    }
}

fn parse_i64(value: &str) -> i64 {
    value.parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use base64::Engine;

    use super::*;

    #[test]
    fn parses_remote_line() {
        let cfg = "client\nproto tcp\nremote 203.0.113.10 443\n";
        let (host, port, proto) = parse_remote(cfg, "");
        assert_eq!(host, "203.0.113.10");
        assert_eq!(port, 443);
        assert_eq!(proto, "tcp");
    }

    #[test]
    fn parse_remote_picks_first_of_multiple_remotes() {
        // OpenVPN failover lists are tried in order; the first is primary.
        let cfg = "client\nremote a.example.com 443\nremote b.example.com 1194\n";
        let (host, port, _) = parse_remote(cfg, "");
        assert_eq!(host, "a.example.com");
        assert_eq!(port, 443);
    }

    #[test]
    fn parse_remote_defaults_missing_port_to_1194() {
        // A `remote host` with no port is valid OpenVPN and defaults to 1194;
        // it must not be dropped (which would set port 0 and discard the node).
        let cfg = "client\nremote 203.0.113.10\n";
        let (host, port, _) = parse_remote(cfg, "");
        assert_eq!(host, "203.0.113.10");
        assert_eq!(port, 1194);
    }

    #[test]
    fn parse_remote_inline_proto_beats_directive() {
        // A per-endpoint proto on the remote line overrides the global directive.
        let cfg = "client\nproto udp\nremote 203.0.113.10 443 tcp\n";
        let (_, _, proto) = parse_remote(cfg, "");
        assert_eq!(proto, "tcp");
    }

    #[test]
    fn parse_remote_inline_proto_wins_regardless_of_order() {
        // Even when the directive appears after the remote, the endpoint's own
        // proto spec must win (previously the later directive overwrote it).
        let cfg = "client\nremote 203.0.113.10 443 tcp\nproto udp\n";
        let (_, _, proto) = parse_remote(cfg, "");
        assert_eq!(proto, "tcp");
    }

    #[test]
    fn parse_remote_uses_proto_directive_when_no_inline() {
        let cfg = "client\nproto udp\nremote 203.0.113.10 1194\n";
        let (_, _, proto) = parse_remote(cfg, "");
        assert_eq!(proto, "udp");
    }

    #[test]
    fn parse_remote_unknown_proto_when_unspecified() {
        let cfg = "client\nremote 203.0.113.10 443\n";
        let (_, _, proto) = parse_remote(cfg, "");
        assert_eq!(proto, "unknown");
    }

    #[test]
    fn parse_remote_falls_back_to_host_arg_when_no_remote() {
        // No `remote` line at all: keep the supplied fallback host, port stays 0
        // so the caller can drop the entry as before.
        let cfg = "client\nproto tcp\n";
        let (host, port, proto) = parse_remote(cfg, "198.51.100.7");
        assert_eq!(host, "198.51.100.7");
        assert_eq!(port, 0);
        assert_eq!(proto, "tcp");
    }

    #[test]
    fn parses_catalog_csv() {
        let conf = "client\nproto udp\nremote 198.51.100.1 1194\n";
        let encoded = base64::engine::general_purpose::STANDARD.encode(conf);
        let body = format!(
            "*vpn_servers\n#HostName,IP,Score,Ping,Speed,CountryLong,CountryShort,NumVpnSessions,Uptime,TotalUsers,TotalTraffic,LogType,Operator,Message,OpenVPN_ConfigData_Base64\nhost1,198.51.100.1,100,20,3000,Japan,JP,4,1,1,1,2weeks,op,msg,{encoded}\n"
        );
        let nodes = parse_catalog_csv(&body, 10).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].remote_port, 1194);
        assert_eq!(nodes[0].country_short, "JP");
    }
}
