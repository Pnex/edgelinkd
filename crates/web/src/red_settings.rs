//! The Node-RED settings of the admin and editor API (upstream `settings.js`), read from the
//! `[web]` table of the PNeX Flow configuration with the Node-RED property names
//! (`httpAdminRoot`, `disableEditor`, `editorTheme`, `diagnostics`, `runtimeState`, ...).

use serde_json::{Map, Value};

/// The settings of the admin API, as the `[web]` table gives them.
#[derive(Debug, Clone, Default)]
pub struct RedSettings(pub Value);

impl RedSettings {
    /// The `[web]` table of the configuration, or no settings. `adminAuth`, `httpNodeAuth` and
    /// `https` are refused: the server has no authentication and no TLS, and an ignored setting
    /// would leave it open (D8).
    pub fn from_config(cfg: &config::Config) -> pnex_flow_core::Result<Self> {
        let settings = match cfg.get::<Value>("web") {
            Ok(value @ Value::Object(_)) => Self(value),
            Ok(_) | Err(config::ConfigError::NotFound(_)) => Self(Value::Object(Map::new())),
            Err(e) => return Err(e.into()),
        };
        for key in ["adminAuth", "httpNodeAuth", "https"] {
            if settings.get(key).is_some() {
                return Err(pnex_flow_core::PnexFlowError::NotSupported(format!(
                    "`web.{key}`: the web server of PNeX Flow has no authentication and no TLS"
                ))
                .into());
            }
        }
        Ok(settings)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    fn flag(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Upstream `httpAdminRoot`: `None` when it is `false` (no admin API), else the root with a
    /// leading and a trailing `/` (upstream `formatRoot`).
    pub fn admin_root(&self) -> Option<String> {
        match self.get("httpAdminRoot") {
            Some(Value::Bool(false)) => None,
            Some(Value::String(root)) => Some(format_root(root)),
            _ => Some("/".to_owned()),
        }
    }

    /// Upstream `httpNodeRoot`, formatted.
    pub fn node_root(&self) -> String {
        self.get("httpNodeRoot").and_then(Value::as_str).map(format_root).unwrap_or_else(|| "/".to_owned())
    }

    pub fn disable_editor(&self) -> bool {
        self.flag("disableEditor")
    }

    /// `diagnostics.enabled`: on unless it is `false`.
    pub fn diagnostics_enabled(&self) -> bool {
        self.get("diagnostics").and_then(|d| d.get("enabled")) != Some(&Value::Bool(false))
    }

    /// `runtimeState.enabled`: off unless it is `true`.
    pub fn runtime_state_enabled(&self) -> bool {
        self.get("runtimeState").and_then(|d| d.get("enabled")) == Some(&Value::Bool(true))
    }

    /// `webSocketKeepAliveTime` in milliseconds (default 15000).
    pub fn keep_alive_ms(&self) -> u64 {
        self.get("webSocketKeepAliveTime").and_then(Value::as_u64).filter(|ms| *ms > 0).unwrap_or(15000)
    }

    /// `apiMaxLength` in bytes (default `5mb`), with the units of the `bytes` package.
    pub fn api_max_length(&self) -> usize {
        match self.get("apiMaxLength") {
            Some(Value::Number(n)) => n.as_u64().map(|n| n as usize),
            Some(Value::String(s)) => parse_bytes(s),
            _ => None,
        }
        .unwrap_or(5 * 1024 * 1024)
    }

    /// The `editorTheme` object, or an empty one.
    pub fn editor_theme(&self) -> Value {
        self.get("editorTheme").filter(|t| t.is_object()).cloned().unwrap_or_else(|| Value::Object(Map::new()))
    }

    /// `editorTheme.codeEditor.lib`: `monaco` when not set, `basic` when unknown (upstream theme.init).
    pub fn code_editor_lib(&self) -> &'static str {
        match self.editor_theme().pointer("/codeEditor/lib").and_then(Value::as_str) {
            None | Some("monaco") | Some("") => "monaco",
            Some("ace") => "ace",
            Some(_) => "basic",
        }
    }
}

/// Upstream `formatRoot`: a root with a leading and a trailing `/`.
pub fn format_root(root: &str) -> String {
    let mut root = root.to_owned();
    if !root.starts_with('/') {
        root.insert(0, '/');
    }
    if !root.ends_with('/') {
        root.push('/');
    }
    root
}

/// A size such as `5mb` or `100kb` (the `bytes` package that body-parser uses).
fn parse_bytes(text: &str) -> Option<usize> {
    let text = text.trim().to_ascii_lowercase();
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let factor = match unit.trim() {
        "" | "b" => 1.0,
        "kb" => 1024.0,
        "mb" => 1024.0 * 1024.0,
        "gb" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((number * factor) as usize)
}

/// Upstream `extend(target, source)` of `admin/settings.js`: a scalar or an array of `source`
/// replaces the one of `target`, `null` deletes it, an object is merged.
pub fn extend(target: &mut Value, source: &Value) {
    let (Some(target), Some(source)) = (target.as_object_mut(), source.as_object()) else {
        return;
    };
    for (key, value) in source {
        match value {
            Value::Null => {
                target.shift_remove(key);
            }
            Value::Object(_) => match target.get_mut(key) {
                Some(existing) if existing.is_object() => extend(existing, value),
                _ => {
                    target.insert(key.clone(), value.clone());
                }
            },
            _ => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn refuses_authentication_and_tls() {
        for key in ["adminAuth", "httpNodeAuth", "https"] {
            let cfg = config::Config::try_from(&serde_json::json!({"web": {key: {"type": "credentials"}}})).unwrap();
            assert!(RedSettings::from_config(&cfg).is_err(), "{key}");
        }
    }

    #[test]
    fn roots_and_sizes() {
        assert_eq!(format_root("adminPath"), "/adminPath/");
        assert_eq!(format_root("/adminPath/"), "/adminPath/");
        assert_eq!(RedSettings(json!({"httpAdminRoot": false})).admin_root(), None);
        assert_eq!(parse_bytes("5mb"), Some(5 * 1024 * 1024));
        assert_eq!(parse_bytes("1kb"), Some(1024));
        assert_eq!(parse_bytes("x"), None);
    }

    #[test]
    fn extend_merges_and_deletes() {
        let mut target = json!({"a": 1, "b": {"c": 2, "d": 3}, "e": 4});
        extend(&mut target, &json!({"b": {"c": 5}, "e": null, "f": [1]}));
        assert_eq!(target, json!({"a": 1, "b": {"c": 5, "d": 3}, "f": [1]}));
    }
}
