use crate::handlers::WebState;
use crate::models::*;
use axum::{Extension, extract::Path, http::StatusCode, response::Json};
use pnex_flow_core::runtime::engine::DeploymentType;
use serde_json::Value;
use std::path::Path as StdPath;
use std::sync::Arc;

/// Load flows from a JSON file
async fn load_flows_from_file(
    file_path: &StdPath,
) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error + Send + Sync>> {
    if !file_path.exists() {
        // Return empty flows if file doesn't exist
        return Ok(vec![]);
    }

    let content = tokio::fs::read_to_string(file_path).await?;
    if content.trim().is_empty() {
        return Ok(vec![]);
    }

    let flows: Vec<serde_json::Value> = serde_json::from_str(&content)?;
    Ok(flows)
}

/// Save flows to a JSON file
async fn save_flows_to_file(
    flows: &[serde_json::Value],
    file_path: &StdPath,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let flows_json = serde_json::to_string_pretty(flows)?;

    // Create parent directory if it doesn't exist
    if let Some(parent) = file_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let path = file_path.to_owned();
    tokio::task::spawn_blocking(move || pnex_flow_core::utils::write_file_atomic(&path, flows_json.as_bytes()))
        .await??;
    Ok(())
}

/// Write `flows_cred.json` beside the flows file when the deploy changed the credentials.
async fn save_credentials(
    state: &WebState,
    flows_path: &StdPath,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let exported = {
        let engine_guard = state.engine.read().await;
        match engine_guard.as_ref() {
            Some(engine) => engine.export_credentials_if_dirty()?,
            None => None,
        }
    };
    if let Some(credentials) = exported {
        let path = pnex_flow_core::runtime::credentials::credentials_file_path(flows_path);
        let text = serde_json::to_string_pretty(&credentials)?;
        tokio::task::spawn_blocking(move || pnex_flow_core::utils::write_file_atomic(&path, text.as_bytes())).await??;
    }
    Ok(())
}

/// `GET /credentials/:type/:id` (upstream `runtime.flows.getNodeCredentials`).
pub async fn get_node_credentials(
    Extension(state): Extension<Arc<WebState>>,
    Path((node_type, id)): Path<(String, String)>,
) -> Json<Value> {
    let engine_guard = state.engine.read().await;
    Json(match engine_guard.as_ref() {
        Some(engine) => engine.node_credentials_for_editor(&node_type, &id),
        None => serde_json::json!({}),
    })
}

/// Trigger engine restart after flows change
async fn restart_engine_if_available(state: &WebState) {
    let restart_callback_guard = state.restart_callback.read().await;
    let flows_path_guard = state.flows_file_path.read().await;
    if let (Some(restart_callback), Some(flows_path)) = (restart_callback_guard.as_ref(), flows_path_guard.as_ref()) {
        log::info!("Triggering flow engine restart...");
        restart_callback(flows_path.clone());
        state.comms.send_notification("info", "Flow engine restart initiated").await;
    } else {
        log::warn!("No restart callback or flows path available");
    }
}

/// Get all flows (Node-RED compatible)
pub async fn get_flows(Extension(state): Extension<Arc<WebState>>) -> Result<Json<Value>, StatusCode> {
    let flows_path_guard = state.flows_file_path.read().await;
    let flows = if let Some(flows_path) = flows_path_guard.as_ref() {
        match load_flows_from_file(flows_path).await {
            Ok(flows) => flows,
            Err(e) => {
                log::error!("Failed to load flows from file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
    } else {
        log::warn!("No flows file path configured");
        vec![]
    };

    let revision = {
        let engine_guard = state.engine.read().await;
        if let Some(engine) = engine_guard.as_ref() { engine.flows_rev().await } else { "1".to_string() }
    };

    // Node-RED never sends credentials in `GET /flows`; the editor reads `GET /credentials/:type/:id`.
    let mut flows = serde_json::Value::Array(flows);
    pnex_flow_core::runtime::credentials::strip_credentials(&mut flows);
    let response = serde_json::json!({
        "flows": flows,
        "rev": revision
    });

    Ok(Json(response))
}

/// `POST /flows` (upstream editor-api `admin/flows.js` `post`): deploy the flows with the
/// `Node-RED-Deployment-Type` (`full`, `flows`, `nodes`), or restart them from the flows file (`reload`).
pub async fn post_flows(
    Extension(state): Extension<Arc<WebState>>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, StatusCode> {
    let header = headers.get("Node-RED-Deployment-Type").and_then(|v| v.to_str().ok()).unwrap_or("full");
    // Only `application/json` (415), as Node-RED's bodyParser.json: a cross-site page then cannot
    // deploy without a CORS preflight. A `reload` has no body, and its header needs a preflight.
    let is_json = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(';').next().is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json")));
    if header != "reload" && !is_json {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let flows_path = state.flows_file_path.read().await.clone().ok_or_else(|| {
        log::error!("No flows file path configured, cannot save flows");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let (flows, deployment_type) = if header == "reload" {
        let flows = load_flows_from_file(&flows_path).await.map_err(|e| {
            log::error!("Failed to load flows from file: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        (flows, DeploymentType::Full)
    } else {
        let deployment_type: DeploymentType = header.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
        let payload: FlowsPayload = serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
        log::debug!("Received deployment request with rev: {:?}", payload.rev);

        // The flows file never holds credentials: they go to `flows_cred.json` after the deploy.
        let mut stored_flows = Value::Array(payload.flows.clone());
        pnex_flow_core::runtime::credentials::strip_credentials(&mut stored_flows);
        let stored_flows = stored_flows.as_array().cloned().unwrap_or_default();
        if let Err(e) = save_flows_to_file(&stored_flows, &flows_path).await {
            log::error!("Failed to save flows to file: {e}");
            state.comms.send_deploy_notification(false, Some("0")).await;
            state.comms.send_notification("error", &format!("Failed to save flows: {e}")).await;
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        log::info!("Flows saved to file: {}", flows_path.display());
        (payload.flows, deployment_type)
    };

    if state.engine.read().await.is_none() {
        // Fall back to traditional restart method
        log::warn!("Engine not available in AppState, falling back to traditional restart");
        state.comms.send_deploy_notification(true, Some("1")).await;
        state.comms.send_notification("success", &format!("Successfully deployed {} flows", flows.len())).await;
        restart_engine_if_available(&state).await;
        return Ok(Json(serde_json::json!({ "rev": "1" })));
    }

    if let Err(e) = state.deploy_flows(Value::Array(flows), deployment_type).await {
        log::error!("Failed to redeploy flows: {e}");
        state.comms.send_deploy_notification(false, Some("0")).await;
        state.comms.send_notification("error", &format!("Failed to redeploy flows: {e}")).await;
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    log::info!("Flows redeployed successfully!");
    if let Err(e) = save_credentials(&state, &flows_path).await {
        log::error!("Failed to save credentials: {e}");
        state.comms.send_notification("error", &format!("Failed to save credentials: {e}")).await;
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let revision = match state.engine.read().await.as_ref() {
        Some(engine) => engine.flows_rev().await,
        None => "1".to_string(),
    };
    state.comms.send_deploy_notification(true, Some(&revision)).await;
    Ok(Json(serde_json::json!({ "rev": revision })))
}

/// Get flows state
pub async fn get_flows_state(Extension(state): Extension<Arc<WebState>>) -> Result<Json<Value>, StatusCode> {
    // Check if engine is available and its running state
    let engine_guard = state.engine.read().await;
    let (started, state_str) = if let Some(engine) = engine_guard.as_ref() {
        let is_running = engine.is_running();
        if is_running { (true, "started") } else { (false, "stopped") }
    } else {
        // If no engine instance, return stopped state
        (false, "stopped")
    };

    let response = serde_json::json!({
        "started": started,
        "state": state_str
    });

    Ok(Json(response))
}

/// Set flows state
pub async fn post_flows_state(
    Extension(state): Extension<Arc<WebState>>,
    Json(payload): Json<FlowState>,
) -> Result<Json<Value>, StatusCode> {
    log::info!("Setting flows state to: {}", payload.state);

    // Check if state value is valid
    let engine_guard = state.engine.read().await;
    let (started, state_str) = match payload.state.as_str() {
        "start" => {
            // Start flows
            if let Some(engine) = engine_guard.as_ref() {
                match engine.start().await {
                    Ok(_) => {
                        log::info!("Engine started successfully");
                        state.comms.send_notification("success", "Flow engine started").await;
                        (true, "started")
                    }
                    Err(e) => {
                        log::error!("Failed to start engine: {e}");
                        state.comms.send_notification("error", &format!("Failed to start engine: {e}")).await;
                        return Err(StatusCode::INTERNAL_SERVER_ERROR);
                    }
                }
            } else {
                log::warn!("No engine available to start");
                state.comms.send_notification("warning", "No engine available to start").await;
                (false, "stopped")
            }
        }
        "stop" => {
            // Stop flows
            if let Some(engine) = engine_guard.as_ref() {
                match engine.stop().await {
                    Ok(_) => {
                        log::info!("Engine stopped successfully");
                        state.comms.send_notification("success", "Flow engine stopped").await;
                        (false, "stopped")
                    }
                    Err(e) => {
                        log::error!("Failed to stop engine: {e}");
                        state.comms.send_notification("error", &format!("Failed to stop engine: {e}")).await;
                        return Err(StatusCode::INTERNAL_SERVER_ERROR);
                    }
                }
            } else {
                log::warn!("No engine available to stop");
                (false, "stopped")
            }
        }
        _ => {
            log::error!("Invalid state value: {}", payload.state);
            return Err(StatusCode::BAD_REQUEST);
        }
    };

    let response = serde_json::json!({
        "started": started,
        "state": state_str
    });

    Ok(Json(response))
}

/// Get single flow
pub async fn get_flow(
    Extension(state): Extension<Arc<WebState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let flows_path_guard = state.flows_file_path.read().await;
    let flows = if let Some(flows_path) = flows_path_guard.as_ref() {
        match load_flows_from_file(flows_path).await {
            Ok(flows) => flows,
            Err(e) => {
                log::error!("Failed to load flows from file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
    } else {
        log::warn!("No flows file path configured");
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };

    // Find the specified flow
    for flow in &flows {
        if let Some(flow_id) = flow.get("id").and_then(|v| v.as_str())
            && let Some(flow_type) = flow.get("type").and_then(|v| v.as_str())
            && flow_id == id
            && flow_type == "tab"
        {
            return Ok(Json(flow.clone()));
        }
    }

    Err(StatusCode::NOT_FOUND)
}

/// Create new flow
pub async fn post_flow(
    Extension(state): Extension<Arc<WebState>>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<Value>, StatusCode> {
    let flows_path_guard = state.flows_file_path.read().await;
    let mut flows = if let Some(flows_path) = flows_path_guard.as_ref() {
        match load_flows_from_file(flows_path).await {
            Ok(flows) => flows,
            Err(e) => {
                log::error!("Failed to load flows from file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
    } else {
        log::warn!("No flows file path configured");
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };

    flows.push(payload.clone());

    // Save back to file
    if let Some(flows_path) = flows_path_guard.as_ref() {
        if let Err(e) = save_flows_to_file(&flows, flows_path).await {
            log::error!("Failed to save flows to file: {e}");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }

        // Restart engine after modification
        restart_engine_if_available(&state).await;
    }

    Ok(Json(payload))
}

/// Update flow
pub async fn put_flow(
    Extension(state): Extension<Arc<WebState>>,
    Path(id): Path<String>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<Value>, StatusCode> {
    let flows_path_guard = state.flows_file_path.read().await;
    let mut flows = if let Some(flows_path) = flows_path_guard.as_ref() {
        match load_flows_from_file(flows_path).await {
            Ok(flows) => flows,
            Err(e) => {
                log::error!("Failed to load flows from file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
    } else {
        log::warn!("No flows file path configured");
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };

    // Find and update the specified flow
    let mut found = false;
    for flow in &mut flows {
        if let Some(flow_id) = flow.get("id").and_then(|v| v.as_str())
            && flow_id == id
        {
            *flow = payload.clone();
            found = true;
            break;
        }
    }

    if !found {
        return Err(StatusCode::NOT_FOUND);
    }

    // Save back to file
    if let Some(flows_path) = flows_path_guard.as_ref() {
        if let Err(e) = save_flows_to_file(&flows, flows_path).await {
            log::error!("Failed to save flows to file: {e}");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }

        // Restart engine after modification
        restart_engine_if_available(&state).await;
    }

    Ok(Json(payload))
}

/// Delete flow
pub async fn delete_flow(
    Extension(state): Extension<Arc<WebState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let flows_path_guard = state.flows_file_path.read().await;
    let mut flows = if let Some(flows_path) = flows_path_guard.as_ref() {
        match load_flows_from_file(flows_path).await {
            Ok(flows) => flows,
            Err(e) => {
                log::error!("Failed to load flows from file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
    } else {
        log::warn!("No flows file path configured");
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };

    // Find and delete the specified flow
    let initial_len = flows.len();
    flows.retain(|flow| flow.get("id").and_then(|v| v.as_str()).is_none_or(|flow_id| flow_id != id));

    if flows.len() < initial_len {
        // Save back to file
        if let Some(flows_path) = flows_path_guard.as_ref() {
            if let Err(e) = save_flows_to_file(&flows, flows_path).await {
                log::error!("Failed to save flows to file: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }

            // Restart engine after modification
            restart_engine_if_available(&state).await;
        }

        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}
