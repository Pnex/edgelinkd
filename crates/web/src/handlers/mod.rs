pub mod about;
pub mod comms;
pub mod context;
pub mod flows;
pub mod library;
pub mod locales;
pub mod nodes;
pub mod projects;
pub mod settings;
pub mod static_resources;
pub mod theme;
pub mod web_state;

pub use about::*;
pub use comms::*;
pub use context::*;
pub use flows::*;
pub use locales::*;
pub use nodes::*;
pub use settings::*;
pub use static_resources::*;
pub use web_state::*;

use std::path::{Component, Path, PathBuf};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// An error of the admin API (upstream `apiUtil.rejectHandler`): its status (400 by default) and
/// `{code, message}`.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
    /// The remote of a failed git operation (upstream `err.remote`).
    pub remote: Option<String>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self { status, code: code.to_owned(), message: message.into(), remote: None }
    }

    pub fn bad_request(code: &str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.code == "unexpected_error" {
            log::error!("{}", self.message);
        }
        log::info!("[audit] api.error error={} message={}", self.code, self.message);
        let mut body = serde_json::json!({"code": self.code, "message": self.message});
        if let Some(remote) = self.remote {
            body["remote"] = remote.into();
        }
        (self.status, axum::Json(body)).into_response()
    }
}

/// A runtime error: a 400 with the code of a `FlowsError`, else `unexpected_error`.
impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        let code = err
            .downcast_ref::<pnex_flow_core::runtime::flows_module::FlowsError>()
            .map(|e| e.code)
            .unwrap_or("unexpected_error");
        Self::bad_request(code, err.to_string())
    }
}

/// Upstream `determineLangFromHeaders`: the first language of `Accept-Language`, else `en-US`. A
/// value that is not a language tag is `en-US`.
pub fn lang_from_headers(headers: &axum::http::HeaderMap) -> String {
    headers
        .get(axum::http::header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|l| l.split(';').next().unwrap_or_default().trim().to_owned())
        .filter(|l| is_lang(l))
        .unwrap_or_else(|| "en-US".to_owned())
}

/// A language tag as upstream accepts it (`/[^0-9a-z=\-\*]/i` does not match).
pub fn is_lang(lang: &str) -> bool {
    !lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '=' | '-' | '*'))
}

/// Joins a path taken from a request under `base`.
/// Returns `None` if `rel` holds `..`, `.`, a root or a drive prefix, so a request cannot leave `base`.
pub fn safe_join(base: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    rel.components().all(|c| matches!(c, Component::Normal(_))).then(|| base.join(rel))
}

/// The `lng` query value when it is one path segment (a language tag), else `en-US`.
pub fn lng(params: &std::collections::HashMap<String, String>) -> String {
    params
        .get("lng")
        .filter(|l| !l.contains('/') && safe_join(Path::new(""), l).is_some())
        .cloned()
        .unwrap_or_else(|| "en-US".to_string())
}

#[cfg(test)]
mod tests {
    use super::safe_join;
    use std::path::Path;

    #[test]
    fn safe_join_refuses_escapes() {
        let base = Path::new("/srv/static");
        assert_eq!(safe_join(base, "a/b.js"), Some(base.join("a/b.js")));
        for bad in ["../etc/passwd", "a/../../x", "/etc/passwd", "./a"] {
            assert_eq!(safe_join(base, bad), None, "{bad}");
        }
        let q = |v: &str| std::collections::HashMap::from([("lng".to_string(), v.to_string())]);
        assert_eq!(super::lng(&q("fr")), "fr");
        assert_eq!(super::lng(&q("..")), "en-US");
        assert_eq!(super::lng(&q("../../etc")), "en-US");
    }
}
