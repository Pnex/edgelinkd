//! Subflow modules: port of upstream `@node-red/registry/lib/subflow.js`.
//!
//! A subflow module is a node module whose node is a subflow, kept as JSON (no JavaScript). Its
//! type is `meta.type`, else `sf:<subflow id>`. The editor gets a generated node definition.

use serde_json::{Map, Value, json};

/// Upstream `getSubflowType`.
pub fn subflow_type(subflow: &Value) -> String {
    match subflow.get("meta").and_then(|m| m.get("type")).and_then(Value::as_str) {
        Some(t) if !t.is_empty() => t.to_owned(),
        _ => format!("sf:{}", subflow.get("id").and_then(Value::as_str).unwrap_or("undefined")),
    }
}

fn text_or<'a>(subflow: &'a Value, key: &str, default: &'a str) -> &'a str {
    subflow.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(default)
}

/// JavaScript `Number(value)` for the values of a `num` property.
fn js_number(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Number(n)) => Value::Number(n.clone()),
        Some(Value::String(s)) if s.trim().is_empty() => json!(0),
        Some(Value::String(s)) => {
            s.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64).map_or(Value::Null, |n| {
                n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9e15).map_or(Value::Number(n), |f| json!(f as i64))
            })
        }
        Some(Value::Bool(b)) => json!(*b as i64),
        None | Some(Value::Null) => json!(0),
        // `NaN` is `null` in JSON.
        _ => Value::Null,
    }
}

/// Upstream `generateSubflowConfig`: the editor HTML of the node of a subflow module.
pub fn generate_subflow_config(subflow: &Value) -> String {
    let subflow_type = subflow_type(subflow);
    let label = text_or(subflow, "name", &subflow_type).to_owned();
    let category = text_or(subflow, "category", "function");
    let color = text_or(subflow, "color", "#C0DEED");
    let count = |key: &str| subflow.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let icon = text_or(subflow, "icon", "arrow-in.svg");

    let mut defaults = Map::new();
    defaults.insert("name".to_owned(), json!({"value": ""}));
    let mut credentials = Map::new();
    for prop in subflow.get("env").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = prop.get("name").and_then(Value::as_str) else { continue };
        let ptype = prop.get("type").and_then(Value::as_str).unwrap_or_default();
        let value = prop.get("value");
        let truthy = |v: Option<&Value>| {
            v.filter(|v| !matches!(v, Value::Null | Value::Bool(false)) && *v != "" && *v != 0).cloned()
        };
        let default = match ptype {
            "cred" => json!(""),
            "str" => truthy(value).unwrap_or(json!("")),
            "bool" => match value {
                Some(Value::Bool(b)) => json!(b),
                v => json!(v == Some(&json!("true"))),
            },
            "num" => js_number(value),
            _ => json!({"type": ptype, "value": truthy(value).unwrap_or(json!(""))}),
        };
        let mut entry = Map::new();
        entry.insert("value".to_owned(), default);
        if let Some(ui) = prop.get("ui") {
            entry.insert("ui".to_owned(), ui.clone());
        }
        if ptype == "cred" {
            // Upstream sets `ui.type` on the `ui` of the property.
            let ui = entry.entry("ui").or_insert_with(|| json!({}));
            if let Some(ui) = ui.as_object_mut() {
                ui.insert("type".to_owned(), json!("cred"));
            }
            credentials.insert(name.to_owned(), json!({"type": "password"}));
        }
        defaults.insert(name.to_owned(), Value::Object(entry));
    }
    let defaults = Value::Object(defaults).to_string();
    let credentials = Value::Object(credentials).to_string();
    let node_help = match subflow.get("info").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        Some(info) => format!(r#"<script type="text/markdown" data-help-name="{subflow_type}">{info}</script>"#),
        None => String::new(),
    };
    let inputs = count("in");
    let outputs = count("out");
    format!(
        r#"<script type="text/javascript">
    RED.nodes.registerType("{subflow_type}",{{
        subflowModule: true,
        category: "{category}",
        color: "{color}",
        defaults: {defaults},
        credentials: {credentials},
        inputs:{inputs},
        outputs:{outputs},
        icon: "{icon}",
        paletteLabel: "{label}",
        label: function() {{
            return this.name||"{label}";
        }},
        labelStyle: function() {{
            return this.name?"node_label_italic":"";
        }},
        oneditprepare: function() {{
            RED.subflow.buildEditForm('subflow', this);
        }},
        oneditsave: function() {{
            var props = RED.subflow.exportSubflowInstanceEnv(this);
            var i=0,l=props.length;
            for (;i<l;i++) {{
                var prop = props[i];
                if (this._def.defaults[prop.name].ui && this._def.defaults[prop.name].ui.type === "cred") {{
                    this[prop.name] = "";
                    this.credentials[prop.name] = prop.value || "";
                    this.credentials['has_' + prop.name] = (this.credentials[prop.name] !== "");
                }} else {{
                    switch(prop.type) {{
                        case "str": case "conf-type": this[prop.name] = prop.value||""; break;
                        case "bool": this[prop.name] = (typeof prop.value === 'boolean')?prop.value:prop.value === "true" ; break;
                        case "num": this[prop.name] = (typeof prop.value === 'number')?prop.value:Number(prop.value); break;
                        default:
                            this[prop.name] = {{
                                type: prop.type,
                                value: prop.value||""
                            }}
                    }}
                }}
            }}
        }}
    }});
</script>
<script type="text/x-red" data-template-name="{subflow_type}">
    <div class="form-row">
        <label for="node-input-name" data-i18n="[append]editor:common.label.name"><i class="fa fa-tag"></i> </label>
        <input type="text" id="node-input-name" data-i18n="[placeholder]editor:common.label.name">
    </div>
    <div id="subflow-input-ui"></div>
</script>
{node_help}
"#
    )
}

/// Upstream `subflow.register(id, subflow)`: `{"subflow", "type", "config"}`.
pub fn register(subflow: &Value) -> Value {
    json!({"subflow": subflow, "type": subflow_type(subflow), "config": generate_subflow_config(subflow)})
}

/// The type of an instance property for the subflow env, as upstream (`typeof` of the value).
fn instance_env(prop: &Value, node: &Value) -> Option<Value> {
    let name = prop.get("name")?.as_str()?;
    if prop.get("type").and_then(Value::as_str) == Some("cred") {
        let value = node.get("credentials").and_then(|c| c.get(name)).or_else(|| node.get(name));
        return Some(json!({"name": name, "type": "cred", "value": value.cloned().unwrap_or(json!(""))}));
    }
    // A `conf-types` property `${NAME}` is the setting `NAME` of the flow of the instance: the env
    // loader resolves a `conf-type` entry (`RedEnvStoreBuilder::load_json`).
    let conf_types = prop.pointer("/ui/type").and_then(Value::as_str) == Some("conf-types");
    if let Some(Value::String(s)) = node.get(name)
        && conf_types
        && crate::runtime::red_env::is_setting_ref(s)
    {
        return Some(json!({"name": name, "type": "conf-type", "value": s}));
    }
    let (ptype, value) = match node.get(name)? {
        Value::String(s) => ("str".to_owned(), json!(s)),
        Value::Number(n) => ("num".to_owned(), json!(n)),
        Value::Bool(b) => ("bool".to_owned(), json!(b.to_string())),
        Value::Object(o) => (o.get("type")?.as_str()?.to_owned(), o.get("value").cloned().unwrap_or(Value::Null)),
        _ => return None,
    };
    Some(json!({"name": name, "type": ptype, "value": value}))
}

/// Upstream `createNode` for the type of a subflow module: each node whose type `lookup` knows
/// becomes an instance (`subflow:<id>`) of the subflow of the module, with an env from its
/// properties. The subflow and its nodes are added to `flows` once. The flows of the storage do
/// not change: only the engine sees the result.
pub fn expand_modules(flows: &mut Value, lookup: &dyn Fn(&str) -> Option<Value>) {
    let Some(nodes) = flows.as_array_mut() else { return };
    let mut ids: std::collections::HashSet<String> =
        nodes.iter().filter_map(|n| n.get("id").and_then(Value::as_str).map(str::to_owned)).collect();
    let mut extra = Vec::new();
    for node in nodes.iter_mut() {
        let Some(type_name) = node.get("type").and_then(Value::as_str) else { continue };
        if matches!(type_name, "tab" | "subflow" | "group") || type_name.starts_with("subflow:") {
            continue;
        }
        let Some(subflow) = lookup(type_name) else { continue };
        let Some(id) = subflow.get("id").and_then(Value::as_str).map(str::to_owned) else { continue };
        if ids.insert(id.clone()) {
            let mut definition = subflow.clone();
            if let Some(map) = definition.as_object_mut() {
                map.remove("flow");
                map.insert("type".to_owned(), json!("subflow"));
            }
            extra.push(definition);
            for n in subflow.get("flow").and_then(Value::as_array).into_iter().flatten() {
                let mut n = n.clone();
                if n.get("z").is_none() && !matches!(n.get("type").and_then(Value::as_str), Some("subflow")) {
                    n["z"] = json!(id);
                }
                if let Some(nid) = n.get("id").and_then(Value::as_str) {
                    ids.insert(nid.to_owned());
                }
                extra.push(n);
            }
        }
        let env: Vec<Value> = subflow
            .get("env")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|p| instance_env(p, node))
            .collect();
        node["type"] = json!(format!("subflow:{id}"));
        node["env"] = Value::Array(env);
    }
    nodes.extend(extra);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_types_property_reads_the_setting_of_the_flow() {
        let prop = json!({"name": "BROKER", "type": "str", "ui": {"type": "conf-types"}});
        let env = instance_env(&prop, &json!({"BROKER": "${PARENT}"})).unwrap();
        assert_eq!(env, json!({"name": "BROKER", "type": "conf-type", "value": "${PARENT}"}));
        let env = instance_env(&prop, &json!({"BROKER": "b1"})).unwrap();
        assert_eq!(env, json!({"name": "BROKER", "type": "str", "value": "b1"}));
    }
}
