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
