//! Python bindings for the flows module (`runtime/lib/flows/index.js`), over a memory storage.
//! See `tests/runtime/test_flows_index.py`.

use std::sync::{Arc, Mutex};

use pnex_flow_core::runtime::engine::DeploymentType;
use pnex_flow_core::runtime::flows_module::{FlowStorage, FlowsError, FlowsModule, StoredFlows};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use serde_json::Value;

use crate::json;

/// A storage that gives fixed flows and keeps what the module saves.
#[derive(Default)]
struct MemoryStorage {
    stored: Option<StoredFlows>,
    saved: Mutex<Option<Value>>,
}

#[async_trait::async_trait]
impl FlowStorage for MemoryStorage {
    async fn get_flows(&self) -> pnex_flow_core::Result<StoredFlows> {
        Ok(self.stored.clone().unwrap_or_default())
    }

    async fn save_flows(&self, flows: &Value, credentials: Option<&Value>) -> pnex_flow_core::Result<Option<String>> {
        *self.saved.lock().expect("saved lock") =
            Some(serde_json::json!({ "flows": flows, "credentials": credentials }));
        Ok(None)
    }
}

/// An error as a `RuntimeError`, with the upstream code first: `"type_in_use: Type in use: ..."`.
fn to_py_err(err: anyhow::Error) -> PyErr {
    match err.downcast_ref::<FlowsError>() {
        Some(e) => PyRuntimeError::new_err(format!("{}: {}", e.code, e.message)),
        None => PyRuntimeError::new_err(format!("{err:#}")),
    }
}

/// `Flows(storage_flows=None, storage_credentials=None, storage_rev=None, config=None)`: a flows
/// module whose storage gives these flows.
#[pyclass(name = "Flows", module = "pnex_flow_pymod")]
pub struct PyFlows {
    module: Arc<FlowsModule>,
    storage: Arc<MemoryStorage>,
}

#[pymethods]
impl PyFlows {
    #[new]
    #[pyo3(signature = (storage_flows=None, storage_credentials=None, storage_rev=None, config=None))]
    fn new(
        storage_flows: Option<&Bound<'_, PyAny>>,
        storage_credentials: Option<&Bound<'_, PyAny>>,
        storage_rev: Option<String>,
        config: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let stored = match storage_flows {
            Some(flows) => Some(StoredFlows {
                flows: json::py_object_to_json_value(flows)?,
                credentials: match storage_credentials {
                    Some(c) => json::py_object_to_json_value(c)?,
                    None => serde_json::json!({}),
                },
                rev: storage_rev,
            }),
            None => None,
        };
        let config = match config {
            Some(c) => Some(
                config::Config::try_from(&json::py_object_to_json_value(c)?)
                    .map_err(|e| PyRuntimeError::new_err(e.to_string()))?,
            ),
            None => None,
        };
        let registry = pnex_flow_core::runtime::registry::RegistryBuilder::default().build().map_err(to_py_err)?;
        let storage = Arc::new(MemoryStorage { stored, saved: Mutex::new(None) });
        Ok(Self { module: Arc::new(FlowsModule::new(storage.clone(), registry, config)), storage })
    }

    /// What the module saved last (`{"flows", "credentials"}`), or `None`.
    fn saved(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let saved = self.storage.saved.lock().expect("saved lock").clone().unwrap_or(Value::Null);
        json::json_value_to_py_object(py, &saved)
    }

    /// `getFlows().flows`, or `None`.
    fn get_flows(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let flows = self.module.get_flows().map(|a| Value::Array(a.flows)).unwrap_or(Value::Null);
        json::json_value_to_py_object(py, &flows)
    }

    /// The nodes that `eachNode` gives.
    fn each_node(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let mut nodes = Vec::new();
        self.module.each_node(|n| nodes.push(n.clone()));
        json::json_value_to_py_object(py, &Value::Array(nodes))
    }

    fn check_type_in_use(&self, id: &str) -> PyResult<()> {
        self.module.check_type_in_use(id).map_err(to_py_err)
    }

    /// Whether the engine of the module runs.
    fn is_running<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let module = self.module.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Ok(module.engine().await.is_some_and(|e| e.is_running()))
        })
    }

    #[pyo3(signature = (force_start=false))]
    fn load<'a>(&self, py: Python<'a>, force_start: bool) -> PyResult<Bound<'a, PyAny>> {
        let module = self.module.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { module.load(force_start).await.map_err(to_py_err) })
    }

    #[pyo3(signature = (config, credentials=None, deployment_type="full"))]
    fn set_flows<'a>(
        &self,
        py: Python<'a>,
        config: &Bound<'a, PyAny>,
        credentials: Option<&Bound<'a, PyAny>>,
        deployment_type: &str,
    ) -> PyResult<Bound<'a, PyAny>> {
        let module = self.module.clone();
        if deployment_type == "load" {
            // Upstream `setFlows(config, "load")` reads the flows of the storage, as `load` does.
            return pyo3_async_runtimes::tokio::future_into_py(py, async move {
                module.load(false).await.map_err(to_py_err)
            });
        }
        let config = json::py_object_to_json_value(config)?.as_array().cloned().unwrap_or_default();
        let credentials = credentials.map(json::py_object_to_json_value).transpose()?;
        let deployment_type: DeploymentType =
            deployment_type.parse().map_err(|e: pnex_flow_core::PnexFlowError| to_py_err(e.into()))?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            module.set_flows(config, credentials, deployment_type).await.map_err(to_py_err)
        })
    }

    fn add_flow<'a>(&self, py: Python<'a>, flow: &Bound<'a, PyAny>) -> PyResult<Bound<'a, PyAny>> {
        let flow = json::py_object_to_json_value(flow)?;
        let module = self.module.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { module.add_flow(&flow).await.map_err(to_py_err) })
    }

    fn start_flows<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let module = self.module.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { module.start_flows().await.map_err(to_py_err) })
    }

    fn stop_flows<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let module = self.module.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { module.stop_flows().await.map_err(to_py_err) })
    }
}
