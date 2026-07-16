#![allow(dead_code)]

use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi, ToSchema};
use utoipa_swagger_ui::{Config, SwaggerUi};

use crate::model::{
    ActiveEgress, ConnectRequest, FavoriteRequest, GatewaySettings, LogEntry, Node,
    NodeTestBatchRequest, NodeTestResult, ProviderDescriptor, SelectEgressRequest,
};

#[derive(ToSchema)]
struct ErrorResponse {
    #[schema(example = false)]
    ok: bool,
    #[schema(example = "unauthorized")]
    error: String,
    #[schema(example = true)]
    cancelled: Option<bool>,
}

#[derive(ToSchema)]
struct ProviderListResponse {
    providers: Vec<ProviderDescriptor>,
}

#[derive(ToSchema)]
struct CurrentEgressResponse {
    active: ActiveEgress,
    ready: bool,
    message: String,
}

#[derive(ToSchema)]
struct SelectEgressResponse {
    ok: bool,
    active: ActiveEgress,
}

#[derive(ToSchema)]
struct NodeListResponse {
    nodes: Vec<Node>,
}

#[derive(ToSchema)]
struct LogListResponse {
    logs: Vec<LogEntry>,
}

#[derive(ToSchema)]
struct RelayHealth {
    addr: String,
    ok: bool,
}

#[derive(ToSchema)]
struct TunnelHealth {
    device: String,
    active_node_id: Option<String>,
}

#[derive(ToSchema)]
struct EgressHealth {
    active: ActiveEgress,
    ready: bool,
}

#[derive(ToSchema)]
struct HealthResponse {
    ok: bool,
    relay: RelayHealth,
    tunnel: TunnelHealth,
    egress: EgressHealth,
}

#[derive(ToSchema)]
struct ExitIpResponse {
    ok: bool,
    ip: String,
    latency_ms: u64,
}

#[derive(ToSchema)]
struct SettingsResponse {
    ok: bool,
    settings: GatewaySettings,
}

#[derive(ToSchema)]
struct NodeTestResponse {
    ok: bool,
    result: NodeTestResult,
}

#[derive(ToSchema)]
struct NodeTestsResponse {
    ok: bool,
    tested: usize,
    available: usize,
    results: Vec<NodeTestResult>,
}

#[derive(ToSchema)]
struct RefreshResponse {
    ok: bool,
    count: usize,
}

#[derive(ToSchema)]
struct AutoConnectResponse {
    ok: bool,
    id: String,
    active: ActiveEgress,
}

/// Read the current controller state.
#[utoipa::path(
    get,
    path = "/api/status",
    tag = "Status",
    responses(
        (status = 200, description = "Current runtime status", body = crate::model::RuntimeStatus),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn status() {}

/// Discover installed egress providers and their capabilities.
#[utoipa::path(
    get,
    path = "/api/providers",
    tag = "Egress",
    responses(
        (status = 200, description = "Provider catalog", body = ProviderListResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn providers() {}

/// Read the active egress route.
#[utoipa::path(
    get,
    path = "/api/egress",
    tag = "Egress",
    responses(
        (status = 200, description = "Active route and readiness", body = CurrentEgressResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn current_egress() {}

/// Switch new relay connections to Direct, Tor, or a VPNGate node.
#[utoipa::path(
    post,
    path = "/api/egress/select",
    tag = "Egress",
    request_body(content = SelectEgressRequest, description = "Provider and optional country or node", content_type = "application/json"),
    responses(
        (status = 200, description = "Route activated", body = SelectEgressResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 409, description = "Request superseded by a newer route selection", body = ErrorResponse),
        (status = 502, description = "Provider could not be activated", body = ErrorResponse)
    )
)]
fn select_egress() {}

/// List current VPNGate route candidates.
#[utoipa::path(
    get,
    path = "/api/nodes",
    tag = "VPNGate",
    responses(
        (status = 200, description = "VPNGate node catalog", body = NodeListResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn nodes() {}

/// Read recent controller events.
#[utoipa::path(
    get,
    path = "/api/logs",
    tag = "Status",
    responses(
        (status = 200, description = "In-memory event log", body = LogListResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn logs() {}

/// Check relay and selected-provider readiness.
#[utoipa::path(
    get,
    path = "/api/health",
    tag = "Status",
    responses(
        (status = 200, description = "Health snapshot", body = HealthResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn health() {}

/// Resolve the public IP currently seen through the stable relay.
#[utoipa::path(
    get,
    path = "/api/exit_ip",
    tag = "Status",
    responses(
        (status = 200, description = "Current relay exit IP", body = ExitIpResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 502, description = "Exit IP check failed", body = ErrorResponse)
    )
)]
fn exit_ip() {}

/// Read the persisted VPNGate routing policy.
#[utoipa::path(
    get,
    path = "/api/settings",
    tag = "Settings",
    responses(
        (status = 200, description = "Current routing settings", body = GatewaySettings),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn settings() {}

/// Replace and persist the VPNGate routing policy.
#[utoipa::path(
    post,
    path = "/api/settings",
    tag = "Settings",
    request_body(content = GatewaySettings, content_type = "application/json"),
    responses(
        (status = 200, description = "Settings saved", body = SettingsResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 500, description = "Settings could not be persisted", body = ErrorResponse)
    )
)]
fn update_settings() {}

/// Add or remove a VPNGate node from favorites.
#[utoipa::path(
    post,
    path = "/api/favorite",
    tag = "Settings",
    request_body(content = FavoriteRequest, content_type = "application/json"),
    responses(
        (status = 200, description = "Favorite list updated", body = SettingsResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn favorite() {}

/// Run a TCP reachability probe for one VPNGate node.
#[utoipa::path(
    post,
    path = "/api/test_node",
    tag = "VPNGate",
    request_body(content = ConnectRequest, content_type = "application/json"),
    responses(
        (status = 200, description = "Probe result", body = NodeTestResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 404, description = "Node id was not found", body = ErrorResponse)
    )
)]
fn test_node() {}

/// Probe up to 200 VPNGate nodes concurrently.
#[utoipa::path(
    post,
    path = "/api/test_nodes",
    tag = "VPNGate",
    request_body(content = NodeTestBatchRequest, content_type = "application/json"),
    responses(
        (status = 200, description = "Batch probe results", body = NodeTestsResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse)
    )
)]
fn test_nodes() {}

/// Refresh the live VPNGate catalog.
#[utoipa::path(
    post,
    path = "/api/refresh",
    tag = "VPNGate",
    responses(
        (status = 200, description = "Catalog refreshed", body = RefreshResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 502, description = "Catalog refresh failed", body = ErrorResponse)
    )
)]
fn refresh() {}

/// Select and activate a VPNGate node using the stored policy.
#[utoipa::path(
    post,
    path = "/api/autoconnect",
    tag = "VPNGate",
    responses(
        (status = 200, description = "Selected node activated", body = AutoConnectResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 409, description = "Request superseded by a newer route selection", body = ErrorResponse),
        (status = 404, description = "No candidate matched the policy", body = ErrorResponse),
        (status = 502, description = "Selected node could not be activated", body = ErrorResponse)
    )
)]
fn autoconnect() {}

/// Activate one VPNGate node by id (legacy-compatible endpoint).
#[utoipa::path(
    post,
    path = "/api/connect",
    tag = "VPNGate",
    request_body(content = ConnectRequest, content_type = "application/json"),
    responses(
        (status = 200, description = "Node activated", body = SelectEgressResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 409, description = "Request superseded by a newer route selection", body = ErrorResponse),
        (status = 502, description = "Node could not be activated", body = ErrorResponse)
    )
)]
fn connect() {}

/// Return new relay connections to Direct (legacy-compatible endpoint).
#[utoipa::path(
    post,
    path = "/api/disconnect",
    tag = "Egress",
    responses(
        (status = 200, description = "Direct route activated", body = SelectEgressResponse),
        (status = 401, description = "Missing or invalid control password", body = ErrorResponse),
        (status = 409, description = "Request superseded by a newer route selection", body = ErrorResponse),
        (status = 500, description = "Direct route could not be restored", body = ErrorResponse)
    )
)]
fn disconnect() {}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Véspero Control API",
        version = env!("CARGO_PKG_VERSION"),
        description = "Inspect and switch the egress behind Véspero's stable HTTP/SOCKS5 relay. Use Authorize with the control password stored as VESPERO_TOKEN; enter the password itself without the Bearer prefix."
    ),
    paths(
        status,
        providers,
        current_egress,
        select_egress,
        nodes,
        logs,
        health,
        exit_ip,
        settings,
        update_settings,
        favorite,
        test_node,
        test_nodes,
        refresh,
        autoconnect,
        connect,
        disconnect
    ),
    components(schemas(
        crate::model::ProviderId,
        crate::model::ActiveEgress,
        crate::model::ProviderDescriptor,
        crate::model::SelectEgressRequest,
        crate::model::Node,
        crate::model::NodeStatus,
        crate::model::RuntimeStatus,
        crate::model::ConnectionPhase,
        crate::model::ConnectionProgress,
        crate::model::Diagnosis,
        crate::model::ConnectRequest,
        crate::model::NodeTestBatchRequest,
        crate::model::GatewaySettings,
        crate::model::RouteMode,
        crate::model::RouteIpType,
        crate::model::FavoriteRequest,
        crate::model::LogEntry,
        crate::model::NodeTestResult,
        ErrorResponse,
        ProviderListResponse,
        CurrentEgressResponse,
        SelectEgressResponse,
        NodeListResponse,
        LogListResponse,
        RelayHealth,
        TunnelHealth,
        EgressHealth,
        HealthResponse,
        ExitIpResponse,
        SettingsResponse,
        NodeTestResponse,
        NodeTestsResponse,
        RefreshResponse,
        AutoConnectResponse
    )),
    tags(
        (name = "Status", description = "Runtime state, health, logs, and observed exit IP"),
        (name = "Egress", description = "Provider discovery and route switching"),
        (name = "VPNGate", description = "Volunteer-node catalog, probes, and connection helpers"),
        (name = "Settings", description = "Persisted routing policy and favorites")
    ),
    security(("bearer_auth" = [])),
    modifiers(&SecurityAddon)
)]
pub struct ApiDoc;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("control password")
                        .description(Some(
                            "Control password generated during installation and stored in the root-only configuration",
                        ))
                        .build(),
                ),
            );
        }
    }
}

pub fn swagger_ui() -> SwaggerUi {
    SwaggerUi::new("/docs")
        .url("/openapi.json", ApiDoc::openapi())
        .config(Config::default().try_it_out_enabled(true).filter(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openapi_covers_every_control_route_and_bearer_auth() {
        let document = ApiDoc::openapi();
        let json = serde_json::to_value(document).expect("OpenAPI must serialize");
        let paths = json["paths"].as_object().expect("paths object");

        let expected = [
            "/api/status",
            "/api/providers",
            "/api/egress",
            "/api/egress/select",
            "/api/nodes",
            "/api/logs",
            "/api/health",
            "/api/exit_ip",
            "/api/settings",
            "/api/favorite",
            "/api/test_node",
            "/api/test_nodes",
            "/api/refresh",
            "/api/autoconnect",
            "/api/connect",
            "/api/disconnect",
        ];

        for path in expected {
            assert!(paths.contains_key(path), "OpenAPI is missing {path}");
        }
        assert_eq!(paths.len(), expected.len());
        assert_eq!(
            json["components"]["securitySchemes"]["bearer_auth"]["scheme"],
            "bearer"
        );
        assert_eq!(json["security"][0]["bearer_auth"], serde_json::json!([]));
        assert_eq!(
            json["components"]["schemas"]["ErrorResponse"]["properties"]["ok"]["example"],
            false
        );
        assert_eq!(
            json["components"]["schemas"]["ErrorResponse"]["properties"]["error"]["example"],
            "unauthorized"
        );
    }
}
