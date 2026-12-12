use std::sync::Arc;

use axum::{
    Router,
    extract::Request,
    http::{HeaderValue, Method, StatusCode, Uri},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::Value;
use tower::ServiceExt;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::ServeDir;

use crate::handlers::library::*;
use crate::handlers::theme::{get_editor_index, get_theme, get_theme_file};
use crate::handlers::web_state::WebState;
use crate::handlers::*;
use crate::health::*;
use crate::red_settings::RedSettings;

/// The admin API (upstream `editor-api/lib/admin/index.js`).
fn create_admin_routes(settings: &RedSettings) -> Router {
    let mut flows_state = get(get_flows_state);
    if settings.runtime_state_enabled() {
        flows_state = flows_state.post(post_flows_state);
    }
    Router::new()
        .route("/auth/login", get(auth_login))
        .route("/auth/token", post(exchange_auth_code))
        .route("/flows", get(get_flows).post(post_flows))
        .route("/flows/state", flows_state)
        .route("/flow/{id}", get(get_flow).put(put_flow).delete(delete_flow))
        .route("/flow", post(post_flow))
        .route("/nodes", get(get_nodes).post(install_node_module))
        .route("/nodes/{*path}", get(get_nodes_path).put(put_nodes_path).delete(delete_nodes_path))
        .route("/context/global", get(get_global_context))
        .route("/context/global/", get(get_global_context))
        .route("/context/global/{*key}", get(get_global_context_key).delete(delete_global_context_key))
        .route("/context/{scope}/{id}", get(get_scoped_context))
        .route("/context/{scope}/{id}/", get(get_scoped_context))
        .route("/context/{scope}/{id}/{*key}", get(get_scoped_context_key).delete(delete_scoped_context_key))
        .route("/settings", get(get_settings))
        .route("/plugins", get(get_plugins))
        .route("/plugins/messages", get(get_plugin_messages))
        .route("/diagnostics", get(get_diagnostics))
        // `udp in` editor helper
        .route("/udp-ports/{id}", get(get_udp_ports))
        // Debug node resources (upstream `RED.httpAdmin` routes of the debug node)
        .route("/debug/view/view.html", get(serve_debug_view_html))
        .route("/debug/view/{resource}", get(serve_debug_view_resource))
        .route("/debug.js", get(serve_debug_js))
        .route("/debug-utils.js", get(serve_debug_utils_js))
        .route("/core/{resource_path}", get(serve_core_lib_resource))
        .nest("/api", Router::new().route("/health", get(health_check)).route("/info", get(api_info)))
}

/// The editor (upstream `editor-api/lib/editor/index.js`): absent when `disableEditor` is set.
fn create_editor_routes(state: &WebState) -> Router {
    Router::new()
        .route("/", get(get_editor_index))
        .route("/index.html", get(get_editor_index))
        .route("/icons", get(get_icons))
        .route("/icons/{module}/{icon}", get(get_icon_file))
        .route("/icons/{scope}/{module}/{icon}", get(get_scoped_icon_file))
        .route("/resources/{*path}", get(get_module_resource))
        .route("/theme", get(get_theme))
        .route("/theme/{*path}", get(get_theme_file))
        .route("/locales/{*namespace}", get(get_locale))
        .route("/library/{library}/{lib_type}", get(get_library_entry_root))
        .route("/library/{library}/{lib_type}/", get(get_library_entry_root).post(post_library_entry_root))
        .route("/library/{library}/{lib_type}/{*path}", get(get_library_entry).post(post_library_entry))
        .route("/credentials/{type}/{id}", get(get_node_credentials))
        .route("/settings/user", get(get_user_settings).post(update_user_settings))
        .route("/red/about", get(get_about))
        .route("/comms", get(websocket_handler))
        .fallback_service(ServeDir::new(&state.static_dir))
}

/// The CORS layer of `httpAdminCors` (upstream `cors(settings.httpAdminCors)`).
fn cors_layer(cors: &Value) -> CorsLayer {
    let mut layer = CorsLayer::new();
    layer = match cors.get("origin") {
        Some(Value::String(o)) if o == "*" => layer.allow_origin(tower_http::cors::Any),
        Some(Value::String(o)) => match HeaderValue::from_str(o) {
            Ok(o) => layer.allow_origin(o),
            Err(_) => layer,
        },
        Some(Value::Array(list)) => layer.allow_origin(AllowOrigin::list(
            list.iter().filter_map(Value::as_str).filter_map(|o| HeaderValue::from_str(o).ok()),
        )),
        // `true` reflects the request origin.
        Some(Value::Bool(true)) => layer.allow_origin(AllowOrigin::mirror_request()),
        _ => layer.allow_origin(tower_http::cors::Any),
    };
    let methods = match cors.get("methods") {
        Some(Value::String(m)) => m.split(',').filter_map(|m| m.trim().parse::<Method>().ok()).collect(),
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).filter_map(|m| m.parse().ok()).collect(),
        _ => vec![Method::GET, Method::HEAD, Method::PUT, Method::PATCH, Method::POST, Method::DELETE],
    };
    layer.allow_methods(methods).allow_headers(tower_http::cors::AllowHeaders::mirror_request())
}

/// Upstream `bodyParser.json({limit: apiMaxLength})`: a larger body fails with `request entity
/// too large`, through `apiUtil.errorHandler`.
async fn body_limit(limit: usize, request: Request, next: Next) -> Response {
    let length = request
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if length.is_some_and(|l| l > limit) {
        log::error!("request entity too large");
        log::info!("[audit] api.error error=unexpected_error message=Error: request entity too large");
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(serde_json::json!({"error": "unexpected_error", "message": "Error: request entity too large"})),
        )
            .into_response();
    }
    next.run(request).await
}

/// Create the complete router: the admin API, the editor and the dynamic routes of the nodes,
/// under `httpAdminRoot`.
pub fn create_all_routes(web_state: &WebState) -> Router {
    let settings = &web_state.settings;
    let Some(root) = settings.admin_root() else {
        return Router::new();
    };
    let mut admin = Router::new().merge(create_admin_routes(settings));
    if !settings.disable_editor() {
        admin = admin.merge(create_editor_routes(web_state));
    }
    admin = web_state.register_web_routes(admin);
    let limit = settings.api_max_length();
    admin = admin
        .layer(axum::extract::DefaultBodyLimit::max(limit))
        .layer(axum::middleware::from_fn(move |request: Request, next: Next| body_limit(limit, request, next)));
    if let Some(cors) = settings.get("httpAdminCors").filter(|c| c.is_object()) {
        admin = admin.layer(cors_layer(cors));
    }
    if root == "/" {
        return admin;
    }
    // A root such as `/red/`: strip it, so the admin routes stay the same.
    let prefix = Arc::<str>::from(root.trim_end_matches('/'));
    Router::new().fallback(move |mut request: Request| {
        let admin = admin.clone();
        let prefix = prefix.clone();
        async move {
            let path = request.uri().path();
            let Some(rest) = path.strip_prefix(&*prefix).filter(|r| r.is_empty() || r.starts_with('/')) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let rest = if rest.is_empty() { "/" } else { rest };
            let path_and_query = match request.uri().query() {
                Some(query) => format!("{rest}?{query}"),
                None => rest.to_owned(),
            };
            let original = request.uri().clone();
            request.extensions_mut().insert(axum::extract::OriginalUri(original));
            *request.uri_mut() = path_and_query.parse::<Uri>().unwrap_or_default();
            match admin.oneshot(request).await {
                Ok(response) => response,
                Err(never) => match never {},
            }
        }
    })
}
