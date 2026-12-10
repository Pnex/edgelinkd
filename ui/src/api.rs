//! Client of the PNeX Flow Admin API. The API follows the Node-RED Admin API
//! contract (https://nodered.org/docs/api/admin/), so the UI codes against it.
//! Same origin: the binary serves the UI and the API on one address.

use serde::Deserialize;
use serde_json::Value;

/// Node-RED API version 2: `GET /flows` answers `{ rev, flows }`.
const API_VERSION: (&str, &str) = ("Node-RED-API-Version", "v2");

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Flows {
    pub rev: String,
    pub flows: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct FlowsState {
    pub state: String,
}

/// One node set of `GET /nodes`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct NodeSet {
    pub id: String,
    #[serde(default)]
    pub module: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
}

fn enabled_default() -> bool {
    true
}

/// A flow tab or a subflow of `flows.json`, with its node count.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowSummary {
    pub id: String,
    pub name: String,
    pub subflow: bool,
    pub disabled: bool,
    pub nodes: usize,
}

/// URL of a path of the runtime, from the page origin. The UI is under
/// `/app`, the API at the root.
fn url(path: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let origin = web_sys::window().and_then(|w| w.location().origin().ok()).unwrap_or_default();
        format!("{origin}{path}")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        format!("http://127.0.0.1:1888{path}")
    }
}

async fn get<T: for<'de> Deserialize<'de>>(path: &str) -> Result<T, String> {
    let response = reqwest::Client::new()
        .get(url(path))
        .header(API_VERSION.0, API_VERSION.1)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    response.json::<T>().await.map_err(|e| e.to_string())
}

pub async fn flows() -> Result<Flows, String> {
    get("/flows").await
}

pub async fn flows_state() -> Result<FlowsState, String> {
    get("/flows/state").await
}

pub async fn nodes() -> Result<Vec<NodeSet>, String> {
    get("/nodes").await
}

/// Tabs and subflows in file order, each with the count of nodes it holds
/// (`z` = its id). Configuration nodes (no `z`) are counted apart.
pub fn summarize(flows: &[Value]) -> (Vec<FlowSummary>, usize) {
    let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let mut out: Vec<FlowSummary> = flows
        .iter()
        .filter_map(|v| {
            let subflow = match v.get("type").and_then(Value::as_str)? {
                "tab" => false,
                "subflow" => true,
                _ => return None,
            };
            let id = str_of(v, "id");
            let label = if subflow { str_of(v, "name") } else { str_of(v, "label") };
            Some(FlowSummary {
                name: if label.is_empty() { id.clone() } else { label },
                id,
                subflow,
                disabled: v.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                nodes: 0,
            })
        })
        .collect();
    let mut config = 0;
    for v in flows {
        match v.get("type").and_then(Value::as_str) {
            Some("tab" | "subflow") | None => continue,
            _ => {}
        }
        match v.get("z").and_then(Value::as_str).filter(|z| !z.is_empty()) {
            Some(z) => {
                if let Some(f) = out.iter_mut().find(|f| f.id == z) {
                    f.nodes += 1;
                }
            }
            None => config += 1,
        }
    }
    (out, config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summarizes_tabs_subflows_and_config_nodes() {
        let flows = json!([
            {"id": "t1", "type": "tab", "label": "Main"},
            {"id": "s1", "type": "subflow", "name": "Filter"},
            {"id": "t2", "type": "tab", "label": "", "disabled": true},
            {"id": "n1", "type": "inject", "z": "t1"},
            {"id": "n2", "type": "debug", "z": "t1"},
            {"id": "n3", "type": "change", "z": "s1"},
            {"id": "b1", "type": "mqtt-broker"}
        ]);
        let (tabs, config) = summarize(flows.as_array().unwrap());
        assert_eq!(config, 1);
        assert_eq!(tabs.len(), 3);
        assert_eq!((tabs[0].name.as_str(), tabs[0].nodes, tabs[0].subflow), ("Main", 2, false));
        assert_eq!((tabs[1].name.as_str(), tabs[1].nodes, tabs[1].subflow), ("Filter", 1, true));
        assert_eq!((tabs[2].name.as_str(), tabs[2].disabled), ("t2", true));
    }

    #[test]
    fn node_set_defaults_to_enabled() {
        let set: NodeSet = serde_json::from_value(json!({"id": "m/s", "types": ["inject"]})).unwrap();
        assert!(set.enabled);
    }
}
