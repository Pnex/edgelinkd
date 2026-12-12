//! Python bindings for the node registry (`crates/core/src/runtime/registry`), so the pytest
//! suite can port the specs of `@node-red/registry/lib/*`, which drive these parts directly.

use std::sync::{Arc, Mutex};

use pnex_flow_core::runtime::nodes::MetaNode;
use pnex_flow_core::runtime::registry::library::{ExampleEntry, ExampleLibrary};
use pnex_flow_core::runtime::registry::type_registry::RegistryError;
use pnex_flow_core::runtime::registry::{TypeRegistry, deprecated, loader, subflow, util};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use serde_json::Value;

use crate::json::{json_value_to_py_object, py_object_to_json_value};
use crate::settings::PyRuntimeSettings;

fn to_py_err(e: RegistryError) -> PyErr {
    PyRuntimeError::new_err(e.0)
}

fn opt(py: Python, value: Option<Value>) -> PyResult<Py<PyAny>> {
    match value {
        Some(v) => json_value_to_py_object(py, &v),
        None => Ok(py.None()),
    }
}

fn path_opt(path: Option<std::path::PathBuf>) -> Option<String> {
    path.map(|p| p.to_string_lossy().into_owned())
}

/// The registry of the node modules (upstream `typeRegistry`). `events()` gives the events that
/// it emitted, as `[name, value]`.
#[pyclass(name = "TypeRegistry", module = "pnex_flow_pymod")]
pub struct PyTypeRegistry {
    inner: TypeRegistry,
    events: Arc<Mutex<Vec<(String, Value)>>>,
}

#[pymethods]
impl PyTypeRegistry {
    #[new]
    #[pyo3(signature = (settings=None))]
    fn new(settings: Option<&PyRuntimeSettings>) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let inner = TypeRegistry::new(settings.map(|s| s.settings.clone())).with_events(Arc::new(
            move |name: &str, value: &Value| sink.lock().expect("events lock").push((name.to_owned(), value.clone())),
        ));
        PyTypeRegistry { inner, events }
    }

    fn events(&self, py: Python) -> PyResult<Py<PyAny>> {
        let list: Vec<Value> = self
            .events
            .lock()
            .expect("events lock")
            .iter()
            .map(|(n, v)| Value::Array(vec![n.clone().into(), v.clone()]))
            .collect();
        json_value_to_py_object(py, &Value::Array(list))
    }

    fn load(&self) -> PyResult<()> {
        self.inner.load().map_err(to_py_err)
    }

    fn clear(&self) {
        self.inner.clear();
    }

    /// The loader of the linked nodes for the modules in `modules` (all of them for `None`).
    #[pyo3(signature = (modules=None))]
    fn load_builtins(&self, modules: Option<Vec<String>>) -> PyResult<()> {
        let metas: Vec<&'static MetaNode> = pnex_flow_core::runtime::registry::builtins()
            .filter(|m| modules.as_ref().is_none_or(|list| list.iter().any(|n| n == m.module)))
            .collect();
        self.inner.load_metas(&metas).map_err(to_py_err)
    }

    fn add_module(&self, module: &Bound<'_, PyAny>) -> PyResult<()> {
        self.inner.add_module(py_object_to_json_value(module)?);
        Ok(())
    }

    fn remove_module(&self, py: Python, name: &str) -> PyResult<Py<PyAny>> {
        json_value_to_py_object(py, &Value::Array(self.inner.remove_module(name).map_err(to_py_err)?))
    }

    fn enable_node_set(&self, py: Python, id: &str) -> PyResult<Py<PyAny>> {
        json_value_to_py_object(py, &self.inner.enable_node_set(id).map_err(to_py_err)?)
    }

    fn disable_node_set(&self, py: Python, id: &str) -> PyResult<Py<PyAny>> {
        json_value_to_py_object(py, &self.inner.disable_node_set(id).map_err(to_py_err)?)
    }

    fn enable_node(&self, py: Python, id: &str) -> PyResult<Py<PyAny>> {
        json_value_to_py_object(py, &self.inner.enable_node(id).map_err(to_py_err)?)
    }

    fn load_node_set(&self, py: Python, id: &str) -> PyResult<Py<PyAny>> {
        json_value_to_py_object(py, &self.inner.load_node_set(id).map_err(to_py_err)?)
    }

    fn save_node_list(&self) -> PyResult<()> {
        self.inner.save_node_list().map_err(to_py_err)
    }

    fn clean_module_list(&self) {
        self.inner.clean_module_list();
    }

    #[pyo3(signature = (id, lang=None))]
    fn get_node_config(&self, id: &str, lang: Option<&str>) -> Option<String> {
        self.inner.get_node_config(id, lang)
    }

    #[pyo3(signature = (lang=None))]
    fn get_all_node_configs(&self, lang: Option<&str>) -> String {
        self.inner.get_all_node_configs(lang)
    }

    fn get_module_info(&self, py: Python, name: &str) -> PyResult<Py<PyAny>> {
        opt(py, self.inner.get_module_info(name))
    }

    fn get_node_info(&self, py: Python, id: &str) -> PyResult<Py<PyAny>> {
        opt(py, self.inner.get_node_info(id))
    }

    fn get_full_node_info(&self, py: Python, id: &str) -> PyResult<Py<PyAny>> {
        opt(py, self.inner.get_full_node_info(id))
    }

    /// `filter` is a Python callable that gets each node set.
    #[pyo3(signature = (filter=None))]
    fn get_node_list(&self, py: Python, filter: Option<Py<PyAny>>) -> PyResult<Py<PyAny>> {
        let list = match filter {
            Some(f) => {
                let f = |node: &Value| -> bool {
                    Python::attach(|py| {
                        json_value_to_py_object(py, node)
                            .and_then(|n| f.bind(py).call1((n,)))
                            .and_then(|r| r.is_truthy())
                            .unwrap_or(false)
                    })
                };
                self.inner.get_node_list(Some(&f))
            }
            None => self.inner.get_node_list(None),
        };
        json_value_to_py_object(py, &Value::Array(list))
    }

    fn get_module_list(&self, py: Python) -> PyResult<Py<PyAny>> {
        json_value_to_py_object(py, &Value::Object(self.inner.get_module_list()))
    }

    fn get_type_id(&self, type_name: &str) -> Option<String> {
        self.inner.get_type_id(type_name)
    }

    fn register_node_constructor(&self, node_set: &str, type_name: &str) -> PyResult<()> {
        self.inner.register_node_constructor(node_set, type_name).map_err(to_py_err)
    }

    fn register_subflow(&self, py: Python, node_set: &str, subflow: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        let result = self.inner.register_subflow(node_set, &py_object_to_json_value(subflow)?).map_err(to_py_err)?;
        json_value_to_py_object(py, &result)
    }

    fn get_subflow_module(&self, py: Python, type_name: &str) -> PyResult<Py<PyAny>> {
        opt(py, self.inner.get_subflow_module(type_name))
    }

    fn get_node_icon_path(&self, module: &str, icon: &str) -> PyResult<Option<String>> {
        Ok(path_opt(self.inner.get_node_icon_path(module, icon).map_err(to_py_err)?))
    }

    fn get_node_icons(&self, py: Python) -> PyResult<Py<PyAny>> {
        json_value_to_py_object(py, &Value::Object(self.inner.get_node_icons()))
    }

    fn get_module_resource(&self, module: &str, path: &str) -> Option<String> {
        path_opt(self.inner.get_module_resource(module, path))
    }

    fn get_example_flows(&self, py: Python) -> PyResult<Py<PyAny>> {
        opt(py, self.inner.get_example_flows().map(Value::Object))
    }

    fn get_example_flow_path(&self, module: &str, path: &str) -> Option<String> {
        path_opt(self.inner.get_example_flow_path(module, path))
    }
}

/// The example flows of the modules (upstream `library`).
#[pyclass(name = "ExampleLibrary", module = "pnex_flow_pymod")]
pub struct PyExampleLibrary {
    inner: Mutex<ExampleLibrary>,
}

#[pymethods]
impl PyExampleLibrary {
    #[new]
    fn new() -> Self {
        PyExampleLibrary { inner: Mutex::new(ExampleLibrary::default()) }
    }

    fn add_examples_dir(&self, module: &str, path: &str) -> PyResult<()> {
        self.inner
            .lock()
            .expect("library lock")
            .add_examples_dir(module, path)
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))
    }

    fn remove_examples_dir(&self, module: &str) {
        self.inner.lock().expect("library lock").remove_examples_dir(module);
    }

    fn get_example_flows(&self, py: Python) -> PyResult<Py<PyAny>> {
        opt(py, self.inner.lock().expect("library lock").get_example_flows().cloned().map(Value::Object))
    }

    fn get_example_flow_path(&self, module: &str, path: &str) -> Option<String> {
        path_opt(self.inner.lock().expect("library lock").get_example_flow_path(module, path))
    }

    /// `["listing", [...]]`, `["flow", <path>]` or `None` (`not_found`).
    fn get_entry(&self, py: Python, path: &str) -> PyResult<Py<PyAny>> {
        let entry = self.inner.lock().expect("library lock").get_entry(path).map(|e| match e {
            ExampleEntry::Listing(list) => serde_json::json!(["listing", list]),
            ExampleEntry::Flow(path) => serde_json::json!(["flow", path.to_string_lossy()]),
        });
        opt(py, entry)
    }
}

/// Upstream `deprecated.get(type)`.
#[pyfunction]
pub fn registry_deprecated(py: Python, type_name: &str) -> PyResult<Py<PyAny>> {
    opt(py, deprecated::get(type_name))
}

/// Upstream `checkModuleAllowed(module, version, parseModuleList(allow), parseModuleList(deny))`.
#[pyfunction]
#[pyo3(signature = (module, version, allow, deny))]
pub fn registry_check_module_allowed(
    module: &str,
    version: Option<&str>,
    allow: Option<Vec<String>>,
    deny: Option<Vec<String>>,
) -> bool {
    let allow = util::parse_module_list(allow.as_deref());
    let deny = util::parse_module_list(deny.as_deref());
    util::check_module_allowed(module, version, &allow, &deny)
}

/// Upstream `loader.getNodeHelp(node, lang)`: `(help, node)`, as the bridge cannot change the
/// node in place.
#[pyfunction]
pub fn registry_get_node_help(
    py: Python,
    node: &Bound<'_, PyAny>,
    lang: &str,
) -> PyResult<(Option<String>, Py<PyAny>)> {
    let mut node = py_object_to_json_value(node)?;
    let help = loader::get_node_help(&mut node, lang);
    Ok((help, json_value_to_py_object(py, &node)?))
}

/// Upstream `localfilesystem.getNodeFiles()` with the user directory `user_dir`.
#[pyfunction]
#[pyo3(signature = (user_dir=None))]
pub fn registry_get_node_files(py: Python, user_dir: Option<&str>) -> PyResult<Py<PyAny>> {
    let files = pnex_flow_core::runtime::registry::localfilesystem::get_node_files(user_dir.map(std::path::Path::new));
    json_value_to_py_object(py, &Value::Object(files))
}

/// Upstream `subflow.register(id, subflow)`.
#[pyfunction]
pub fn registry_subflow_register(py: Python, subflow: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    json_value_to_py_object(py, &subflow::register(&py_object_to_json_value(subflow)?))
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyTypeRegistry>()?;
    m.add_class::<PyExampleLibrary>()?;
    m.add_function(wrap_pyfunction!(registry_deprecated, m)?)?;
    m.add_function(wrap_pyfunction!(registry_check_module_allowed, m)?)?;
    m.add_function(wrap_pyfunction!(registry_get_node_help, m)?)?;
    m.add_function(wrap_pyfunction!(registry_subflow_register, m)?)?;
    m.add_function(wrap_pyfunction!(registry_get_node_files, m)?)?;
    Ok(())
}
