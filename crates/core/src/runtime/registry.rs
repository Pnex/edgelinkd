use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use crate::runtime::nodes::*;

inventory::collect!(MetaNode);

pub trait Registry: 'static + Send + Sync {
    /// All the node types, enabled or not.
    fn all(&self) -> &HashMap<&'static str, &'static MetaNode>;

    /// A node type of an enabled node set (upstream `typeRegistry.get`).
    fn get(&self, type_name: &str) -> Option<&'static MetaNode>;

    /// Whether the node set `<module>/<set>` (`MetaNode::red_id`) is enabled.
    fn is_set_enabled(&self, _id: &str) -> bool {
        true
    }

    /// Enable or disable the node set `<module>/<set>` (upstream `enableNodeSet` and
    /// `disableNodeSet`). The types of a disabled set are missing types for a deploy.
    fn set_set_enabled(&self, id: &str, _enabled: bool) -> crate::Result<()> {
        Err(crate::PnexFlowError::NotSupported(format!("this registry cannot enable or disable `{id}`")).into())
    }
}

/// The file of the node set states in the user directory (upstream `.config.nodes.json`).
pub const NODE_STATES_FILE: &str = ".config.nodes.json";

impl RegistryHandle {
    /// The node sets (`<module>/<set>`) with their types, in a stable order.
    pub fn node_sets(&self) -> Vec<(&'static str, Vec<&'static MetaNode>)> {
        let mut sets: Vec<(&'static str, Vec<&'static MetaNode>)> = Vec::new();
        let mut metas: Vec<&'static MetaNode> = self.all().values().copied().collect();
        metas.sort_by_key(|m| (m.module, m.red_id, m.type_));
        for meta in metas {
            match sets.iter_mut().find(|(id, _)| *id == meta.red_id) {
                Some((_, list)) => list.push(meta),
                None => sets.push((meta.red_id, vec![meta])),
            }
        }
        sets
    }

    /// Apply the node set states of a `.config.nodes.json` file: a set with `enabled: false` is
    /// disabled. A missing file changes nothing.
    pub fn load_node_states(&self, path: &std::path::Path) -> crate::Result<()> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let states: serde_json::Value = serde_json::from_str(&text)?;
        for (module, info) in states.as_object().into_iter().flatten() {
            for (set, node) in info.get("nodes").and_then(serde_json::Value::as_object).into_iter().flatten() {
                let id = format!("{module}/{set}");
                let enabled = node.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(true);
                if self.all().values().any(|m| m.red_id == id) {
                    self.set_set_enabled(&id, enabled)?;
                }
            }
        }
        Ok(())
    }

    /// The modules of a `.config.nodes.json` file with an enabled node set that this registry
    /// does not have (upstream `getNodeList` with `n.module && n.enabled && !n.loaded`): the
    /// module, its version and its types.
    pub fn missing_modules(&self, path: &std::path::Path) -> crate::Result<Vec<(String, String, Vec<String>)>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let states: serde_json::Value = serde_json::from_str(&text)?;
        let mut missing = Vec::new();
        for (module, info) in states.as_object().into_iter().flatten() {
            let mut types = Vec::new();
            for (set, node) in info.get("nodes").and_then(serde_json::Value::as_object).into_iter().flatten() {
                let id = format!("{module}/{set}");
                let enabled = node.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(true);
                if enabled && !self.all().values().any(|m| m.red_id == id) {
                    types.extend(
                        node.get("types")
                            .and_then(serde_json::Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_owned),
                    );
                }
            }
            if !types.is_empty() {
                let version = info.get("pending_version").or(info.get("version")).and_then(serde_json::Value::as_str);
                missing.push((module.clone(), version.unwrap_or("undefined").to_owned(), types));
            }
        }
        Ok(missing)
    }

    /// Write the node set states to a `.config.nodes.json` file (upstream `saveNodeList`).
    pub fn save_node_states(&self, path: &std::path::Path) -> crate::Result<()> {
        let mut modules = serde_json::Map::new();
        for (id, metas) in self.node_sets() {
            let meta = metas[0];
            let module = modules.entry(meta.module.to_owned()).or_insert_with(|| {
                serde_json::json!({"name": meta.module, "version": meta.version, "local": meta.local, "user": meta.user, "nodes": {}})
            });
            module["nodes"][meta.red_name] = serde_json::json!({
                "name": meta.red_name,
                "types": metas.iter().map(|m| m.type_).collect::<Vec<_>>(),
                "enabled": self.is_set_enabled(id),
                "local": meta.local,
                "user": meta.user,
                "module": meta.module,
            });
        }
        let text = serde_json::to_string_pretty(&serde_json::Value::Object(modules))?;
        crate::utils::write_file_atomic(path, text.as_bytes())?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct RegistryHandle(Arc<dyn Registry>);

impl Deref for RegistryHandle {
    type Target = Arc<dyn Registry>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Debug, Clone)]
struct RegistryImpl {
    meta_nodes: Arc<HashMap<&'static str, &'static MetaNode>>,
    /// The disabled node sets (`<module>/<set>`).
    disabled: Arc<std::sync::RwLock<std::collections::HashSet<String>>>,
}

#[derive(Debug)]
pub struct RegistryBuilder {
    meta_nodes: HashMap<&'static str, &'static MetaNode>,
}

impl Default for RegistryBuilder {
    fn default() -> Self {
        Self::new().with_builtins()
    }
}

impl RegistryBuilder {
    pub fn new() -> Self {
        Self { meta_nodes: HashMap::new() }
    }

    pub fn register(mut self, meta_node: &'static MetaNode) -> Self {
        self.meta_nodes.insert(meta_node.type_, meta_node);
        self
    }

    pub fn with_builtins(mut self) -> Self {
        for meta in inventory::iter::<MetaNode> {
            log::debug!("[REGISTRY] Available built-in Node: '{}'", meta.type_);
            self.meta_nodes.insert(meta.type_, meta);
        }
        self
    }

    pub fn build(self) -> crate::Result<RegistryHandle> {
        if self.meta_nodes.is_empty() {
            log::warn!("There are no meta node in the Registry!");
        }

        let result = RegistryHandle(Arc::new(RegistryImpl {
            meta_nodes: Arc::new(self.meta_nodes),
            disabled: Default::default(),
        }));
        Ok(result)
    }
}

impl RegistryImpl {}

impl Registry for RegistryImpl {
    fn all(&self) -> &HashMap<&'static str, &'static MetaNode> {
        &self.meta_nodes
    }

    fn get(&self, type_name: &str) -> Option<&'static MetaNode> {
        self.meta_nodes.get(type_name).copied().filter(|m| self.is_set_enabled(m.red_id))
    }

    fn is_set_enabled(&self, id: &str) -> bool {
        !self.disabled.read().expect("registry lock").contains(id)
    }

    fn set_set_enabled(&self, id: &str, enabled: bool) -> crate::Result<()> {
        if !self.meta_nodes.values().any(|m| m.red_id == id) {
            return Err(crate::runtime::flows_module::FlowsError {
                code: "unexpected_error",
                message: format!("Unrecognised id: {id}"),
            }
            .into());
        }
        let mut disabled = self.disabled.write().expect("registry lock");
        if enabled {
            disabled.remove(id);
        } else {
            disabled.insert(id.to_owned());
        }
        Ok(())
    }
}

impl std::fmt::Debug for dyn Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry").field("meta_nodes", self.all()).finish()
    }
}
