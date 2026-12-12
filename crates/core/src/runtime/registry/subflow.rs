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
