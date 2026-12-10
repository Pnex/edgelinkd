//! Python binding for the proxy helper, so `proxyHelper_spec.js` can be ported one `it()` at a time.

use std::collections::HashMap;

use pnex_flow_core::runtime::nodes::network_nodes::proxy_helper::{
    ProxyMode, ProxyOptions, ProxyUrlInput, get_proxy_for_url,
};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyString};

/// A dict field as `Some(str)` only when it is a string, like upstream's `typeof x === 'string'`.
fn str_field(dict: &Bound<'_, PyDict>, key: &str) -> PyResult<Option<String>> {
    Ok(match dict.get_item(key)? {
        Some(v) if v.is_instance_of::<PyString>() => Some(v.extract()?),
        _ => None,
    })
}

/// `proxy_for_url(url, env, options)`: `url` is a str, `None`, or a dict of URL parts;
/// `options` holds the upstream keys (`mode`, `lowerCaseOnly`, `favourUpperCase`, `excludeNpm`).
#[pyfunction]
#[pyo3(signature = (url, env, options=None))]
pub fn proxy_for_url(
    url: &Bound<'_, PyAny>,
    env: HashMap<String, Option<String>>,
    options: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let input = if let Ok(s) = url.cast::<PyString>() {
        ProxyUrlInput::Str(s.extract()?)
    } else if let Ok(d) = url.cast::<PyDict>() {
        ProxyUrlInput::Parts {
            protocol: str_field(d, "protocol")?,
            host: str_field(d, "host")?,
            port: str_field(d, "port")?,
        }
    } else {
        ProxyUrlInput::None
    };
    let mut opts = ProxyOptions {
        // A JS `null` value reads as unset, like the empty string.
        env: Some(env.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect()),
        ..Default::default()
    };
    if let Some(o) = options {
        let flag =
            |k: &str| -> PyResult<bool> { Ok(o.get_item(k)?.map(|v| v.is_truthy()).transpose()?.unwrap_or(false)) };
        opts.lower_case_only = flag("lowerCaseOnly")?;
        opts.favour_upper_case = flag("favourUpperCase")?;
        opts.exclude_npm = flag("excludeNpm")?;
        // Upstream: `options.mode === 'legacy'`, anything else is strict.
        if str_field(o, "mode")?.as_deref() == Some("legacy") {
            opts.mode = ProxyMode::Legacy;
        }
    }
    Ok(get_proxy_for_url(&input, &opts))
}
