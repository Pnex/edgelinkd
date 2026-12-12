//! The example flows of the modules: port of upstream `@node-red/registry/lib/library.js`.
//!
//! An `examples` directory of a module holds flow files (`*.json`) and sub directories. The tree of
//! a module is `{"f": [<flow names>], "d": {<dir>: <tree>}}`. The `examples` library of the editor
//! reads it (`GET /library/_examples/flows/...`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

#[derive(Debug, Default, Clone)]
pub struct ExampleLibrary {
    roots: Map<String, Value>,
    flows: Option<Map<String, Value>>,
}

/// The tree of a directory, the names in sorted order (upstream `getFlowsFromPath`).
fn flows_from_path(path: &Path) -> std::io::Result<Map<String, Value>> {
    let mut entries: Vec<_> = std::fs::read_dir(path)?.flatten().map(|e| e.path()).collect();
    entries.sort();
    let mut files = Vec::new();
    let mut dirs = Map::new();
    for entry in entries {
        let name = entry.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Upstream `lstat`: a link is neither a directory nor a flow file.
        let Ok(meta) = std::fs::symlink_metadata(&entry) else { continue };
        if meta.is_dir() {
            dirs.insert(name, Value::Object(flows_from_path(&entry)?));
        } else if let Some(stem) = name.strip_suffix(".json") {
            files.push(Value::String(stem.to_owned()));
        }
    }
    let mut result = Map::new();
    if !files.is_empty() {
        result.insert("f".to_owned(), Value::Array(files));
    }
    if !dirs.is_empty() {
        result.insert("d".to_owned(), Value::Object(dirs));
    }
    Ok(result)
}

impl ExampleLibrary {
    /// Upstream `addExamplesDir`: a module without any flow file is not listed.
    pub fn add_examples_dir(&mut self, module: &str, path: impl Into<PathBuf>) -> std::io::Result<()> {
        let path = path.into();
        self.roots.insert(module.to_owned(), Value::String(path.to_string_lossy().into_owned()));
        let result = flows_from_path(&path)?;
        if !Value::Object(result.clone()).to_string().contains("{\"f\":") {
            return Ok(());
        }
        self.flows.get_or_insert_with(Map::new).insert(module.to_owned(), Value::Object(result));
        Ok(())
    }

    /// Upstream `removeExamplesDir`.
    pub fn remove_examples_dir(&mut self, module: &str) {
        self.roots.remove(module);
        if let Some(flows) = &mut self.flows {
            flows.remove(module);
            if flows.is_empty() {
                self.flows = None;
            }
        }
    }

    /// Upstream `getExampleFlows`: `None` when no module has an example flow.
    pub fn get_example_flows(&self) -> Option<&Map<String, Value>> {
        self.flows.as_ref()
    }

    /// Upstream `getExampleFlowPath`: the file of the flow `path` of `module`.
    pub fn get_example_flow_path(&self, module: &str, path: &str) -> Option<PathBuf> {
        let root = self.roots.get(module)?.as_str()?;
        Some(PathBuf::from(format!("{}.json", Path::new(root).join(path).display())))
    }

    /// Upstream `library/examples.js` `getEntry`: the module list for an empty path, the listing
    /// of a directory (`[dir, ..., {"fn": flow}, ...]`), or the file of a flow. `None` is
    /// `not_found`.
    pub fn get_entry(&self, path: &str) -> Option<ExampleEntry> {
        let empty = Map::new();
        let examples = self.flows.as_ref().unwrap_or(&empty);
        if path.is_empty() {
            return Some(ExampleEntry::Listing(examples.keys().cloned().map(Value::String).collect()));
        }
        let mut parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
        let mut module = parts.remove(0).to_owned();
        if module.starts_with('@') && !parts.is_empty() {
            module = format!("{module}/{}", parts.remove(0));
        }
        let mut tree = examples.get(&module)?;
        for (i, part) in parts.iter().enumerate() {
            if let Some(sub) = tree.get("d").and_then(|d| d.get(*part)) {
                tree = sub;
            } else if tree.get("f").and_then(Value::as_array).is_some_and(|f| f.iter().any(|n| n == part)) {
                // A flow name ends the path: a part after it is not found, as upstream.
                return (i + 1 == parts.len())
                    .then(|| self.get_example_flow_path(&module, &parts.join("/")))
                    .flatten()
                    .map(ExampleEntry::Flow);
            } else {
                return None;
            }
        }
        let mut result: Vec<Value> = tree
            .get("d")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(d, _)| Value::String(d.clone()))
            .collect();
        for f in tree.get("f").and_then(Value::as_array).into_iter().flatten() {
            result.push(serde_json::json!({"fn": f}));
        }
        Some(ExampleEntry::Listing(result))
    }
}

/// An entry of the `examples` library.
#[derive(Debug, Clone, PartialEq)]
pub enum ExampleEntry {
    Listing(Vec<Value>),
    Flow(PathBuf),
}
