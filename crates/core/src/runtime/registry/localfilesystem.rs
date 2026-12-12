//! The node files of the runtime: the part of upstream `@node-red/registry/lib/localfilesystem.js`
//! that has a meaning for linked nodes.
//!
//! Upstream scans directories and `node_modules` for the JavaScript files of the nodes. PNeX Flow
//! links its nodes at build time (D5): the modules come from the `#[flow_node]` registrations.
//! The icons of the user directory (`<userDir>/lib/icons`) belong to the `node-red` module, as
//! upstream.

use std::path::Path;

use serde_json::{Map, Value, json};

use super::type_registry::scan_icon_dir;
use crate::runtime::nodes::MetaNode;

/// The icons of `<userDir>/lib/icons`: `{"path", "icons"}`, or `None` without an icon.
pub fn user_icons(user_dir: &Path) -> Option<Value> {
    let dir = user_dir.join("lib").join("icons");
    let icons = scan_icon_dir(&dir);
    (!icons.is_empty()).then(|| json!({"path": dir.to_string_lossy(), "icons": icons}))
}

/// The modules of `metas`, as upstream `getNodeFiles` gives them: `{name, version, local, user,
/// nodes: {<set>: {id, module, name, types, local, user}}}`. The `node-red` module comes first.
pub fn modules_of(metas: &[&'static MetaNode]) -> Map<String, Value> {
    let mut metas = metas.to_vec();
    metas.sort_by_key(|m| (m.module != "node-red", m.module, m.red_id, m.type_));
    let mut modules = Map::new();
    for meta in metas {
        let module = modules.entry(meta.module.to_owned()).or_insert_with(|| {
            json!({"name": meta.module, "version": meta.version, "local": meta.local, "user": meta.user, "nodes": {}})
        });
        let set =
            module["nodes"].as_object_mut().expect("nodes").entry(meta.red_name.to_owned()).or_insert_with(|| {
                json!({"id": meta.red_id, "module": meta.module, "name": meta.red_name, "types": [],
                   "local": meta.local, "user": meta.user})
            });
        set["types"].as_array_mut().expect("types").push(json!(meta.type_));
    }
    modules
}

/// Upstream `getNodeFiles`: the linked modules, with the icons of the user directory in the
/// `node-red` module.
pub fn get_node_files(user_dir: Option<&Path>) -> Map<String, Value> {
    let metas: Vec<&'static MetaNode> = super::builtins().collect();
    let mut modules = modules_of(&metas);
    if let Some(icons) = user_dir.and_then(user_icons) {
        let core = modules.entry("node-red".to_owned()).or_insert_with(|| json!({"name": "node-red", "nodes": {}}));
        core["icons"] = json!([icons]);
    }
    modules
}

/// A subflow module of a `node_modules` directory: a package whose `node-red.nodes` are JSON files.
#[derive(Debug, Clone, PartialEq)]
pub struct SubflowModuleFile {
    pub module: String,
    pub version: String,
    /// The node set: the key in `node-red.nodes`.
    pub set: String,
    /// The subflow of the JSON file.
    pub subflow: Value,
}

/// The packages of a `node_modules` directory, and of its `@scope` directories.
fn packages(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut list = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for entry in entries {
        let name = entry.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.starts_with('@') {
            list.extend(packages(&entry).into_iter().filter(|p| p.join("package.json").is_file()));
        } else if entry.join("package.json").is_file() {
            list.push(entry);
        }
    }
    list
}

/// The subflow modules of a `node_modules` directory (upstream `getModuleFiles` for a node file
/// that ends with `.json`). A Node-RED package with a JavaScript node needs Node.js: it is not
/// loaded, and the log says it. A package that is not a Node-RED package is ignored.
pub fn scan_subflow_modules(node_modules: &Path) -> Vec<SubflowModuleFile> {
    let mut result = Vec::new();
    for dir in packages(node_modules) {
        let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else { continue };
        let Ok(package) = serde_json::from_str::<Value>(&text) else { continue };
        let Some(nodes) = package.get("node-red").and_then(|n| n.get("nodes")).and_then(Value::as_object) else {
            continue;
        };
        let module = package.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        let version = package.get("version").and_then(Value::as_str).unwrap_or_default().to_owned();
        if nodes.values().any(|f| !f.as_str().is_some_and(|f| f.ends_with(".json"))) {
            crate::runtime::red_log::warn(format!(
                "[{module}] not loaded: its nodes are JavaScript, which needs Node.js (only subflow modules load)"
            ));
            continue;
        }
        for (set, file) in nodes {
            let path = dir.join(file.as_str().unwrap_or_default());
            match std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
            {
                Ok(subflow) => result.push(SubflowModuleFile {
                    module: module.clone(),
                    version: version.clone(),
                    set: set.clone(),
                    subflow,
                }),
                Err(e) => crate::runtime::red_log::warn(format!("[{module}] {}: {e}", path.display())),
            }
        }
    }
    result
}
