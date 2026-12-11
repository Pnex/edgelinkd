//! The Node-RED log module (`pnex_flow_core::runtime::red_log`) for the ported `log_spec.js`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pnex_flow_core::runtime::red_log::{self, LogHandler, LogMsg};
use pyo3::prelude::*;
use serde_json::Value;

use crate::json::{json_value_to_py_object, py_object_to_json_value};

/// A handler that records each message: the Rust form of the upstream spec's `{emit(event,msg)}`.
struct Recorder(Mutex<Vec<Value>>);

impl LogHandler for Recorder {
    fn emit(&self, msg: &LogMsg) {
        self.0.lock().expect("recorder").push(Value::Object(msg.clone()));
    }
}

static RECORDERS: Mutex<Option<HashMap<usize, Arc<Recorder>>>> = Mutex::new(None);

fn value(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Value>> {
    obj.map(py_object_to_json_value).transpose()
}

/// `log.init(settings)`: `settings` is the settings object, with its `logging` key.
#[pyfunction]
#[pyo3(signature = (settings=None))]
pub fn log_init(settings: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
    let settings = value(settings)?;
    red_log::init(settings.as_ref().and_then(|s| s.get("logging")))
        .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
}

/// `log.log(msg)`.
#[pyfunction]
pub fn log_log(msg: &Bound<'_, PyAny>) -> PyResult<()> {
    match py_object_to_json_value(msg)? {
        Value::Object(msg) => {
            red_log::log(msg);
            Ok(())
        }
        _ => Err(pyo3::exceptions::PyTypeError::new_err("a log message is an object")),
    }
}

/// `log.error(msg)`, `log.warn(msg)`, ... by level name.
#[pyfunction]
pub fn log_level(level: &str, msg: &Bound<'_, PyAny>) -> PyResult<()> {
    let msg = py_object_to_json_value(msg)?;
    match level {
        "error" => red_log::error(msg),
        "warn" => red_log::warn(msg),
        "info" => red_log::info(msg),
        "debug" => red_log::debug(msg),
        "trace" => red_log::trace(msg),
        _ => return Err(pyo3::exceptions::PyValueError::new_err(format!("unknown level '{level}'"))),
    }
    Ok(())
}

/// `log.metric()`.
#[pyfunction]
pub fn log_metric() -> bool {
    red_log::metric()
}

/// Start (`True`) or stop capturing the console lines; return the lines captured so far.
#[pyfunction]
pub fn log_capture(on: bool) -> Vec<String> {
    red_log::capture_console(on)
}

/// `log.addHandler(recorder)`: return the recorder id.
#[pyfunction]
pub fn log_add_recorder() -> usize {
    let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
    let id = Arc::as_ptr(&recorder) as usize;
    red_log::add_handler(recorder.clone());
    RECORDERS.lock().expect("recorders").get_or_insert_with(HashMap::new).insert(id, recorder);
    id
}

/// `log.removeHandler(recorder)`.
#[pyfunction]
pub fn log_remove_recorder(id: usize) {
    if let Some(recorder) = RECORDERS.lock().expect("recorders").get_or_insert_with(HashMap::new).get(&id) {
        let handler: Arc<dyn LogHandler> = recorder.clone();
        red_log::remove_handler(&handler);
    }
}

/// The messages a recorder received.
#[pyfunction]
pub fn log_recorded(py: Python<'_>, id: usize) -> PyResult<Py<PyAny>> {
    let recorded = RECORDERS
        .lock()
        .expect("recorders")
        .get_or_insert_with(HashMap::new)
        .get(&id)
        .map(|r| r.0.lock().expect("recorder").clone())
        .unwrap_or_default();
    json_value_to_py_object(py, &Value::Array(recorded))
}

/// `Node.metric(eventname, msg, metricValue)` of a node `node_id` of type `node_type`: with no
/// event, whether metrics are on; else `None`, after the metric message.
#[pyfunction]
#[pyo3(signature = (node_id, node_type, event=None, msg=None, value=None))]
pub fn node_metric(
    node_id: &str,
    node_type: &str,
    event: Option<&str>,
    msg: Option<&Bound<'_, PyAny>>,
    value: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<bool>> {
    let Some(event) = event else { return Ok(Some(red_log::metric())) };
    let msg = self::value(msg)?;
    let msgid = msg.as_ref().and_then(|m| m.get("_msgid")).and_then(Value::as_str);
    red_log::node_metric(node_id, node_type, event, msgid, self::value(value)?);
    Ok(None)
}
