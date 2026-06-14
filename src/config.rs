use std::{env, net::SocketAddr, path::PathBuf, time::Duration};

#[derive(Clone, Debug)]
pub struct Config {
    pub data_dir: PathBuf,
    pub web_dir: PathBuf,
    pub catalog_url: String,
    pub control_addr: SocketAddr,
    pub relay_addr: SocketAddr,
    pub tunnel_device: String,
    pub api_token: Option<String>,
    pub openvpn_cmd: String,
    pub openvpn_user: String,
    pub openvpn_pass: String,
    pub refresh_interval: Duration,
    pub connect_timeout: Duration,
    pub max_nodes: usize,
    // P1-3: optional upstream proxy used to fetch the VPNGate catalog.
    pub upstream_proxy: Option<String>,
    // P1-2: optional local relay authentication (SOCKS5 user/pass + HTTP Basic).
    pub relay_user: Option<String>,
    pub relay_pass: Option<String>,
    // P2-4: max concurrent relay connections before rejecting new clients.
    pub relay_max_connections: usize,
    // P1-4: how long a failed node is skipped by the selector.
    pub blacklist_ttl: Duration,
    // P0-1: watchdog tuning.
    pub health_interval: Duration,
    pub health_fail_threshold: u32,
    // P2-2: DNS resolution bound to the tunnel device to prevent leaks.
    pub dns_over_tun: bool,
    pub dns_server: String,
    // P1-1: deep probing spins up temporary OpenVPN tunnels for UDP nodes.
    pub deep_probe: bool,
    pub probe_concurrency: usize,
    pub probe_timeout: Duration,
    // P2-1: geo/ASN enrichment via ip-api.com batch endpoint.
    pub enrich_enabled: bool,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let data_dir = env::var("VGL_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("./gateway_data"));
        let web_dir = env::var("VGL_WEB_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("./web/dist"));
        let control_addr = env::var("VGL_CONTROL")
            .unwrap_or_else(|_| "127.0.0.1:18081".to_string())
            .parse()?;
        let relay_addr = env::var("VGL_RELAY")
            .unwrap_or_else(|_| "127.0.0.1:19080".to_string())
            .parse()?;

        Ok(Self {
            data_dir,
            web_dir,
            catalog_url: env::var("VGL_CATALOG_URL")
                .unwrap_or_else(|_| "https://www.vpngate.net/api/iphone/".to_string()),
            control_addr,
            relay_addr,
            tunnel_device: env::var("VGL_TUN").unwrap_or_else(|_| "vgl0".to_string()),
            api_token: env::var("VGL_TOKEN").ok().filter(|v| !v.trim().is_empty()),
            openvpn_cmd: env::var("OPENVPN_CMD").unwrap_or_else(|_| "openvpn".to_string()),
            openvpn_user: env::var("OPENVPN_AUTH_USER").unwrap_or_else(|_| "vpn".to_string()),
            openvpn_pass: env::var("OPENVPN_AUTH_PASS").unwrap_or_else(|_| "vpn".to_string()),
            refresh_interval: env_duration("VGL_REFRESH_SECONDS", 1260),
            connect_timeout: env_duration("VGL_CONNECT_TIMEOUT_SECONDS", 35),
            max_nodes: env_usize("VGL_MAX_NODES", 300),
            upstream_proxy: env::var("VGL_UPSTREAM_PROXY")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            relay_user: env::var("VGL_RELAY_USER")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            relay_pass: env::var("VGL_RELAY_PASS")
                .ok()
                .filter(|v| !v.is_empty()),
            relay_max_connections: env_usize("VGL_RELAY_MAX_CONNECTIONS", 256),
            blacklist_ttl: env_duration("VGL_BLACKLIST_TTL_SECONDS", 1800),
            health_interval: env_duration("VGL_HEALTH_INTERVAL_SECONDS", 30),
            health_fail_threshold: env_u32("VGL_HEALTH_FAIL_THRESHOLD", 2),
            dns_over_tun: env_bool("VGL_DNS_OVER_TUN", true),
            dns_server: env::var("VGL_DNS_SERVER")
                .unwrap_or_else(|_| "1.1.1.1".to_string()),
            deep_probe: env_bool("VGL_DEEP_PROBE", true),
            probe_concurrency: env_usize("VGL_PROBE_CONCURRENCY", 6),
            probe_timeout: env_duration("VGL_PROBE_TIMEOUT_SECONDS", 8),
            enrich_enabled: env_bool("VGL_ENRICH_ENABLED", true),
        })
    }

    pub fn configs_dir(&self) -> PathBuf {
        self.data_dir.join("configs")
    }

    pub fn nodes_file(&self) -> PathBuf {
        self.data_dir.join("nodes.json")
    }

    pub fn state_file(&self) -> PathBuf {
        self.data_dir.join("state.json")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn auth_file(&self) -> PathBuf {
        self.data_dir.join("openvpn_auth.txt")
    }

    /// P2-1: on-disk cache for enriched IP geo/ASN info.
    pub fn ip_cache_file(&self) -> PathBuf {
        self.data_dir.join("ip_cache.json")
    }
}

fn env_usize(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v: &usize| *v > 0)
        .unwrap_or(default)
}

fn env_u32(name: &str, default: u32) -> u32 {
    env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn env_duration(name: &str, default_secs: u64) -> Duration {
    Duration::from_secs(
        env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default_secs),
    )
}

fn env_bool(name: &str, default: bool) -> bool {
    match env::var(name).ok().map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v.is_empty() => default,
        Some(v) => matches!(v.as_str(), "1" | "true" | "yes" | "on"),
        None => default,
    }
}
