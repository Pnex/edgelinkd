//! The settings routes (upstream `admin/settings.js`, `editor/settings.js`, `admin/plugins.js`,
//! `admin/diagnostics.js` and `runtime/lib/api/settings.js`).

use std::sync::Arc;

use axum::{
    Extension,
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Json, Response},
};
use serde_json::{Value, json};

use crate::auth::AuthUser;
use crate::handlers::{ApiError, WebState};
use crate::red_settings::extend;

/// The file of the user settings in the user directory (upstream `.config.users.json`).
const USERS_FILE: &str = ".config.users.json";

/// Upstream `i18n.availableLanguages("editor")`: the languages with an editor catalog.
async fn editor_languages(state: &WebState) -> Vec<String> {
    let mut languages = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(state.static_dir.join("locales")).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            if entry.path().join("editor.json").is_file() {
                languages.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    languages.sort();
    languages
}

/// The libraries of the editor (upstream `library.getLibraries()`).
pub fn libraries() -> Value {
    json!([
        {"id": "local", "label": "editor:library.types.local", "user": false, "icon": "font-awesome/fa-hdd-o"},
        {"id": "examples", "label": "editor:library.types.examples", "user": false,
         "icon": "font-awesome/fa-life-ring", "types": ["flows"], "readOnly": true}
    ])
}

/// `GET /settings` (upstream `getRuntimeSettings` and `admin/settings.js`).
pub async fn get_settings(
    Extension(state): Extension<Arc<WebState>>,
    user: Option<Extension<AuthUser>>,
) -> Json<Value> {
    let settings = &state.settings;
    let mut result = json!({
        "httpNodeRoot": settings.node_root(),
        "version": env!("NODE_RED_VERSION"),
    });
    // The user of the request, with `adminAuth`.
    if let Some(Extension(AuthUser(user))) = user {
        let mut safe = serde_json::Map::new();
        for prop in ["anonymous", "username", "image", "permissions"] {
            if let Some(value) = user.get(prop) {
                safe.insert(prop.to_owned(), value.clone());
            }
        }
        result["user"] = Value::Object(safe);
    }
    if settings.disable_editor() {
        return Json(result);
    }
    let (default_store, stores) = match state.engine.read().await.as_ref() {
        Some(engine) => engine.get_context_manager().list_stores(),
        None => ("memory".to_owned(), vec!["memory".to_owned()]),
    };
    result["context"] = json!({"default": default_store, "stores": stores});
    let theme = settings.editor_theme();
    let mut code_editor = theme.get("codeEditor").filter(|c| c.is_object()).cloned().unwrap_or_else(|| json!({}));
    code_editor["lib"] = settings.code_editor_lib().into();
    if code_editor.get("options").is_none() {
        code_editor["options"] = json!({});
    }
    result["codeEditor"] = code_editor;
    if let Some(markdown) = theme.get("markdownEditor").filter(|m| m.is_object()) {
        let mut markdown = markdown.clone();
        if markdown.get("mermaid").is_none() {
            markdown["mermaid"] = json!({"enabled": true});
        }
        result["markdownEditor"] = markdown;
    }
    if let Some(mermaid) = theme.get("mermaid") {
        result["mermaid"] = mermaid.clone();
    }
    result["libraries"] = libraries();
    if let Some(categories) = settings.get("paletteCategories").filter(|c| c.is_array()) {
        result["paletteCategories"] = categories.clone();
    }
    if settings.get("flowFilePretty") == Some(&Value::Bool(true)) {
        result["flowFilePretty"] = true.into();
    }
    // No module installer: npm is not part of PNeX Flow.
    let mut external = settings.get("externalModules").filter(|e| e.is_object()).cloned().unwrap_or_else(|| json!({}));
    if external.get("palette").is_none_or(|p| !p.is_object()) {
        external["palette"] = json!({});
    }
    external["palette"]["allowInstall"] = false.into();
    external["palette"]["allowUpload"] = false.into();
    result["externalModules"] = external;
    result["flowEncryptionType"] = "system".into();
    let diagnostics = settings.diagnostics_enabled();
    let diagnostics_ui =
        diagnostics && settings.get("diagnostics").and_then(|d| d.get("ui")) != Some(&Value::Bool(false));
    result["diagnostics"] = json!({"enabled": diagnostics, "ui": diagnostics_ui});
    let runtime_state = settings.runtime_state_enabled();
    let runtime_state_ui =
        runtime_state && settings.get("runtimeState").and_then(|d| d.get("ui")) == Some(&Value::Bool(true));
    result["runtimeState"] = json!({"enabled": runtime_state, "ui": runtime_state_ui});
    if let Some(defaults) = settings.get("nodeDefaults") {
        result["nodeDefaults"] = defaults.clone();
    }
    let mut editor_theme = state.theme.settings.clone();
    editor_theme["languages"] = json!(editor_languages(&state).await);
    result["editorTheme"] = editor_theme;
    Json(result)
}

async fn read_users(state: &WebState) -> Result<Value, ApiError> {
    let Some(dir) = &state.user_dir else {
        return Ok(json!({}));
    };
    match tokio::fs::read_to_string(dir.join(USERS_FILE)).await {
        Ok(text) => serde_json::from_str(&text).map_err(|e| ApiError::bad_request("unexpected_error", e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(ApiError::bad_request("unexpected_error", e.to_string())),
    }
}

/// `GET /settings/user` (upstream `getUserSettings`): the settings the editor saved for the user
/// (`_` for the anonymous user).
pub async fn get_user_settings(
    Extension(state): Extension<Arc<WebState>>,
    user: Option<Extension<AuthUser>>,
) -> Result<Json<Value>, ApiError> {
    let users = read_users(&state).await?;
    let key = AuthUser::settings_key(user.as_ref().map(|u| &u.0));
    Ok(Json(users.get(&key).cloned().unwrap_or_else(|| json!({}))))
}

/// `POST /settings/user` (upstream `updateUserSettings`): merge and save the user settings.
pub async fn update_user_settings(
    Extension(state): Extension<Arc<WebState>>,
    user: Option<Extension<AuthUser>>,
    Json(payload): Json<Value>,
) -> Result<StatusCode, ApiError> {
    let key = AuthUser::settings_key(user.as_ref().map(|u| &u.0));
    let Some(dir) = state.user_dir.clone() else {
        return Err(ApiError::bad_request("settings_unavailable", "Settings unavailable"));
    };
    let mut users = read_users(&state).await?;
    let mut current = users.get(&key).cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
    extend(&mut current, &payload);
    users[&key] = current;
    let text =
        serde_json::to_string_pretty(&users).map_err(|e| ApiError::bad_request("unexpected_error", e.to_string()))?;
    tokio::task::spawn_blocking(move || {
        pnex_flow_core::utils::write_file_atomic(&dir.join(USERS_FILE), text.as_bytes())
    })
    .await
    .map_err(|e| ApiError::bad_request("unexpected_error", e.to_string()))?
    .map_err(|e| ApiError::bad_request("unexpected_error", e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /plugins`: the plugin list (`Accept: application/json`), else the plugin editor HTML.
/// Node-RED plugins are Node.js modules: PNeX Flow has none.
pub async fn get_plugins(headers: HeaderMap) -> Response {
    if headers.get(axum::http::header::ACCEPT).and_then(|v| v.to_str().ok()) == Some("application/json") {
        Json(json!([])).into_response()
    } else {
        Html(String::new()).into_response()
    }
}

/// `GET /plugins/messages`: the message catalogs of the plugins (none).
pub async fn get_plugin_messages() -> Json<Value> {
    Json(json!({}))
}

/// `GET /diagnostics` (upstream `admin/diagnostics.js` and `runtime/lib/api/diagnostics.js`).
pub async fn get_diagnostics(Extension(state): Extension<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let settings = &state.settings;
    if !settings.diagnostics_enabled() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "diagnostics.disabled", "diagnostics are disabled"));
    }
    let mut modules = serde_json::Map::new();
    let engine = state.engine.read().await.clone();
    if let Some(registry) = state.registry.read().await.as_ref() {
        for meta in registry.all().values() {
            modules.entry(meta.module.to_owned()).or_insert_with(|| json!(meta.version));
        }
    }
    let set = |key: &str| if settings.get(key).is_some() { "SET" } else { "UNSET" };
    let or_unset = |key: &str| settings.get(key).cloned().unwrap_or_else(|| json!("UNSET"));
    let now = chrono::Utc::now();
    let running = engine.as_ref().is_some_and(|e| e.is_running());
    Ok(Json(json!({
        "report": "diagnostics",
        "scope": "basic",
        "time": {"utc": now.to_rfc2822(), "local": chrono::Local::now().to_rfc2822()},
        "os": {
            "containerised": std::path::Path::new("/.dockerenv").exists(),
            "arch": std::env::consts::ARCH,
            "platform": std::env::consts::OS,
        },
        "runtime": {
            "version": env!("NODE_RED_VERSION"),
            "isStarted": engine.is_some(),
            "flows": {"state": if running { "start" } else { "stop" }, "started": running},
            "modules": modules,
            "settings": {
                "available": state.user_dir.is_some(),
                "apiMaxLength": or_unset("apiMaxLength"),
                "disableEditor": settings.disable_editor(),
                "debugMaxLength": or_unset("debugMaxLength"),
                "editorTheme": or_unset("editorTheme"),
                "runtimeState": or_unset("runtimeState"),
                "adminAuth": set("adminAuth"),
                "httpAdminRoot": or_unset("httpAdminRoot"),
                "httpAdminCors": set("httpAdminCors"),
                "httpNodeAuth": set("httpNodeAuth"),
                "httpNodeRoot": or_unset("httpNodeRoot"),
                "httpNodeCors": set("httpNodeCors"),
                "httpStatic": set("httpStatic"),
                "uiHost": set("uiHost"),
                "uiPort": set("uiPort"),
                "userDir": if state.user_dir.is_some() { "SET" } else { "UNSET" },
            }
        }
    })))
}
