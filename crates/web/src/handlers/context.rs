//! The context routes of the admin API (upstream `editor-api/lib/admin/context.js` and
//! `runtime/lib/api/context.js`): read and delete the values of the global, flow and node contexts.

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, Query},
    http::StatusCode,
};
use serde_json::{Map, Value, json};

use pnex_flow_core::runtime::context::Context;
use pnex_flow_core::runtime::debug_channel::encode_debug_value;
use pnex_flow_core::runtime::engine::Engine;
use pnex_flow_core::runtime::model::{ElementId, Variant, json::deser::parse_red_id_str};

use crate::handlers::{ApiError, WebState};

type Params = Query<HashMap<String, String>>;

/// Upstream `util.encodeObject({msg: value})`: the text of the value and its format.
fn encode(value: Option<&Variant>) -> Value {
    let (msg, format) = encode_debug_value(value);
    json!({"msg": msg, "format": format})
}

/// The error upstream gives for an unknown store (`new Error()`, so the message is `Error`).
fn store_not_found() -> ApiError {
    ApiError::not_found("Error")
}

/// The context of `scope` and `id` (upstream `runtime.nodes.getContext` and `node.context()`).
fn find_context(engine: &Engine, scope: &str, id: Option<&str>) -> Option<Context> {
    let manager = engine.get_context_manager();
    match scope {
        "global" => Some(engine.context().clone()),
        "flow" => manager.get_context(&parse_red_id_str(id?)?.to_string()),
        "node" => {
            let id: ElementId = parse_red_id_str(id?)?;
            match engine.find_flow_node_by_id(&id) {
                // A subflow instance has the context of its subflow flow.
                Some(node) if node.red_type().starts_with("subflow:") => manager.get_context(&id.to_string()),
                Some(node) => Some(node.get_base().context.clone()),
                // A configuration node has a context of its own id.
                None => manager.get_context(&id.to_string()),
            }
        }
        _ => None,
    }
}

async fn engine_of(state: &WebState) -> Result<Arc<Engine>, ApiError> {
    state.engine.read().await.clone().ok_or_else(|| ApiError::bad_request("unexpected_error", "Runtime not started"))
}

/// Upstream `context.getValue`.
async fn get_value(
    state: &WebState,
    scope: &str,
    id: Option<&str>,
    key: Option<&str>,
    params: &HashMap<String, String>,
) -> Result<Json<Value>, ApiError> {
    let engine = engine_of(state).await?;
    let (default_store, stores) = engine.get_context_manager().list_stores();
    let store = params.get("store").filter(|s| !s.is_empty()).cloned();
    if let Some(store) = &store
        && !stores.contains(store)
    {
        return Err(store_not_found());
    }
    let keys_only = params.contains_key("keysOnly");
    let Some(ctx) = find_context(&engine, scope, id) else {
        return Ok(Json(json!({})));
    };
    let unexpected = |e: anyhow::Error| ApiError::bad_request("unexpected_error", e.to_string());

    if let Some(key) = key.filter(|k| !k.is_empty()) {
        let store = store.unwrap_or(default_store.clone());
        let value = ctx.get_value(key, Some(&store), &[]).await.map_err(unexpected)?;
        if keys_only {
            let result = match &value {
                Some(Variant::Array(items)) => json!({"format": format!("array[{}]", items.len())}),
                Some(Variant::Object(map)) => {
                    let keys: Vec<Value> = map
                        .iter()
                        .map(|(k, v)| match v {
                            Variant::Array(a) => {
                                json!({"key": k, "format": format!("array[{}]", a.len()), "length": a.len()})
                            }
                            Variant::Object(_) | Variant::Null => json!({"key": k, "format": "object"}),
                            _ => json!({"key": k}),
                        })
                        .collect();
                    json!({"keys": keys, "format": "object"})
                }
                // `typeof null` is `object` upstream.
                Some(Variant::Null) => json!({"keys": [], "format": "object"}),
                _ => json!({"keys": []}),
            };
            return Ok(Json(json!({ store: result })));
        }
        let mut encoded = encode(value.as_ref());
        if store != default_store {
            encoded["store"] = Value::String(store);
        }
        return Ok(Json(encoded));
    }

    let stores = match store {
        Some(store) => vec![store],
        None => stores,
    };
    let seed = ctx.seed();
    let mut result = Map::new();
    for store in stores {
        let keys = ctx.keys_of(Some(&store)).await.map_err(unexpected)?;
        if keys_only {
            result.insert(store, json!({"keys": keys.iter().map(|k| json!({"key": k})).collect::<Vec<_>>()}));
            continue;
        }
        let mut values = Map::new();
        for key in keys {
            let value = ctx.get_value(&key, Some(&store), &[]).await.map_err(unexpected)?;
            // A `functionGlobalContext` value shows in the default store only.
            let seeded = scope == "global"
                && store != default_store
                && seed
                    .as_ref()
                    .and_then(|s| s.as_object())
                    .and_then(|s| s.get(&key))
                    .is_some_and(|s| Some(s) == value.as_ref());
            if !seeded {
                values.insert(key, encode(value.as_ref()));
            }
        }
        result.insert(store, Value::Object(values));
    }
    Ok(Json(Value::Object(result)))
}

/// Upstream `context.delete`.
async fn delete_value(
    state: &WebState,
    scope: &str,
    id: Option<&str>,
    key: &str,
    params: &HashMap<String, String>,
) -> Result<StatusCode, ApiError> {
    let engine = engine_of(state).await?;
    let (default_store, stores) = engine.get_context_manager().list_stores();
    let store = params.get("store").filter(|s| !s.is_empty()).cloned();
    if let Some(store) = &store
        && !stores.contains(store)
    {
        return Err(store_not_found());
    }
    let Some(ctx) = find_context(&engine, scope, id) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if key.is_empty() {
        // Upstream does not delete a whole context.
        return Err(ApiError::not_found("Error"));
    }
    let store = store.unwrap_or(default_store);
    // Upstream ignores the error of `ctx.set(key, undefined)`.
    if let Err(e) = ctx.set_value(key, None, Some(&store), &[]).await {
        log::warn!("Cannot delete the context key `{key}`: {e}");
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /context/global`
pub async fn get_global_context(
    Extension(state): Extension<Arc<WebState>>,
    Query(params): Params,
) -> Result<Json<Value>, ApiError> {
    get_value(&state, "global", None, None, &params).await
}

/// `GET /context/global/*`
pub async fn get_global_context_key(
    Extension(state): Extension<Arc<WebState>>,
    Path(key): Path<String>,
    Query(params): Params,
) -> Result<Json<Value>, ApiError> {
    get_value(&state, "global", None, Some(&key), &params).await
}

/// `DELETE /context/global/*`
pub async fn delete_global_context_key(
    Extension(state): Extension<Arc<WebState>>,
    Path(key): Path<String>,
    Query(params): Params,
) -> Result<StatusCode, ApiError> {
    delete_value(&state, "global", None, &key, &params).await
}

fn check_scope(scope: &str) -> Result<(), ApiError> {
    if matches!(scope, "flow" | "node") { Ok(()) } else { Err(ApiError::not_found("Not Found")) }
}

/// `GET /context/(flow|node)/:id`
pub async fn get_scoped_context(
    Extension(state): Extension<Arc<WebState>>,
    Path((scope, id)): Path<(String, String)>,
    Query(params): Params,
) -> Result<Json<Value>, ApiError> {
    check_scope(&scope)?;
    get_value(&state, &scope, Some(&id), None, &params).await
}

/// `GET /context/(flow|node)/:id/*`
pub async fn get_scoped_context_key(
    Extension(state): Extension<Arc<WebState>>,
    Path((scope, id, key)): Path<(String, String, String)>,
    Query(params): Params,
) -> Result<Json<Value>, ApiError> {
    check_scope(&scope)?;
    get_value(&state, &scope, Some(&id), Some(&key), &params).await
}

/// `DELETE /context/(flow|node)/:id/*`
pub async fn delete_scoped_context_key(
    Extension(state): Extension<Arc<WebState>>,
    Path((scope, id, key)): Path<(String, String, String)>,
    Query(params): Params,
) -> Result<StatusCode, ApiError> {
    check_scope(&scope)?;
    delete_value(&state, &scope, Some(&id), &key, &params).await
}
