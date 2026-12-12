//! The library routes of the editor (upstream `editor-api/lib/editor/library.js`,
//! `runtime/lib/library/*` and the `localfilesystem` library storage).
//!
//! - `GET /library/:library/:type/*path`: an entry, or the listing of a directory
//! - `POST /library/:library/:type/*path`: save an entry
//!
//! The `local` library stores its entries under `<userDir>/lib/<type>/`; a path that leaves that
//! directory is refused. The `examples` library is read-only: the example flows of the modules.

use std::path::{Path as StdPath, PathBuf};
use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Map, Value, json};

use crate::handlers::{ApiError, WebState, safe_join};

/// The library types (upstream `knownTypes`: `flows`, and the types the function and template
/// nodes register).
const KNOWN_TYPES: [&str; 3] = ["flows", "functions", "templates"];

/// What a library gives for a path: the text of an entry or a directory listing.
enum Entry {
    Text(String),
    Listing(Vec<Value>),
}

fn check(library: &str, lib_type: &str) -> Result<(), ApiError> {
    if !KNOWN_TYPES.contains(&lib_type) {
        return Err(ApiError::bad_request("unexpected_error", format!("Unknown library type: {lib_type}")));
    }
    if library != "local" && library != "examples" {
        return Err(ApiError::bad_request("unexpected_error", format!("Unknown library: {library}")));
    }
    Ok(())
}

fn lib_dir(state: &WebState, lib_type: &str) -> Result<PathBuf, ApiError> {
    let user_dir =
        state.user_dir.as_ref().ok_or_else(|| ApiError::bad_request("unexpected_error", "No user directory"))?;
    Ok(user_dir.join("lib").join(lib_type))
}

/// The `// key: value` lines that start an entry (upstream `getFileMeta`).
fn file_meta(text: &str) -> Map<String, Value> {
    let mut meta = Map::new();
    for line in text.split('\n') {
        let Some((key, value)) = line.strip_prefix("// ").and_then(|l| l.split_once(": ")) else { break };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            break;
        }
        meta.insert(key.to_owned(), Value::String(from_single_line(value)));
    }
    meta
}

/// The entry without its meta lines (upstream `getFileBody`).
fn file_body(text: &str) -> String {
    let mut body = Vec::new();
    let mut scanning = true;
    for line in text.split('\n') {
        let is_meta = line
            .strip_prefix("// ")
            .and_then(|l| l.split_once(": "))
            .is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        if !is_meta || !scanning {
            body.push(line);
            scanning = false;
        }
    }
    body.join("\n")
}

fn to_single_line(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

fn from_single_line(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some('\\') => {
                    out.push('\\');
                    chars.next();
                }
                Some('n') => {
                    out.push('\n');
                    chars.next();
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The error of a missing entry: the `ENOENT` of upstream `fs.lstat`, with the path in the library.
fn not_found(lib_type: &str, path: &str) -> ApiError {
    ApiError::bad_request("ENOENT", format!("ENOENT: no such file or directory, lstat '{lib_type}/{path}'"))
}

/// Upstream `localfilesystem.getLibraryEntry`.
async fn local_entry(root: &StdPath, path: &str, lib_type: &str) -> Result<Entry, ApiError> {
    let full = safe_join(root, path.trim_end_matches('/')).filter(|_| !path.starts_with('/'));
    let full = match full {
        Some(full) => full,
        None if path.is_empty() || path == "/" => root.to_path_buf(),
        None => return Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", "Forbidden")),
    };
    match tokio::fs::metadata(&full).await {
        Ok(meta) if meta.is_file() => {
            let text = tokio::fs::read_to_string(&full)
                .await
                .map_err(|e| ApiError::bad_request("unexpected_error", e.to_string()))?;
            Ok(Entry::Text(file_body(&text)))
        }
        Ok(_) => {
            let mut names = Vec::new();
            let mut dir = tokio::fs::read_dir(&full)
                .await
                .map_err(|e| ApiError::bad_request("unexpected_error", e.to_string()))?;
            while let Ok(Some(entry)) = dir.next_entry().await {
                names.push((entry.file_name().to_string_lossy().into_owned(), entry.path()));
            }
            names.sort();
            let (mut dirs, mut files) = (Vec::new(), Vec::new());
            for (name, path) in names.into_iter().filter(|(n, _)| !n.starts_with('.')) {
                if path.is_dir() {
                    dirs.push(Value::String(name));
                } else {
                    let text = tokio::fs::read_to_string(&path).await.unwrap_or_default();
                    let mut meta = file_meta(&text);
                    meta.insert("fn".into(), Value::String(name));
                    files.push(Value::Object(meta));
                }
            }
            dirs.extend(files);
            Ok(Entry::Listing(dirs))
        }
        Err(_) if path.is_empty() || path.ends_with('/') => Ok(Entry::Listing(vec![])),
        // Upstream reports the `lstat` error of the file system.
        Err(_) if lib_type == "flows" && !path.ends_with(".json") => {
            Box::pin(local_entry(root, &format!("{path}.json"), lib_type)).await.map_err(|_| not_found(lib_type, path))
        }
        Err(_) => Err(not_found(lib_type, path)),
    }
}

/// The example flows of the modules (upstream `getNodeExampleFlows`): `examples` under each
/// module directory, the core examples for `node-red`.
fn example_dirs(state: &WebState) -> Vec<(String, PathBuf)> {
    let nodes = state.static_dir.join("nodes");
    let mut dirs = Vec::new();
    if nodes.join("examples").is_dir() {
        dirs.push(("node-red".to_owned(), nodes.join("examples")));
    }
    if let Ok(entries) = std::fs::read_dir(&nodes) {
        let mut modules: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        modules.sort();
        for module in modules {
            let name = module.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name.starts_with('@') {
                // A scoped module: `@scope/name`.
                let mut scoped: Vec<_> =
                    std::fs::read_dir(&module).into_iter().flatten().flatten().map(|e| e.path()).collect();
                scoped.sort();
                for sub in scoped.into_iter().filter(|s| s.join("examples").is_dir()) {
                    let sub_name = sub.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    dirs.push((format!("{name}/{sub_name}"), sub.join("examples")));
                }
            } else if name != "core" && name != "examples" && module.join("examples").is_dir() {
                dirs.push((name, module.join("examples")));
            }
        }
    }
    dirs
}

/// Upstream `library/examples.js` `getEntry`.
async fn examples_entry(state: &WebState, path: &str) -> Result<Entry, ApiError> {
    let examples = example_dirs(state);
    if path.is_empty() {
        return Ok(Entry::Listing(examples.into_iter().map(|(m, _)| Value::String(m)).collect()));
    }
    let not_found = || ApiError::not_found("not_found");
    let mut parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    let mut module = parts.remove(0).to_owned();
    if module.starts_with('@') && !parts.is_empty() {
        module = format!("{module}/{}", parts.remove(0));
    }
    let (_, dir) = examples.into_iter().find(|(m, _)| *m == module).ok_or_else(not_found)?;
    let rel = parts.join("/");
    let target = if rel.is_empty() { Some(dir.clone()) } else { safe_join(&dir, &rel) };
    let target = target.ok_or_else(not_found)?;
    if target.is_dir() {
        let mut names: Vec<_> =
            std::fs::read_dir(&target).map_err(|_| not_found())?.flatten().map(|e| e.path()).collect();
        names.sort();
        let mut result: Vec<Value> = names
            .iter()
            .filter(|p| p.is_dir())
            .map(|p| Value::String(p.file_name().unwrap_or_default().to_string_lossy().into_owned()))
            .collect();
        result.extend(
            names
                .iter()
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
                .map(|p| json!({"fn": p.file_stem().unwrap_or_default().to_string_lossy()})),
        );
        return Ok(Entry::Listing(result));
    }
    let file = target.with_file_name(format!("{}.json", target.file_name().unwrap_or_default().to_string_lossy()));
    // An example that the listing does not have is not found. One that it lists but that cannot
    // be read gives the error of `fs.readFile` (upstream status 400).
    if std::fs::symlink_metadata(&file).is_err() {
        return Err(not_found());
    }
    tokio::fs::read_to_string(&file).await.map(Entry::Text).map_err(|e| {
        let code = match e.kind() {
            std::io::ErrorKind::NotFound => "ENOENT",
            std::io::ErrorKind::PermissionDenied => "EACCES",
            _ => "unexpected_error",
        };
        ApiError::bad_request(code, e.to_string())
    })
}

async fn get_entry(state: &WebState, library: &str, lib_type: &str, path: &str) -> Result<Response, ApiError> {
    check(library, lib_type)?;
    let entry = if library == "local" {
        local_entry(&lib_dir(state, lib_type)?, path, lib_type).await?
    } else {
        examples_entry(state, path).await?
    };
    Ok(match entry {
        Entry::Text(text) => {
            let content_type = if lib_type == "flows" { "application/json" } else { "text/plain" };
            ([(header::CONTENT_TYPE, content_type)], text).into_response()
        }
        Entry::Listing(list) => Json(Value::Array(list)).into_response(),
    })
}

/// `GET /library/:library/:type`
pub async fn get_library_entry_root(
    Extension(state): Extension<Arc<WebState>>,
    Path((library, lib_type)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    get_entry(&state, &library, &lib_type, "").await
}

/// `GET /library/:library/:type/*path`
pub async fn get_library_entry(
    Extension(state): Extension<Arc<WebState>>,
    Path((library, lib_type, path)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    get_entry(&state, &library, &lib_type, &path).await
}

/// Upstream `saveEntry`: a flow is saved as its JSON text, any other type as its `text` with the
/// other properties as meta lines.
async fn save_entry(
    state: &WebState,
    library: &str,
    lib_type: &str,
    path: &str,
    body: Value,
) -> Result<StatusCode, ApiError> {
    // Upstream `library.saveEntry` reports each error but `forbidden` as `new Error()`.
    if let Err(e) = check(library, lib_type) {
        log::warn!("Error saving library entry '{path}': {}", e.message);
        return Err(ApiError::bad_request("unexpected_error", "Error"));
    }
    if library != "local" {
        // Upstream `library.readOnly`, reported as an error without a message.
        log::warn!("Library {library} is read-only");
        return Err(ApiError::bad_request("unexpected_error", "Error"));
    }
    let (meta, mut text) = if lib_type == "flows" {
        (Map::new(), body.to_string())
    } else {
        let mut meta = body.as_object().cloned().unwrap_or_default();
        let text = match meta.shift_remove("text") {
            Some(Value::String(text)) => text,
            Some(other) => other.to_string(),
            None => String::new(),
        };
        (meta, text)
    };
    let mut path = path.to_owned();
    if lib_type == "flows" && !path.ends_with(".json") {
        path.push_str(".json");
    }
    if safe_join(StdPath::new(""), &path).is_none() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", "Forbidden"));
    }
    let file = lib_dir(state, lib_type)?.join(&path);
    let mut headers = String::new();
    for (key, value) in &meta {
        let value = match value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        headers.push_str(&format!("// {key}: {}\n", to_single_line(&value)));
    }
    if lib_type == "flows" && state.settings.get("flowFilePretty") == Some(&Value::Bool(true)) {
        text = serde_json::to_string_pretty(&body).unwrap_or(text);
    }
    let content = headers + &text;
    tokio::task::spawn_blocking(move || pnex_flow_core::utils::write_file_atomic(&file, content.as_bytes()))
        .await
        .map_err(|e| ApiError::bad_request("unexpected_error", e.to_string()))?
        .map_err(|e| {
            log::warn!("Error saving library entry '{path}': {e}");
            ApiError::bad_request("unexpected_error", "Error")
        })?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /library/:library/:type/`
pub async fn post_library_entry_root(
    Extension(state): Extension<Arc<WebState>>,
    Path((library, lib_type)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    save_entry(&state, &library, &lib_type, "", body).await
}

/// `POST /library/:library/:type/*path`
pub async fn post_library_entry(
    Extension(state): Extension<Arc<WebState>>,
    Path((library, lib_type, path)): Path<(String, String, String)>,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    save_entry(&state, &library, &lib_type, &path, body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_lines_round_trip() {
        let text = format!("// name: {}\n// a: 1\nbody line\n// not: meta", to_single_line("x\\y\nz"));
        let meta = file_meta(&text);
        assert_eq!(meta["name"], "x\\y\nz");
        assert_eq!(meta["a"], "1");
        assert_eq!(file_body(&text), "body line\n// not: meta");
    }
}
