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
    // Tor is an optional, managed local client. Véspero never runs a relay.
    pub tor_cmd: String,
    pub tor_socks_addr: SocketAddr,
    pub tor_bootstrap_timeout: Duration,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let data_dir = env_value("VESPERO_DATA_DIR", "VGL_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("./vespero_data"));
        let web_dir = env_value("VESPERO_WEB_DIR", "VGL_WEB_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("./web/dist"));
        let control_addr = env_value("VESPERO_CONTROL", "VGL_CONTROL")
            .unwrap_or_else(|| "127.0.0.1:18081".to_string())
            .parse()?;
        let relay_addr = env_value("VESPERO_RELAY", "VGL_RELAY")
            .unwrap_or_else(|| "127.0.0.1:19080".to_string())
            .parse()?;

        Ok(Self {
            data_dir,
            web_dir,
            catalog_url: env_value("VESPERO_VPNGATE_CATALOG_URL", "VGL_CATALOG_URL")
                .unwrap_or_else(|| "https://www.vpngate.net/api/iphone/".to_string()),
            control_addr,
            relay_addr,
            tunnel_device: env_value("VESPERO_TUN", "VGL_TUN")
                .unwrap_or_else(|| "vespero0".to_string()),
            api_token: env_value("VESPERO_TOKEN", "VGL_TOKEN").filter(|v| !v.trim().is_empty()),
            openvpn_cmd: env_value("VESPERO_OPENVPN_CMD", "OPENVPN_CMD")
                .unwrap_or_else(|| "openvpn".to_string()),
            openvpn_user: env_value("VESPERO_OPENVPN_AUTH_USER", "OPENVPN_AUTH_USER")
                .unwrap_or_else(|| "vpn".to_string()),
            openvpn_pass: env_value("VESPERO_OPENVPN_AUTH_PASS", "OPENVPN_AUTH_PASS")
                .unwrap_or_else(|| "vpn".to_string()),
            refresh_interval: env_duration("VESPERO_REFRESH_SECONDS", "VGL_REFRESH_SECONDS", 1260),
            connect_timeout: env_duration(
                "VESPERO_CONNECT_TIMEOUT_SECONDS",
                "VGL_CONNECT_TIMEOUT_SECONDS",
                35,
            ),
            max_nodes: env_usize("VESPERO_MAX_NODES", "VGL_MAX_NODES", 300),
            upstream_proxy: env_value("VESPERO_UPSTREAM_PROXY", "VGL_UPSTREAM_PROXY")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            relay_user: env_value("VESPERO_RELAY_USER", "VGL_RELAY_USER")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            relay_pass: env_value("VESPERO_RELAY_PASS", "VGL_RELAY_PASS").filter(|v| !v.is_empty()),
            relay_max_connections: env_usize(
                "VESPERO_RELAY_MAX_CONNECTIONS",
                "VGL_RELAY_MAX_CONNECTIONS",
                256,
            ),
            blacklist_ttl: env_duration(
                "VESPERO_BLACKLIST_TTL_SECONDS",
                "VGL_BLACKLIST_TTL_SECONDS",
                1800,
            ),
            health_interval: env_duration(
                "VESPERO_HEALTH_INTERVAL_SECONDS",
                "VGL_HEALTH_INTERVAL_SECONDS",
                30,
            ),
            health_fail_threshold: env_u32(
                "VESPERO_HEALTH_FAIL_THRESHOLD",
                "VGL_HEALTH_FAIL_THRESHOLD",
                2,
            ),
            dns_over_tun: env_bool("VESPERO_DNS_OVER_TUN", "VGL_DNS_OVER_TUN", true),
            dns_server: env_value("VESPERO_DNS_SERVER", "VGL_DNS_SERVER")
                .unwrap_or_else(|| "1.1.1.1".to_string()),
            deep_probe: env_bool("VESPERO_DEEP_PROBE", "VGL_DEEP_PROBE", true),
            probe_concurrency: env_usize("VESPERO_PROBE_CONCURRENCY", "VGL_PROBE_CONCURRENCY", 6),
            probe_timeout: env_duration(
                "VESPERO_PROBE_TIMEOUT_SECONDS",
                "VGL_PROBE_TIMEOUT_SECONDS",
                8,
            ),
            enrich_enabled: env_bool("VESPERO_ENRICH_ENABLED", "VGL_ENRICH_ENABLED", true),
            tor_cmd: env_value("VESPERO_TOR_CMD", "VGL_TOR_CMD")
                .unwrap_or_else(|| "tor".to_string()),
            tor_socks_addr: env_value("VESPERO_TOR_SOCKS", "VGL_TOR_SOCKS")
                .unwrap_or_else(|| "127.0.0.1:19050".to_string())
                .parse()?,
            tor_bootstrap_timeout: env_duration(
                "VESPERO_TOR_BOOTSTRAP_TIMEOUT_SECONDS",
                "VGL_TOR_BOOTSTRAP_TIMEOUT_SECONDS",
                60,
            ),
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

    pub fn openvpn_pid_file(&self) -> PathBuf {
        self.data_dir.join("openvpn.pid")
    }

    /// P2-1: on-disk cache for enriched IP geo/ASN info.
    pub fn ip_cache_file(&self) -> PathBuf {
        self.data_dir.join("ip_cache.json")
    }

    pub fn tor_dir(&self) -> PathBuf {
        self.data_dir.join("tor")
    }

    pub fn torrc_file(&self) -> PathBuf {
        self.tor_dir().join("torrc")
    }
}

fn env_value(primary: &str, legacy: &str) -> Option<String> {
    env::var(primary).ok().or_else(|| env::var(legacy).ok())
}

fn env_usize(primary: &str, legacy: &str, default: usize) -> usize {
    env_value(primary, legacy)
        .and_then(|v| v.parse().ok())
        .filter(|v: &usize| *v > 0)
        .unwrap_or(default)
}

fn env_u32(primary: &str, legacy: &str, default: u32) -> u32 {
    env_value(primary, legacy)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn env_duration(primary: &str, legacy: &str, default_secs: u64) -> Duration {
    Duration::from_secs(
        env_value(primary, legacy)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default_secs),
    )
}

fn env_bool(primary: &str, legacy: &str, default: bool) -> bool {
    match env_value(primary, legacy).map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v.is_empty() => default,
        Some(v) => matches!(v.as_str(), "1" | "true" | "yes" | "on"),
        None => default,
    }
}
