use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use serde_json::json;
use std::collections::HashMap;
use tower_http::{services::ServeDir, trace::TraceLayer};

use crate::{
    catalog::fetch_nodes,
    model::{
        ConnectRequest, FavoriteRequest, GatewaySettings, Node, NodeStatus, NodeTestBatchRequest,
        ProviderId, SelectEgressRequest,
    },
    probe, selection,
    store::{AppState, save_nodes, save_runtime, save_settings, unix_now},
};

pub fn router(state: AppState) -> Router {
    let web_dir = state.cfg.web_dir.clone();
    Router::new()
        .merge(crate::api_docs::swagger_ui())
        .route("/api/status", get(status))
        .route("/api/local-proxy", get(local_status).post(local_select))
        .route("/api/providers", get(providers))
        .route("/api/egress", get(current_egress))
        .route("/api/egress/select", post(select_egress))
        .route("/api/nodes", get(nodes))
        .route("/api/logs", get(logs))
        .route("/api/health", get(health))
        .route("/api/exit_ip", get(exit_ip))
        .route("/api/settings", get(settings).post(update_settings))
        .route("/api/favorite", post(toggle_favorite))
        .route("/api/test_node", post(test_node))
        .route("/api/test_nodes", post(test_nodes))
        .route("/api/refresh", post(refresh))
        .route("/api/autoconnect", post(autoconnect))
        .route("/api/connect", post(connect))
        .route("/api/disconnect", post(disconnect))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
        .fallback_service(ServeDir::new(web_dir).append_index_html_on_directories(true))
}

// Only expose the companion on a loopback control server. Never forward
// console credentials, environment proxies or redirects to the companion.
async fn local_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> axum::response::Response {
    local_request(&state, &headers, None).await
}

#[derive(serde::Deserialize)]
struct LocalSelection {
    ip: String,
}

async fn local_select(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(selection): Json<LocalSelection>,
) -> axum::response::Response {
    local_request(&state, &headers, Some(selection.ip)).await
}

async fn local_request(
    state: &AppState,
    headers: &HeaderMap,
    ip: Option<String>,
) -> axum::response::Response {
    if !state.cfg.control_addr.ip().is_loopback() || authorize(state, headers).is_err() {
        return unauthorized_response();
    }
    let unavailable = || {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"Start vespero-local on port 8888"})),
        )
            .into_response()
    };
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(3))
        .build()
    else {
        return unavailable();
    };
    if let Some(ip) = ip {
        if ip != "auto" && ip.parse::<std::net::Ipv4Addr>().is_err() {
            return (StatusCode::BAD_REQUEST, Json(json!({"error":"Invalid IP"}))).into_response();
        }
        return match client
            .post("http://127.0.0.1:8888/select")
            .query(&[("ip", ip)])
            .header("X-Vespero", "1")
            .send()
            .await
        {
            Ok(res) if res.status() == StatusCode::ACCEPTED => {
                Json(json!({"ok":true})).into_response()
            }
            Ok(res) if res.status() == StatusCode::BAD_REQUEST => (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"Node no longer available"})),
            )
                .into_response(),
            _ => unavailable(),
        };
    }
    if let Ok(res) = client.get("http://127.0.0.1:8888/status").send().await
        && res.status().is_success()
        && let Ok(body) = res.json::<serde_json::Value>().await
        && body["Message"].is_string()
        && body["Country"].is_string()
    {
        return Json(body).into_response();
    }
    unavailable()
}

async fn status(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let runtime = state.runtime.read().await.clone();
    Json(runtime).into_response()
}

async fn providers(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    Json(json!({ "providers": crate::egress::descriptors(&state).await })).into_response()
}

async fn current_egress(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let active = state.runtime.read().await.active_egress.clone();
    let runtime = state.runtime.read().await;
    Json(json!({
        "active": active,
        "ready": runtime.egress_ready,
        "message": runtime.last_message
    }))
    .into_response()
}

async fn select_egress(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SelectEgressRequest>,
) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    match crate::egress::select(&state, payload).await {
        Ok(active) => Json(json!({ "ok": true, "active": active })).into_response(),
        Err(err) => egress_error_response(err, StatusCode::BAD_GATEWAY),
    }
}

async fn nodes(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let nodes = state.nodes.read().await.clone();
    Json(json!({ "nodes": nodes })).into_response()
}

async fn logs(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let logs = state.logs.read().await.clone();
    Json(json!({ "logs": logs })).into_response()
}

async fn settings(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let settings = state.settings.read().await.clone();
    Json(settings).into_response()
}

async fn update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<GatewaySettings>,
) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    {
        let mut guard = state.settings.write().await;
        *guard = payload.clone();
    }
    state
        .log("INFO", "settings", "routing settings updated")
        .await;
    match save_settings(&state.cfg, &payload).await {
        Ok(()) => Json(json!({ "ok": true, "settings": payload })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn toggle_favorite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<FavoriteRequest>,
) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let settings = {
        let mut guard = state.settings.write().await;
        if guard.favorite_node_ids.contains(&payload.id) {
            guard.favorite_node_ids.remove(&payload.id);
        } else {
            guard.favorite_node_ids.insert(payload.id);
        }
        guard.clone()
    };
    save_settings(&state.cfg, &settings).await.ok();
    state.log("INFO", "settings", "favorite list updated").await;
    Json(json!({ "ok": true, "settings": settings })).into_response()
}

async fn health(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let relay_ok = selection::relay_listening(&state).await;
    let runtime = state.runtime.read().await.clone();
    Json(json!({
        "ok": relay_ok && runtime.egress_ready,
        "relay": {
            "addr": state.cfg.relay_addr.to_string(),
            "ok": relay_ok
        },
        "tunnel": {
            "device": state.cfg.tunnel_device,
            "active_node_id": runtime.active_node_id
        },
        "egress": {
            "active": runtime.active_egress,
            "ready": runtime.egress_ready
        }
    }))
    .into_response()
}

async fn exit_ip(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    match selection::check_exit_ip(&state).await {
        Ok((ip, latency_ms)) => {
            Json(json!({ "ok": true, "ip": ip, "latency_ms": latency_ms })).into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn refresh(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    match do_refresh(&state).await {
        Ok(count) => Json(json!({ "ok": true, "count": count })).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn test_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ConnectRequest>,
) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    match probe::probe_node(&state, &payload.id).await {
        Some(result) => Json(json!({ "ok": true, "result": result })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "node not found" })),
        )
            .into_response(),
    }
}

async fn test_nodes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<NodeTestBatchRequest>,
) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    let ids: Vec<String> = payload.ids.iter().take(200).cloned().collect();
    let results = probe::probe_nodes(&state, &ids, state.cfg.probe_concurrency).await;
    let available = results.iter().filter(|result| result.ok).count();
    Json(json!({
        "ok": true,
        "tested": results.len(),
        "available": available,
        "results": results
    }))
    .into_response()
}

async fn autoconnect(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    match selection::select_node(&state).await {
        Some(node_id) => match crate::egress::select(
            &state,
            SelectEgressRequest {
                provider: ProviderId::Vpngate,
                node_id: Some(node_id.clone()),
                country: None,
            },
        )
        .await
        {
            Ok(active) => {
                Json(json!({ "ok": true, "id": node_id, "active": active })).into_response()
            }
            Err(err) => egress_error_response(err, StatusCode::BAD_GATEWAY),
        },
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "no route candidate matched current settings" })),
        )
            .into_response(),
    }
}

async fn connect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ConnectRequest>,
) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    match crate::egress::select(
        &state,
        SelectEgressRequest {
            provider: ProviderId::Vpngate,
            node_id: Some(payload.id),
            country: None,
        },
    )
    .await
    {
        Ok(active) => Json(json!({ "ok": true, "active": active })).into_response(),
        Err(err) => egress_error_response(err, StatusCode::BAD_GATEWAY),
    }
}

async fn disconnect(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if authorize(&state, &headers).is_err() {
        return unauthorized_response();
    }
    match crate::egress::select(
        &state,
        SelectEgressRequest {
            provider: ProviderId::Direct,
            node_id: None,
            country: None,
        },
    )
    .await
    {
        Ok(active) => Json(json!({ "ok": true, "active": active })).into_response(),
        Err(err) => egress_error_response(err, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn egress_error_response(err: anyhow::Error, fallback: StatusCode) -> axum::response::Response {
    let cancelled = crate::transition::is_cancelled(&err);
    (
        if cancelled {
            StatusCode::CONFLICT
        } else {
            fallback
        },
        Json(json!({
            "ok": false,
            "cancelled": cancelled,
            "error": err.to_string()
        })),
    )
        .into_response()
}

pub async fn do_refresh(state: &AppState) -> anyhow::Result<usize> {
    let mut fresh_nodes = match fetch_nodes(&state.cfg).await {
        Ok(n) => n,
        Err(err) => {
            // P2-3: attach a structured diagnosis so the UI can show a hint.
            let diag = crate::diagnostics::diagnose_api_failure(&err);
            let mut runtime = state.runtime.write().await;
            runtime.last_diagnosis = Some(diag);
            runtime.last_message = format!("refresh failed: {err}");
            let _ = save_runtime(&state.cfg, &runtime).await;
            return Err(err);
        }
    };
    let settings = state.settings.read().await.clone();
    let active_id = state.runtime.read().await.active_node_id.clone();
    let count = fresh_nodes.len();
    {
        // Snapshot under the write lock, then persist after release so readers
        // (HTTP API, select_node, watchdog) are not blocked while the full node
        // list is serialized and atomically rewritten. See probe::probe_node.
        let snapshot = {
            let mut guard = state.nodes.write().await;
            // P0-2: preserve runtime-derived state across refreshes instead of
            // discarding it. Status is recomputed (active/favorite), but measured
            // latency, blacklist TTL, and enriched IP info are carried over from
            // the prior node with the same id.
            let prior: HashMap<String, &Node> = guard.iter().map(|n| (n.id.clone(), n)).collect();
            for node in fresh_nodes.iter_mut() {
                if Some(&node.id) == active_id.as_ref() {
                    node.status = NodeStatus::Active;
                } else if settings.favorite_node_ids.contains(&node.id) {
                    node.status = NodeStatus::Available;
                }
                if let Some(old) = prior.get(&node.id) {
                    node.latency_ms = old.latency_ms;
                    node.blacklisted_until = old.blacklisted_until;
                    node.owner = old.owner.clone();
                    node.asn = old.asn.clone();
                    node.as_name = old.as_name.clone();
                    node.location = old.location.clone();
                    node.ip_type = old.ip_type.clone();
                    node.quality = old.quality.clone();
                }
            }
            *guard = fresh_nodes;
            guard.clone()
        };
        save_nodes(&state.cfg, &snapshot).await?;
    }
    {
        let mut runtime = state.runtime.write().await;
        runtime.node_count = count;
        runtime.last_refresh_at = Some(unix_now());
        runtime.last_message = format!("refreshed {count} routes");
        save_runtime(&state.cfg, &runtime).await.ok();
    }
    state
        .log("INFO", "catalog", format!("refreshed {count} routes"))
        .await;
    // P2-1: asynchronously enrich geo/ASN info without blocking the refresh.
    if state.cfg.enrich_enabled {
        let enrich_state = state.clone();
        tokio::spawn(async move {
            crate::enrich::enrich_nodes(&enrich_state).await;
        });
    }
    Ok(count)
}

fn authorize(state: &AppState, headers: &HeaderMap) -> Result<(), StatusCode> {
    let Some(expected) = state.cfg.api_token.as_ref() else {
        return Ok(());
    };
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .or_else(|| headers.get("x-vespero-token").and_then(|v| v.to_str().ok()))
        .or_else(|| headers.get("x-vgl-token").and_then(|v| v.to_str().ok()));

    if token == Some(expected.as_str()) {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn unauthorized_response() -> axum::response::Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "ok": false, "error": "unauthorized" })),
    )
        .into_response()
}
