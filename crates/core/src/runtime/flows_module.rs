//! The flows module of the runtime (upstream `runtime/lib/flows/index.js`): it loads the flows from
//! a storage, saves the deployed flows and their credentials, and owns the engine that runs them.

use std::sync::Arc;

use serde_json::Value;

use crate::runtime::credentials::{Credentials, RuntimeSettings};
use crate::runtime::engine::{DeploymentType, Engine};
use crate::runtime::model::ElementId;
use crate::runtime::registry::RegistryHandle;
use crate::*;

/// What a storage gives for the flows (upstream `storage.getFlows`).
#[derive(Debug, Clone, Default)]
pub struct StoredFlows {
    pub flows: Value,
    pub credentials: Value,
    pub rev: Option<String>,
}

/// The flows storage (upstream `storage.getFlows` and `storage.saveFlows`).
#[async_trait::async_trait]
pub trait FlowStorage: Send + Sync {
    async fn get_flows(&self) -> crate::Result<StoredFlows>;

    /// Save the flows, and the credentials when they changed. Returns the revision, if the storage
    /// makes one.
    async fn save_flows(&self, flows: &Value, credentials: Option<&Value>) -> crate::Result<Option<String>>;
}

/// The flows that the module runs (upstream `getFlows()`): without credentials.
#[derive(Debug, Clone)]
pub struct ActiveFlows {
    pub flows: Vec<Value>,
    pub rev: String,
}

/// An error with an upstream error code (`type_in_use`, `credentials_load_failed`, ...).
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct FlowsError {
    pub code: &'static str,
    pub message: String,
}

pub struct FlowsModule {
    storage: Arc<dyn FlowStorage>,
    registry: RegistryHandle,
    settings: Option<config::Config>,
    engine: tokio::sync::Mutex<Option<Engine>>,
    active: std::sync::Mutex<Option<ActiveFlows>>,
    started: std::sync::atomic::AtomicBool,
}

impl FlowsModule {
    pub fn new(storage: Arc<dyn FlowStorage>, registry: RegistryHandle, settings: Option<config::Config>) -> Self {
        Self {
            storage,
            registry,
            settings,
            engine: Default::default(),
            active: Default::default(),
            started: Default::default(),
        }
    }

    /// The engine that runs the flows, once the module has flows.
    pub async fn engine(&self) -> Option<Engine> {
        self.engine.lock().await.clone()
    }

    /// Upstream `getFlows()`.
    pub fn get_flows(&self) -> Option<ActiveFlows> {
        self.active.lock().expect("active flows lock").clone()
    }

    /// Upstream `load(forceStart)`: read the flows and credentials of the storage, and start them
    /// when the flows run or `force_start` is set. A storage load does not save the flows.
    pub async fn load(&self, force_start: bool) -> crate::Result<String> {
        let stored = self.storage.get_flows().await?;
        let mut engine = self.engine.lock().await;
        if let Some(old) = engine.take() {
            old.stop().await?;
        }
        let flows = stored.flows.as_array().cloned().unwrap_or_default();
        let new_engine = Engine::with_json_and_credentials(
            &self.registry,
            Value::Array(flows.clone()),
            stored.credentials,
            self.settings.clone(),
        )?;
        let rev = match stored.rev {
            Some(rev) => rev,
            None => new_engine.flows_rev().await,
        };
        *engine = Some(new_engine.clone());
        drop(engine);
        *self.active.lock().expect("active flows lock") = Some(ActiveFlows { flows, rev: rev.clone() });
        if force_start || self.is_started() {
            self.start_engine(&new_engine).await?;
        }
        Ok(rev)
    }

    /// Upstream `setFlows(config, credentials, type)`: save the flows and their credentials, then
    /// deploy them if the flows run. `credentials` is a full set of credentials by node id, or an
    /// encrypted set (`$`). Returns the revision.
    pub async fn set_flows(
        &self,
        config: Vec<Value>,
        credentials: Option<Value>,
        deployment_type: DeploymentType,
    ) -> crate::Result<String> {
        let mut config = config;
        let encrypted = credentials.as_ref().filter(|c| c.get("$").is_some()).cloned();
        if let Some(encrypted) = &encrypted {
            // Upstream `credentials.load`: a set that does not decrypt fails the deploy.
            let mut check = Credentials::new(Arc::new(RuntimeSettings::from_config(self.settings.as_ref())));
            check.load(encrypted.clone()).map_err(|e| FlowsError { code: e.code(), message: e.to_string() })?;
        } else if let Some(Value::Object(by_id)) = &credentials {
            // A full set replaces the credentials of the flows.
            for node in config.iter_mut().filter_map(Value::as_object_mut) {
                node.shift_remove("credentials");
                let id = node.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
                if let Some(creds) = by_id.get(&id) {
                    node.insert("credentials".into(), creds.clone());
                }
            }
        }

        let mut engine_lock = self.engine.lock().await;
        let engine = match engine_lock.as_ref() {
            Some(engine) => {
                if let Some(encrypted) = encrypted {
                    engine.load_credentials(encrypted)?;
                }
                engine.clone()
            }
            None => {
                let engine = Engine::with_json_and_credentials(
                    &self.registry,
                    Value::Array(vec![]),
                    encrypted.unwrap_or(Value::Object(Default::default())),
                    self.settings.clone(),
                )?;
                *engine_lock = Some(engine.clone());
                engine
            }
        };
        drop(engine_lock);

        let mut stripped = Value::Array(config.clone());
        crate::runtime::credentials::strip_credentials(&mut stripped);
        if self.is_started() {
            engine.deploy_flows(Value::Array(config), &self.registry, None, deployment_type).await?;
        } else {
            engine.replace_flows(Value::Array(config), &self.registry).await?;
        }
        let credentials = engine.export_credentials_if_dirty()?;
        let rev = match self.storage.save_flows(&stripped, credentials.as_ref()).await? {
            Some(rev) => rev,
            None => engine.flows_rev().await,
        };
        let flows = stripped.as_array().cloned().unwrap_or_default();
        *self.active.lock().expect("active flows lock") = Some(ActiveFlows { flows, rev: rev.clone() });
        Ok(rev)
    }

    fn is_started(&self) -> bool {
        self.started.load(std::sync::atomic::Ordering::Relaxed)
    }

    async fn start_engine(&self, engine: &Engine) -> crate::Result<()> {
        self.started.store(true, std::sync::atomic::Ordering::Relaxed);
        engine.start().await
    }

    /// Upstream `startFlows()`.
    pub async fn start_flows(&self) -> crate::Result<()> {
        let engine = self.engine().await.ok_or_else(|| PnexFlowError::invalid_operation("no flows loaded"))?;
        self.start_engine(&engine).await
    }

    /// Upstream `stopFlows()`.
    pub async fn stop_flows(&self) -> crate::Result<()> {
        self.started.store(false, std::sync::atomic::Ordering::Relaxed);
        match self.engine().await {
            Some(engine) => engine.stop().await,
            None => Ok(()),
        }
    }

    /// Upstream `eachNode(cb)`: each node of the flows, the tabs and subflows too.
    pub fn each_node(&self, mut cb: impl FnMut(&Value)) {
        for node in self.get_flows().map(|a| a.flows).unwrap_or_default().iter() {
            cb(node);
        }
    }

    /// Upstream `checkTypeInUse(id)`: fail with `type_in_use` when the flows use a node type of the
    /// node set `id` (`<module>/<set>`, as the registry gives it).
    pub fn check_type_in_use(&self, id: &str) -> crate::Result<()> {
        let types: Vec<&str> =
            self.registry.all().values().filter(|meta| meta.red_id == id).map(|meta| meta.type_).collect();
        if types.is_empty() {
            return Err(FlowsError { code: "unrecognised_id", message: format!("Unrecognised id: {id}") }.into());
        }
        let flows = self.get_flows().map(|a| a.flows).unwrap_or_default();
        let in_use: Vec<&str> = types
            .into_iter()
            .filter(|t| flows.iter().any(|n| n.get("type").and_then(Value::as_str) == Some(t)))
            .collect();
        if in_use.is_empty() {
            Ok(())
        } else {
            Err(FlowsError { code: "type_in_use", message: format!("Type in use: {}", in_use.join(", ")) }.into())
        }
    }

    /// Upstream `addFlow(flow)`: add a tab with the nodes of `flow` (`label`, `info`, `disabled`,
    /// `env`, `nodes`, `configs`), deploy it as a `flows` deploy, and return the id of the tab.
    pub async fn add_flow(&self, flow: &Value) -> crate::Result<String> {
        let nodes = flow
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(|| FlowsError { code: "invalid_request", message: "missing nodes property".to_owned() })?;
        let id = ElementId::new().to_string();
        let mut tab = serde_json::json!({ "type": "tab", "label": flow.get("label"), "id": id });
        for key in ["info", "disabled", "env"] {
            if let Some(value) = flow.get(key) {
                tab[key] = value.clone();
            }
        }
        let mut config = self.get_flows().map(|a| a.flows).unwrap_or_default();
        let known = |node: &Value| config.iter().any(|n| n.get("id").is_some() && n.get("id") == node.get("id"));
        let mut added = vec![tab];
        let configs = flow.get("configs").and_then(Value::as_array).cloned().unwrap_or_default();
        for node in nodes.iter().chain(configs.iter()) {
            if known(node) {
                return Err(FlowsError { code: "invalid_request", message: "duplicate id".to_owned() }.into());
            }
            let node_type = node.get("type").and_then(Value::as_str).unwrap_or_default();
            if node_type == "tab" || node_type == "subflow" {
                return Err(
                    FlowsError { code: "invalid_request", message: format!("invalid node type: {node_type}") }.into()
                );
            }
            let mut node = node.clone();
            node["z"] = Value::String(id.clone());
            added.push(node);
        }
        config.extend(added);
        self.set_flows(config, None, DeploymentType::Flows).await?;
        Ok(id)
    }
}
