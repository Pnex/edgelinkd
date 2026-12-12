//! The help of a node set: port of `getNodeHelp` of upstream `@node-red/registry/lib/loader.js`.
//!
//! The rest of the upstream loader `require`s the JavaScript files of the nodes. PNeX Flow nodes
//! are linked at build time (D5): [`super::type_registry::TypeRegistry::load_metas`] is their
//! loader.

use std::path::Path;

use serde_json::{Map, Value};

/// The default language of the help (upstream `i18n.defaultLang`).
pub const DEFAULT_LANG: &str = "en-US";

/// Upstream `loadNodeHelp`: `locales/<lang>/<file>` next to the `template` of the node set.
fn load_node_help(node: &Value, lang: &str) -> Option<String> {
    let template = Path::new(node.get("template")?.as_str()?);
    let dir = template.parent()?;
    let file = template.file_name()?;
    std::fs::read_to_string(dir.join("locales").join(lang).join(file)).ok()
}

/// Upstream `getNodeHelp`: the help of `node` in `lang`, its primary language, then the default
/// language. A help that is found is kept in `node.help`. A missing one is looked up again each
/// time.
pub fn get_node_help(node: &mut Value, lang: &str) -> Option<String> {
    let cached = node.get("help").and_then(|h| h.get(lang)).and_then(Value::as_str).filter(|s| !s.is_empty());
    if let Some(help) = cached {
        return Some(help.to_owned());
    }
    let mut help = load_node_help(node, lang);
    if help.is_none()
        && let [primary, _] = lang.split('-').collect::<Vec<_>>()[..]
    {
        help = load_node_help(node, primary);
    }
    let help = match help {
        Some(help) => help,
        None if lang == DEFAULT_LANG => return None,
        None => get_node_help(node, DEFAULT_LANG)?,
    };
    if let Some(map) = node.as_object_mut() {
        let helps = map.entry("help").or_insert_with(|| Value::Object(Map::new()));
        if let Some(helps) = helps.as_object_mut() {
            helps.insert(lang.to_owned(), Value::String(help.clone()));
        }
    }
    Some(help)
}
