use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    #[default]
    Direct,
    Vpngate,
    Tor,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ActiveEgress {
    pub provider: ProviderId,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub since: i64,
}

impl Default for ActiveEgress {
    fn default() -> Self {
        Self {
            provider: ProviderId::Direct,
            label: "Direct".to_string(),
            country: None,
            node_id: None,
            since: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct ProviderDescriptor {
    pub id: ProviderId,
    pub name: &'static str,
    pub kind: &'static str,
    pub description: &'static str,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<String>,
    pub supports_countries: bool,
    pub supports_nodes: bool,
    pub tcp_only: bool,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
pub struct SelectEgressRequest {
    pub provider: ProviderId,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct Node {
    pub id: String,
    pub country: String,
    pub country_short: String,
    pub host_name: String,
    pub ip: String,
    pub remote_host: String,
    pub remote_port: u16,
    pub proto: String,
    pub score: i64,
    pub ping: i64,
    pub speed: i64,
    pub sessions: i64,
    pub config_text: String,
    #[schema(value_type = Option<u64>)]
    pub latency_ms: Option<u128>,
    pub status: NodeStatus,
    pub last_error: Option<String>,
    /// P1-4: epoch seconds until which this node is temporarily skipped by the selector.
    #[serde(default)]
    pub blacklisted_until: Option<i64>,
    /// P2-1: geo/ASN enrichment fields populated by `enrich::enrich_nodes`.
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub asn: String,
    #[serde(default)]
    pub as_name: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub ip_type: String,
    #[serde(default)]
    pub quality: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    New,
    Available,
    Failed,
    Active,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct RuntimeStatus {
    pub active_node_id: Option<String>,
    pub connecting: bool,
    pub relay_addr: String,
    pub control_addr: String,
    pub last_message: String,
    pub last_refresh_at: Option<i64>,
    pub node_count: usize,
    pub auth_enabled: bool,
    /// P2-3: structured diagnosis attached to the most recent failure (if any).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_diagnosis: Option<Diagnosis>,
    /// P1-2: true when the local relay requires SOCKS5/HTTP auth credentials.
    #[serde(default)]
    pub relay_auth_enabled: bool,
    /// The provider currently used for new relay connections. `active_node_id`
    /// remains for compatibility with pre-Véspero VPNGate clients.
    #[serde(default)]
    pub active_egress: ActiveEgress,
    #[serde(default = "default_true")]
    pub egress_ready: bool,
    #[serde(default)]
    pub connection: ConnectionProgress,
}

impl RuntimeStatus {
    pub fn new(relay_addr: String, control_addr: String, auth_enabled: bool) -> Self {
        Self {
            active_node_id: None,
            connecting: false,
            relay_addr,
            control_addr,
            last_message: "starting".to_string(),
            last_refresh_at: None,
            node_count: 0,
            auth_enabled,
            last_diagnosis: None,
            relay_auth_enabled: false,
            active_egress: ActiveEgress::default(),
            egress_ready: true,
            connection: ConnectionProgress::default(),
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionPhase {
    #[default]
    Ready,
    Queued,
    StoppingPrevious,
    Preparing,
    Starting,
    Connecting,
    Authenticating,
    ConfiguringTunnel,
    Verifying,
    Connected,
    Cancelled,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ConnectionProgress {
    pub operation_id: u64,
    pub phase: ConnectionPhase,
    pub percent: u8,
    pub provider: ProviderId,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub message: String,
    pub cancellable: bool,
    pub started_at: i64,
    pub updated_at: i64,
}

impl Default for ConnectionProgress {
    fn default() -> Self {
        Self {
            operation_id: 0,
            phase: ConnectionPhase::Ready,
            percent: 100,
            provider: ProviderId::Direct,
            label: "Direct".to_string(),
            country: None,
            node_id: None,
            message: "Ready".to_string(),
            cancellable: false,
            started_at: 0,
            updated_at: 0,
        }
    }
}

/// P2-3: a structured, code-tagged diagnosis surfaced to the UI in place of raw error strings.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct Diagnosis {
    pub code: i32,
    pub tag: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

/// P2-1: cached geo/ASN lookup result keyed by IP in `ip_cache.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CachedIpInfo {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub asn: String,
    #[serde(default)]
    pub as_name: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub ip_type: String,
    #[serde(default)]
    pub quality: String,
    #[serde(default)]
    pub cached_at: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ConnectRequest {
    pub id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NodeTestBatchRequest {
    pub ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct GatewaySettings {
    pub connection_enabled: bool,
    pub route_mode: RouteMode,
    pub country: String,
    pub fixed_node_id: String,
    pub favorite_node_ids: BTreeSet<String>,
    pub fallback_to_any: bool,
    /// P2-1: restrict selection by enriched IP type (all/residential/hosting).
    #[serde(default)]
    pub routing_ip_type: RouteIpType,
}

impl Default for GatewaySettings {
    fn default() -> Self {
        Self {
            connection_enabled: true,
            route_mode: RouteMode::Auto,
            country: String::new(),
            fixed_node_id: String::new(),
            favorite_node_ids: BTreeSet::new(),
            fallback_to_any: true,
            routing_ip_type: RouteIpType::All,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RouteMode {
    Auto,
    FixedCountry,
    FixedNode,
    Favorites,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RouteIpType {
    #[default]
    All,
    Residential,
    Hosting,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FavoriteRequest {
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct LogEntry {
    pub ts: i64,
    pub level: String,
    pub module: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct NodeTestResult {
    pub id: String,
    pub ok: bool,
    #[schema(value_type = Option<u64>)]
    pub latency_ms: Option<u128>,
    pub message: String,
}
