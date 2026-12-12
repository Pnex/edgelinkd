//! Python bindings for `pnex_flow_core::utils::exec` (upstream `exec_spec.js`) and for the editor
//! route of a web server whose runtime is not started (upstream `editor/index_spec.js`).

use std::sync::Mutex;

use pnex_flow_core::utils::exec::{self, ExecOptions};
use pyo3::prelude::*;
use serde_json::{Value, json};

use crate::json::json_value_to_py_object;

/// `exec.run(command, args, options, emit)`. Return `{resolved, code, stdout, stderr, events}`:
/// `resolved` is false when upstream rejects, `events` holds the `event-log` events.
#[pyfunction]
#[pyo3(signature = (command, args, cwd=None, shell=false, emit=false))]
pub fn util_exec_run(
    py: Python<'_>,
    command: String,
    args: Vec<String>,
    cwd: Option<String>,
    shell: bool,
    emit: bool,
) -> PyResult<Py<PyAny>> {
    let options = ExecOptions { cwd: cwd.map(Into::into), env: Vec::new(), shell };
    let events = Mutex::new(Vec::new());
    let record = |ev: Value| events.lock().expect("events").push(ev);
    let outcome = py.detach(|| {
        pyo3_async_runtimes::tokio::get_runtime().block_on(exec::run(
            &command,
            &args,
            &options,
            emit.then_some(&record as exec::EventLog),
        ))
    });
    let resolved = outcome.is_ok();
    let result = outcome.unwrap_or_else(|e| e);
    let events = events.into_inner().expect("events");
    json_value_to_py_object(
        py,
        &json!({"resolved": resolved, "code": result.code, "stdout": result.stdout, "stderr": result.stderr,
                "events": events}),
    )
}

/// `GET <path>` on the routes of a web server built without a runtime (no engine). Return
/// `(status, body)`.
#[pyfunction]
pub fn editor_get_without_runtime(py: Python<'_>, static_dir: String, path: String) -> PyResult<(u16, String)> {
    use tower::ServiceExt;
    let err = |e: String| pyo3::exceptions::PyRuntimeError::new_err(e);
    py.detach(|| {
        pyo3_async_runtimes::tokio::get_runtime().block_on(async {
            let cfg = config::Config::builder().build().map_err(|e| err(e.to_string()))?;
            let server =
                pnex_flow_web::server::WebServer::try_new(static_dir, tokio_util::sync::CancellationToken::new(), &cfg)
                    .map_err(|e| err(e.to_string()))?;
            let request =
                axum::http::Request::get(path).body(axum::body::Body::empty()).map_err(|e| err(e.to_string()))?;
            let response = server.router().oneshot(request).await.map_err(|e| err(e.to_string()))?;
            let status = response.status().as_u16();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.map_err(|e| err(e.to_string()))?;
            Ok((status, String::from_utf8_lossy(&body).into_owned()))
        })
    })
}
