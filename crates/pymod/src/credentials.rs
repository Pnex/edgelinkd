//! Python bindings for the credentials store, so the pytest suite can port
//! `test/unit/@node-red/runtime/lib/nodes/credentials_spec.js`, which drives the store directly.

use std::sync::{Arc, Mutex};

use pnex_flow_core::runtime::credentials::{CredentialSettings, Credentials, CredentialsError};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use serde_json::Value;

use crate::json::{json_value_to_py_object, py_object_to_json_value};

/// The spec's `runtime.settings` stub: a Python object with `get`, `set` and `delete`.
/// A Python exception is "settings not available"; `None` from `get` is "not set".
struct PySettings(Py<PyAny>);

impl PySettings {
    fn call(&self, name: &str, args: (String, Option<Value>)) -> Result<Option<Value>, String> {
        Python::attach(|py| {
            let settings = self.0.bind(py);
            let result = match args.1 {
                Some(value) => {
                    let value = json_value_to_py_object(py, &value).map_err(|e| e.to_string())?;
                    settings.call_method1(name, (args.0, value))
                }
                None => settings.call_method1(name, (args.0,)),
            }
            .map_err(|e| e.to_string())?;
            if result.is_none() {
                Ok(None)
            } else {
                py_object_to_json_value(&result).map(Some).map_err(|e| e.to_string())
            }
        })
    }
}

impl CredentialSettings for PySettings {
    fn get(&self, key: &str) -> Result<Option<Value>, String> {
        self.call("get", (key.to_owned(), None))
    }
    fn set(&self, key: &str, value: Value) -> Result<(), String> {
        self.call("set", (key.to_owned(), Some(value))).map(|_| ())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        self.call("delete", (key.to_owned(), None)).map(|_| ())
    }
}

fn to_py_err(err: CredentialsError) -> PyErr {
    PyRuntimeError::new_err(err.code())
}

#[pyclass(name = "Credentials", module = "pnex_flow_pymod")]
pub struct PyCredentials {
    store: Credentials,
    warnings: Arc<Mutex<Vec<String>>>,
}

#[pymethods]
impl PyCredentials {
    /// Upstream `credentials.init({settings})`.
    #[new]
    fn new(settings: Py<PyAny>) -> Self {
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let sink = warnings.clone();
        let store = Credentials::new(Arc::new(PySettings(settings)))
            .with_warn(move |text| sink.lock().expect("warnings lock").push(text.to_owned()));
        PyCredentials { store, warnings }
    }

    /// Raises `RuntimeError("credentials_load_failed")` as upstream rejects with that code.
    fn load(&mut self, credentials: &Bound<'_, PyAny>) -> PyResult<()> {
        self.store.load(py_object_to_json_value(credentials)?).map_err(to_py_err)
    }

    fn add(&mut self, id: &str, creds: &Bound<'_, PyAny>) -> PyResult<()> {
        self.store.add(id, py_object_to_json_value(creds)?);
        Ok(())
    }

    fn get(&self, py: Python, id: &str) -> PyResult<Py<PyAny>> {
        match self.store.get(id) {
            Some(value) => json_value_to_py_object(py, value),
            None => Ok(py.None()),
        }
    }

    fn delete(&mut self, id: &str) {
        self.store.delete(id);
    }

    /// Returns the nodes as `clean` leaves them (their `credentials` taken out).
    fn clean(&mut self, py: Python, config: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let Value::Array(mut nodes) = py_object_to_json_value(config)? else {
            return Err(PyRuntimeError::new_err("config must be a list"));
        };
        self.store.clean(&mut nodes);
        json_value_to_py_object(py, &Value::Array(nodes))
    }

    fn register(&mut self, node_type: &str, definition: &Bound<'_, PyAny>) -> PyResult<()> {
        match py_object_to_json_value(definition)? {
            Value::Object(definition) => {
                self.store.register(node_type, definition);
                Ok(())
            }
            _ => Err(PyRuntimeError::new_err("definition must be a dict")),
        }
    }

    fn get_definition(&self, py: Python, node_type: &str) -> PyResult<Py<PyAny>> {
        match self.store.get_definition(node_type) {
            Some(def) => json_value_to_py_object(py, &Value::Object(def.clone())),
            None => Ok(py.None()),
        }
    }

    /// Returns the node as `extract` leaves it.
    fn extract(&mut self, py: Python, node: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let mut node = py_object_to_json_value(node)?;
        self.store.extract(&mut node);
        json_value_to_py_object(py, &node)
    }

    fn dirty(&self) -> bool {
        self.store.dirty()
    }

    fn export(&mut self, py: Python) -> PyResult<Py<PyAny>> {
        let value = self.store.export().map_err(to_py_err)?;
        json_value_to_py_object(py, &value)
    }

    /// The `log.warn` texts since the last call.
    fn take_warnings(&self) -> Vec<String> {
        std::mem::take(&mut *self.warnings.lock().expect("warnings lock"))
    }
}
