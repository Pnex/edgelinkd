//! The `test` context store provider, for the Python test suite only.
//!
//! It stands in for the sinon stub stores of Node-RED's `context/index_spec.js`: it keeps its
//! data in a memory store and records each call, which `take_recorded_calls` returns. Options:
//! `fail_create` (a message: the factory fails), `get_errors` and `set_errors` (one entry for
//! each call in order: a message makes that call fail, `null` lets it pass).

use std::sync::Mutex;

use super::propex::PropexSegment;
use async_trait::async_trait;

use super::memory::MemoryContextStore;
use super::{ContextStore, ContextStoreOptions, ElementId, PnexFlowError, ProviderMetadata, Variant};
use crate::Result;

inventory::submit! {
    ProviderMetadata { type_: "test", factory: RecordingContextStore::build }
}

/// `(store name, method, arguments)` of each call to a `test` store, in order.
static CALLS: Mutex<Vec<(String, String, serde_json::Value)>> = Mutex::new(Vec::new());

/// Take the calls recorded since the last call.
pub fn take_recorded_calls() -> Vec<(String, String, serde_json::Value)> {
    std::mem::take(&mut *CALLS.lock().expect("calls lock"))
}

struct RecordingContextStore {
    name: String,
    inner: MemoryContextStore,
    get_errors: Mutex<Vec<Option<String>>>,
    set_errors: Mutex<Vec<Option<String>>>,
}

fn errors(options: Option<&ContextStoreOptions>, key: &str) -> Result<Vec<Option<String>>> {
    match options.and_then(|o| o.options.get(key)) {
        Some(value) => Ok(value.clone().try_deserialize()?),
        None => Ok(Vec::new()),
    }
}

fn path_text(path: &[PropexSegment]) -> String {
    let parts: Vec<String> = path
        .iter()
        .map(|seg| match seg {
            PropexSegment::Property(p) => p.to_string(),
            other => other.to_string(),
        })
        .collect();
    parts.join(".")
}

impl RecordingContextStore {
    fn build(name: String, options: Option<&ContextStoreOptions>) -> Result<Box<dyn ContextStore>> {
        if let Some(message) = options.and_then(|o| o.options.get("fail_create")) {
            return Err(PnexFlowError::Configuration).map_err(|e| anyhow::anyhow!(e).context(message.to_string()));
        }
        Ok(Box::new(Self {
            inner: MemoryContextStore::create(name.clone()),
            get_errors: Mutex::new(errors(options, "get_errors")?),
            set_errors: Mutex::new(errors(options, "set_errors")?),
            name,
        }))
    }

    fn record(&self, method: &str, args: serde_json::Value) {
        CALLS.lock().expect("calls lock").push((self.name.clone(), method.to_owned(), args));
    }

    fn next_error(errors: &Mutex<Vec<Option<String>>>) -> Result<()> {
        let mut errors = errors.lock().expect("errors lock");
        match if errors.is_empty() { None } else { errors.remove(0) } {
            Some(message) => Err(PnexFlowError::InvalidOperation(message).into()),
            None => Ok(()),
        }
    }
}

#[async_trait]
impl ContextStore for RecordingContextStore {
    async fn name(&self) -> &str {
        &self.name
    }

    async fn open(&self) -> Result<()> {
        self.record("open", serde_json::json!([]));
        Ok(())
    }

    async fn close(&self) -> Result<()> {
        self.record("close", serde_json::json!([]));
        Ok(())
    }

    async fn get_one(&self, scope: &str, path: &[PropexSegment]) -> Result<Variant> {
        self.record("get", serde_json::json!([scope, path_text(path)]));
        Self::next_error(&self.get_errors)?;
        self.inner.get_one(scope, path).await
    }

    async fn get_many(&self, scope: &str, keys: &[&str]) -> Result<Vec<Variant>> {
        self.record("get", serde_json::json!([scope, keys]));
        Self::next_error(&self.get_errors)?;
        self.inner.get_many(scope, keys).await
    }

    async fn get_keys(&self, scope: &str) -> Result<Vec<String>> {
        self.record("keys", serde_json::json!([scope]));
        self.inner.get_keys(scope).await
    }

    async fn set_one(&self, scope: &str, path: &[PropexSegment], value: Variant) -> Result<()> {
        self.record("set", serde_json::json!([scope, path_text(path), serde_json::to_value(&value)?]));
        Self::next_error(&self.set_errors)?;
        self.inner.set_one(scope, path, value).await
    }

    async fn set_many(&self, scope: &str, pairs: Vec<(String, Variant)>) -> Result<()> {
        self.record("set", serde_json::json!([scope, serde_json::to_value(&pairs)?]));
        Self::next_error(&self.set_errors)?;
        self.inner.set_many(scope, pairs).await
    }

    async fn remove_one(&self, scope: &str, path: &[PropexSegment]) -> Result<Variant> {
        self.record("set", serde_json::json!([scope, path_text(path), null]));
        Self::next_error(&self.set_errors)?;
        self.inner.remove_one(scope, path).await
    }

    async fn delete(&self, scope: &str) -> Result<()> {
        self.record("delete", serde_json::json!([scope]));
        self.inner.delete(scope).await
    }

    async fn clean(&self, active_nodes: &[ElementId]) -> Result<()> {
        let active: Vec<String> = active_nodes.iter().map(ElementId::to_string).collect();
        self.record("clean", serde_json::json!([active]));
        self.inner.clean(active_nodes).await
    }
}
