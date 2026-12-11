//! Python bindings for the context stores.
//!
//! The pytest suite mirrors Node-RED's own context-storage specs, which drive a store directly
//! rather than through a flow. This exposes the Rust [`ContextStore`] to Python so those specs
//! can be ported one `it()` at a time, on the store the runtime actually uses.

use std::{str::FromStr, sync::Arc};

use pnex_flow_core::PnexFlowError;
use pnex_flow_core::runtime::context::{
    Context, ContextManager, ContextManagerBuilder, ContextStore, ContextStoreOptions, create_context_store,
};
use pnex_flow_core::runtime::model::{ElementId, Variant, propex};
use pyo3::exceptions::{PyKeyError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};

use crate::json;

/// Map a core error onto the Python one that matches its meaning.
///
/// The stores signal "no such value" with [`PnexFlowError::OutOfRange`] — the same thing
/// Node-RED reports as `undefined` — which is a `KeyError` here. Anything else is a real
/// failure, such as a corrupt context file, and surfaces as a `RuntimeError`.
fn to_py_err(err: anyhow::Error) -> PyErr {
    if matches!(err.downcast_ref::<PnexFlowError>(), Some(PnexFlowError::OutOfRange)) {
        PyKeyError::new_err("The context key is not set")
    } else {
        PyRuntimeError::new_err(err.to_string())
    }
}

/// Convert a Python value into the message model's [`Variant`].
///
/// `None` becomes JSON `null`, which the stores keep as a real value; deleting a key goes
/// through [`PyContextStore::remove`] instead. A value the message model cannot represent is
/// rejected rather than quietly turned into `null`.
fn py_to_variant(obj: &Bound<'_, PyAny>) -> PyResult<Variant> {
    if obj.is_none() {
        return Ok(Variant::Null);
    }
    if let Ok(list) = obj.cast::<PyList>() {
        let mut items = Vec::with_capacity(list.len());
        for item in list.iter() {
            items.push(py_to_variant(&item)?);
        }
        return Ok(Variant::Array(items));
    }
    if let Ok(tuple) = obj.cast::<PyTuple>() {
        let mut items = Vec::with_capacity(tuple.len());
        for item in tuple.iter() {
            items.push(py_to_variant(&item)?);
        }
        return Ok(Variant::Array(items));
    }
    if let Ok(dict) = obj.cast::<PyDict>() {
        if dict.len() == 2
            && dict.get_item("$__el_type")?.and_then(|value| value.extract::<String>().ok()).as_deref()
                == Some("Buffer")
        {
            let json = json::py_object_to_json_value(obj)?;
            return serde_json::from_value(json)
                .map_err(|error| PyTypeError::new_err(format!("Invalid tagged Buffer context value: {error}")));
        }
        let mut map = pnex_flow_core::runtime::model::VariantObjectMap::new();
        for (key, value) in dict.iter() {
            map.insert(key.extract::<String>()?, py_to_variant(&value)?);
        }
        return Ok(Variant::Object(map));
    }
    // `bool` is a subclass of `int` in Python, so it has to be tested for first.
    if let Ok(boolean) = obj.cast::<PyBool>() {
        return Ok(Variant::from(boolean.is_true()));
    }
    if let Ok(int) = obj.cast::<PyInt>() {
        return Ok(Variant::from(int.extract::<i64>()?));
    }
    if let Ok(float) = obj.cast::<PyFloat>() {
        return Ok(Variant::from(float.extract::<f64>()?));
    }
    if let Ok(string) = obj.cast::<PyString>() {
        return Ok(Variant::from(string.extract::<String>()?));
    }
    Err(PyTypeError::new_err(format!("Unsupported context value of type '{}'", obj.get_type().name()?)))
}

fn variant_to_py(py: Python<'_>, value: &Variant) -> PyResult<Py<PyAny>> {
    json::json_value_to_py_object(py, &json::variant_to_bridge_json(value))
}

/// A context store, constructible from a provider name and its options.
///
/// Every method is a coroutine; see `tests/context/test_localfilesystem_store.py` for the
/// behaviour each one is expected to have.
#[pyclass(name = "ContextStore", module = "pnex_flow_pymod")]
pub struct PyContextStore {
    store: Arc<dyn ContextStore>,
}

#[pymethods]
impl PyContextStore {
    /// `ContextStore.create(provider, name, options=None)` — build one store.
    ///
    /// `options` is the provider's own configuration object, the same keys the flat
    /// `[runtime.context.stores]` table holds in `pnex-flow.toml`.
    #[staticmethod]
    #[pyo3(signature = (provider, name, options=None))]
    fn create(provider: &str, name: &str, options: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let options = match options {
            Some(options) => json::py_object_to_json_value(options)?,
            None => serde_json::Value::Null,
        };
        let options = ContextStoreOptions::from_json_options(provider, options)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let store = create_context_store(name, &options).map_err(to_py_err)?;
        Ok(Self { store: Arc::from(store) })
    }

    /// Load whatever the store persists, and create its storage area.
    fn open<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            store.open().await.map_err(to_py_err)?;
            Ok(())
        })
    }

    /// Flush and release the store.
    fn close<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            store.close().await.map_err(to_py_err)?;
            Ok(())
        })
    }

    /// Read one property, by path expression. Raises `KeyError` when it is not set.
    fn get<'a>(&self, py: Python<'a>, scope: String, key: String) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let path = propex::parse(&key).map_err(|e| PyValueError::new_err(e.to_string()))?;
            let value = store.get_one(&scope, &path).await.map_err(to_py_err)?;
            Python::attach(|py| variant_to_py(py, &value))
        })
    }

    /// Read several properties at once; a property that is not set comes back as `None`.
    fn get_many<'a>(&self, py: Python<'a>, scope: String, keys: Vec<String>) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let borrowed: Vec<&str> = keys.iter().map(String::as_str).collect();
            let values = store.get_many(&scope, &borrowed).await.map_err(to_py_err)?;
            Python::attach(|py| {
                let list = PyList::empty(py);
                for value in &values {
                    list.append(variant_to_py(py, value)?)?;
                }
                Ok(list.into_any().unbind())
            })
        })
    }

    /// Write one property, by path expression. `None` is stored as JSON `null`.
    fn set<'a>(
        &self,
        py: Python<'a>,
        scope: String,
        key: String,
        value: &Bound<'_, PyAny>,
    ) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        let value = py_to_variant(value)?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let path = propex::parse(&key).map_err(|e| PyValueError::new_err(e.to_string()))?;
            store.set_one(&scope, &path, value).await.map_err(to_py_err)?;
            Ok(())
        })
    }

    /// Write several properties in one operation.
    ///
    /// Mirrors Node-RED's array form of `set`: when `values` is not a list only the first key
    /// takes it, and the remaining keys are set to JSON `null`.
    fn set_many<'a>(
        &self,
        py: Python<'a>,
        scope: String,
        keys: Vec<String>,
        values: &Bound<'_, PyAny>,
    ) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        let mut values: Vec<Variant> = match values.cast::<PyList>() {
            Ok(list) => list.iter().map(|item| py_to_variant(&item)).collect::<PyResult<_>>()?,
            Err(_) => vec![py_to_variant(values)?],
        };
        // Node-RED pads a short value list with `null` rather than skipping the key.
        values.resize(keys.len().max(values.len()), Variant::Null);

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let pairs = keys.into_iter().zip(values).collect();
            store.set_many(&scope, pairs).await.map_err(to_py_err)?;
            Ok(())
        })
    }

    /// Remove one property and return the value it held.
    fn remove<'a>(&self, py: Python<'a>, scope: String, key: String) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let path = propex::parse(&key).map_err(|e| PyValueError::new_err(e.to_string()))?;
            let value = store.remove_one(&scope, &path).await.map_err(to_py_err)?;
            Python::attach(|py| variant_to_py(py, &value))
        })
    }

    /// Enumerate the top-level keys of a scope.
    fn keys<'a>(&self, py: Python<'a>, scope: String) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let keys = store.get_keys(&scope).await.map_err(to_py_err)?;
            Python::attach(|py| Ok(PyList::new(py, keys)?.into_any().unbind()))
        })
    }

    /// Drop a whole scope.
    fn delete<'a>(&self, py: Python<'a>, scope: String) -> PyResult<Bound<'a, PyAny>> {
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            store.delete(&scope).await.map_err(to_py_err)?;
            Ok(())
        })
    }

    /// Drop every scope that does not belong to one of `active_nodes`.
    ///
    /// The ids are the runtime's element ids, the 16-digit hex strings a scope is built from.
    fn clean<'a>(&self, py: Python<'a>, active_nodes: Vec<String>) -> PyResult<Bound<'a, PyAny>> {
        let mut active = Vec::with_capacity(active_nodes.len());
        // Node-RED callers may list "global": it is no node id, and the global scope is never cleaned.
        for name in active_nodes.into_iter().filter(|name| name != "global") {
            let id = ElementId::from_str(&name)
                .map_err(|_| PyValueError::new_err(format!("Not a valid node or flow id: '{name}'")))?;
            active.push(id);
        }
        let store = self.store.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            store.clean(&active).await.map_err(to_py_err)?;
            Ok(())
        })
    }
}

/// A context manager, the counterpart of Node-RED's `lib/nodes/context` module.
///
/// `ContextManager(config)` reads the same settings as the engine: `runtime.context`,
/// `functionGlobalContext` and `exportGlobalContextKeys`. See `tests/context/test_context_index.py`.
#[pyclass(name = "ContextManager", module = "pnex_flow_pymod")]
pub struct PyContextManager {
    manager: Arc<ContextManager>,
    global: Context,
}

/// One context, with the `get`/`set`/`keys` of Node-RED's context objects. A value that is not
/// set reads as `None`. `unset(key)` is `set(key, undefined)`.
#[pyclass(name = "Context", module = "pnex_flow_pymod")]
pub struct PyContext {
    ctx: Context,
    flow: Option<Context>,
    global: Option<Context>,
}

fn bare(ctx: Context) -> PyContext {
    PyContext { ctx, flow: None, global: None }
}

#[pymethods]
impl PyContextManager {
    #[new]
    #[pyo3(signature = (config=None))]
    fn new(config: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let json = match config {
            Some(config) => json::py_object_to_json_value(config)?,
            None => serde_json::json!({}),
        };
        let config = config::Config::try_from(&json).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        let manager = ContextManagerBuilder::new()
            .with_config(&config)
            .and_then(|b| b.build())
            .map_err(|e| PyRuntimeError::new_err(format!("{e:#}")))?;
        let global = manager.new_global_context();
        Ok(Self { manager, global })
    }

    fn open<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let manager = self.manager.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { manager.open_all().await.map_err(to_py_err) })
    }

    fn close<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let manager = self.manager.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { manager.close_all().await.map_err(to_py_err) })
    }

    /// Node-RED `clean({allNodes})`: keep the contexts of `active_nodes` (element ids).
    fn clean<'a>(&self, py: Python<'a>, active_nodes: Vec<String>) -> PyResult<Bound<'a, PyAny>> {
        let active = active_nodes
            .iter()
            .map(|name| {
                ElementId::from_str(name).map_err(|_| PyValueError::new_err(format!("Not an element id: '{name}'")))
            })
            .collect::<PyResult<Vec<_>>>()?;
        let manager = self.manager.clone();
        pyo3_async_runtimes::tokio::future_into_py(
            py,
            async move { manager.clean_all(&active).await.map_err(to_py_err) },
        )
    }

    /// Node-RED `delete(id, flowId)`.
    #[pyo3(signature = (id, flow_id=None))]
    fn delete<'a>(&self, py: Python<'a>, id: String, flow_id: Option<String>) -> PyResult<Bound<'a, PyAny>> {
        let scope = match flow_id {
            Some(flow_id) => format!("{id}:{flow_id}"),
            None => id,
        };
        let manager = self.manager.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            manager.delete_context(&scope).await.map_err(to_py_err)
        })
    }

    fn clear<'a>(&self, py: Python<'a>) -> PyResult<Bound<'a, PyAny>> {
        let manager = self.manager.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { manager.clear().await.map_err(to_py_err) })
    }

    /// Node-RED `listStores()`: `{"default": name, "stores": [names]}`.
    fn list_stores(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let (default, stores) = self.manager.list_stores();
        let dict = PyDict::new(py);
        dict.set_item("default", default)?;
        dict.set_item("stores", stores)?;
        Ok(dict.into_any().unbind())
    }

    /// Node-RED `getFlowContext(flowId, parentFlowId)`.
    #[pyo3(signature = (flow_id, parent_flow_id=None))]
    fn get_flow_context(&self, flow_id: String, parent_flow_id: Option<String>) -> PyContext {
        if flow_id == "global" {
            return bare(self.global.clone());
        }
        let parent = parent_flow_id.and_then(|id| self.manager.get_context(&id));
        bare(self.manager.new_context(parent.as_ref(), flow_id))
    }

    /// Node-RED `get(nodeId, flowId)`: a node context, with `flow` and `global`.
    #[pyo3(signature = (id, flow_id=None))]
    fn get(&self, id: String, flow_id: Option<String>) -> PyContext {
        match flow_id {
            None if id == "global" => bare(self.global.clone()),
            None => bare(self.manager.get_context(&id).unwrap_or_else(|| self.manager.new_context(None, id))),
            Some(flow_id) => {
                let scope = format!("{id}:{flow_id}");
                let ctx = self.manager.get_context(&scope).unwrap_or_else(|| self.manager.new_context(None, scope));
                PyContext { ctx, flow: self.manager.get_context(&flow_id), global: Some(self.global.clone()) }
            }
        }
    }
}

fn keys_arg(key: &Bound<'_, PyAny>) -> PyResult<Result<Vec<String>, String>> {
    if key.cast::<PyList>().is_ok() { Ok(Ok(key.extract()?)) } else { Ok(Err(key.extract()?)) }
}

#[pymethods]
impl PyContext {
    #[getter]
    fn flow(&self) -> Option<PyContext> {
        self.flow.clone().map(bare)
    }

    #[getter(global_)]
    fn global_context(&self) -> Option<PyContext> {
        self.global.clone().map(bare)
    }

    /// `get(key)` or `get([keys])`, in `store`.
    #[pyo3(signature = (key, store=None))]
    fn get<'a>(&self, py: Python<'a>, key: &Bound<'_, PyAny>, store: Option<String>) -> PyResult<Bound<'a, PyAny>> {
        let ctx = self.ctx.clone();
        let key = keys_arg(key)?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            match key {
                Ok(keys) => {
                    let values = ctx.get_values(&keys, store.as_deref()).await.map_err(to_py_err)?;
                    Python::attach(|py| {
                        let list = PyList::empty(py);
                        for value in &values {
                            list.append(match value {
                                Some(value) => variant_to_py(py, value)?,
                                None => py.None(),
                            })?;
                        }
                        Ok(list.into_any().unbind())
                    })
                }
                Err(key) => {
                    let value = ctx.get_value(&key, store.as_deref(), &[]).await.map_err(to_py_err)?;
                    Python::attach(|py| match value {
                        Some(value) => variant_to_py(py, &value),
                        None => Ok(py.None()),
                    })
                }
            }
        })
    }

    /// `set(key, value)` or `set([keys], [values])`, in `store`. `None` is JSON `null`.
    #[pyo3(signature = (key, value, store=None))]
    fn set<'a>(
        &self,
        py: Python<'a>,
        key: &Bound<'_, PyAny>,
        value: &Bound<'_, PyAny>,
        store: Option<String>,
    ) -> PyResult<Bound<'a, PyAny>> {
        let ctx = self.ctx.clone();
        let key = keys_arg(key)?;
        let values: Vec<Option<Variant>> = match value.cast::<PyList>() {
            Ok(list) if key.is_ok() => list.iter().map(|v| py_to_variant(&v).map(Some)).collect::<PyResult<_>>()?,
            _ => vec![Some(py_to_variant(value)?)],
        };
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            match key {
                Ok(keys) => ctx.set_values(&keys, &values, store.as_deref()).await,
                Err(key) => ctx.set_value(&key, values.into_iter().next().flatten(), store.as_deref(), &[]).await,
            }
            .map_err(to_py_err)
        })
    }

    /// `set(key, undefined)`: delete the key.
    #[pyo3(signature = (key, store=None))]
    fn unset<'a>(&self, py: Python<'a>, key: String, store: Option<String>) -> PyResult<Bound<'a, PyAny>> {
        let ctx = self.ctx.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            ctx.set_value(&key, None, store.as_deref(), &[]).await.map_err(to_py_err)
        })
    }

    #[pyo3(signature = (store=None))]
    fn keys<'a>(&self, py: Python<'a>, store: Option<String>) -> PyResult<Bound<'a, PyAny>> {
        let ctx = self.ctx.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let keys = ctx.keys_of(store.as_deref()).await.map_err(to_py_err)?;
            Python::attach(|py| Ok(PyList::new(py, keys)?.into_any().unbind()))
        })
    }
}

/// The calls made to `test` context stores since the last call: `(store, method, args)`.
#[pyfunction]
pub fn take_context_store_calls(py: Python<'_>) -> PyResult<Py<PyAny>> {
    let calls: Vec<serde_json::Value> = pnex_flow_core::runtime::context::recording::take_recorded_calls()
        .into_iter()
        .map(|(store, method, args)| serde_json::json!([store, method, args]))
        .collect();
    json::json_value_to_py_object(py, &serde_json::Value::Array(calls))
}
