// Licensed under the Apache License, Version 2.0
// Port of Node-RED's `@node-red/nodes/core/network/lib/proxyHelper.js`, which is based on
// proxy-from-env, Copyright (C) 2016-2018 Rob Wu <rob@robwu.nl> (MIT License).

//! Pick the proxy for a URL from `*_proxy` / `no_proxy` variables, as Node-RED does.
//!
//! Strict mode (the default) follows proxy-from-env: `npm_config_<proto>_proxy`, `<proto>_proxy`,
//! `npm_config_proxy`, then `all_proxy`, with `no_proxy` matched per host and port. Legacy mode
//! is the Node-RED 3.1 behaviour: `http_proxy` only, and `no_proxy` matched as a substring.
//! `NR_PROXY_MODE=legacy|strict` in the process environment overrides the mode, like upstream.

use std::collections::HashMap;

/// The URL argument of `getProxyForUrl`: a URL string, or an object with its parts.
#[derive(Debug, Clone, Default)]
pub enum ProxyUrlInput {
    /// `undefined`, `null` or any other value that is not a string or an object.
    #[default]
    None,
    Str(String),
    /// A pre-parsed URL. A field that is not a string is `None`, as upstream checks `typeof`.
    Parts {
        protocol: Option<String>,
        host: Option<String>,
        port: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProxyMode {
    #[default]
    Strict,
    Legacy,
}

#[derive(Debug, Clone, Default)]
pub struct ProxyOptions {
    pub mode: ProxyMode,
    pub lower_case_only: bool,
    pub favour_upper_case: bool,
    pub exclude_npm: bool,
    /// The variables to read. `None` reads the process environment.
    pub env: Option<HashMap<String, String>>,
}

fn default_port(proto: &str) -> u16 {
    match proto {
        "ftp" => 21,
        "gopher" => 70,
        "http" | "ws" => 80,
        "https" | "wss" => 443,
        // Upstream's table says 1880 for mqtt, not 1883. Kept as is: it is the contract.
        "mqtt" => 1880,
        "mqtts" => 8883,
        _ => 0,
    }
}

fn get_env(key: &str, options: &ProxyOptions) -> String {
    if options.exclude_npm && key.starts_with("npm_config_") {
        return String::new();
    }
    let read = |k: String| -> Option<String> {
        let v = match &options.env {
            Some(env) => env.get(&k).cloned(),
            None => std::env::var(k).ok(),
        };
        v.filter(|v| !v.is_empty()) // JS `||` skips the empty string
    };
    let (lower, upper) = (key.to_lowercase(), key.to_uppercase());
    let found = if options.lower_case_only {
        read(lower)
    } else if options.favour_upper_case {
        read(upper).or_else(|| read(lower))
    } else {
        read(lower).or_else(|| read(upper))
    };
    found.unwrap_or_default()
}

/// The `protocol`, `host` and `port` that WHATWG `new URL()` gives, or `None` when it throws.
fn parse_url(url: &str) -> Option<(String, String, String)> {
    let parsed = url::Url::parse(url).ok()?;
    let host = match (parsed.host_str(), parsed.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (Some(h), None) => h.to_owned(),
        (None, _) => String::new(),
    };
    let port = parsed.port().map(|p| p.to_string()).unwrap_or_default();
    Some((format!("{}:", parsed.scheme()), host, port))
}

pub fn get_proxy_for_url(url: &ProxyUrlInput, options: &ProxyOptions) -> String {
    let mut mode = options.mode;
    match std::env::var("NR_PROXY_MODE").as_deref() {
        Ok("legacy") => mode = ProxyMode::Legacy,
        Ok("strict") => mode = ProxyMode::Strict,
        _ => {}
    }
    if mode == ProxyMode::Legacy {
        let url = match url {
            ProxyUrlInput::Str(s) => s.as_str(),
            _ => "",
        };
        return legacy_get_proxy_for_url(url, options);
    }

    let (proto, host, port) = match url {
        ProxyUrlInput::Str(s) => match parse_url(s) {
            Some(parts) => parts,
            None => return String::new(),
        },
        ProxyUrlInput::Parts { protocol: Some(p), host: Some(h), port } => {
            (p.clone(), h.clone(), port.clone().unwrap_or_default())
        }
        _ => return String::new(),
    };
    if host.is_empty() {
        return String::new(); // Don't proxy URLs without a valid scheme or host.
    }
    let proto = proto.split(':').next().unwrap_or_default().to_owned();
    // `hostname.replace(/:\d*$/, '')`: strip the port but keep the brackets of an IPv6 host.
    let hostname = match host.rfind(':') {
        Some(i) if host[i + 1..].bytes().all(|b| b.is_ascii_digit()) => &host[..i],
        _ => host.as_str(),
    };
    let port = js_parse_int(&port).filter(|p| *p != 0).unwrap_or_else(|| default_port(&proto) as i64);
    if !should_proxy(hostname, port, options) {
        return String::new(); // Don't proxy URLs that match NO_PROXY.
    }

    let mut proxy = [format!("npm_config_{proto}_proxy"), format!("{proto}_proxy"), "npm_config_proxy".into()]
        .iter()
        .map(|k| get_env(k, options))
        .chain(std::iter::once_with(|| get_env("all_proxy", options)))
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    if !proxy.is_empty() && !proxy.contains("://") {
        // Missing scheme in proxy, default to the requested URL's scheme.
        proxy = format!("{proto}://{proxy}");
    }
    proxy
}

/// JS `parseInt` on a decimal string: leading digits, `None` (NaN) when there are none.
fn js_parse_int(s: &str) -> Option<i64> {
    let s = s.trim_start();
    let (neg, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
    let n: i64 = digits[..end].parse().ok()?;
    Some(if neg { -n } else { n })
}

/// Node-RED <= 3.1: upper case wins, only `http_proxy`, `no_proxy` entries match as substrings.
fn legacy_get_proxy_for_url(url: &str, options: &ProxyOptions) -> String {
    let read = |k: &str| -> Option<String> {
        let v = match &options.env {
            Some(env) => env.get(k).cloned(),
            None => std::env::var(k).ok(),
        };
        v.filter(|v| !v.is_empty())
    };
    let prox = read("HTTP_PROXY").or_else(|| read("http_proxy"));
    let noprox = read("NO_PROXY").or_else(|| read("no_proxy"));
    let noproxy = noprox.is_some_and(|list| list.split(',').any(|entry| url.contains(entry.trim())));
    match prox {
        Some(p) if !noproxy => p,
        _ => String::new(),
    }
}

fn should_proxy(hostname: &str, port: i64, options: &ProxyOptions) -> bool {
    let mut no_proxy = get_env("npm_config_no_proxy", options);
    if no_proxy.is_empty() {
        no_proxy = get_env("no_proxy", options);
    }
    let no_proxy = no_proxy.to_lowercase();
    if no_proxy.is_empty() {
        return true; // Always proxy if NO_PROXY is not set.
    }
    if no_proxy == "*" {
        return false; // Never proxy if wildcard is set.
    }
    no_proxy.split([',', ' ', '\t', '\n', '\r', '\u{b}', '\u{c}']).all(|entry| {
        if entry.is_empty() {
            return true; // Skip zero-length hosts.
        }
        // `/^(.+):(\d+)$/`
        let (mut entry_host, entry_port) = match entry.rfind(':') {
            Some(i) if i > 0 && i + 1 < entry.len() && entry[i + 1..].bytes().all(|b| b.is_ascii_digit()) => {
                (&entry[..i], js_parse_int(&entry[i + 1..]).unwrap_or(0))
            }
            _ => (entry, 0),
        };
        if entry_port != 0 && entry_port != port {
            return true; // Skip if ports don't match.
        }
        if !entry_host.starts_with(['.', '*']) {
            // No wildcards, so stop proxying if there is an exact match.
            return hostname != entry_host;
        }
        if let Some(rest) = entry_host.strip_prefix('*') {
            entry_host = rest; // Remove leading wildcard.
        }
        // Stop proxying if the hostname ends with the no_proxy host.
        !hostname.ends_with(entry_host)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> ProxyOptions {
        ProxyOptions {
            env: Some(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()),
            ..Default::default()
        }
    }

    #[test]
    fn strict_mode_should_match_no_proxy_by_host_and_default_port() {
        let o = env(&[("http_proxy", "http-proxy"), ("no_proxy", "example:80,[::1]")]);
        let url = |s: &str| ProxyUrlInput::Str(s.into());
        assert_eq!(get_proxy_for_url(&url("http://example"), &o), "");
        assert_eq!(get_proxy_for_url(&url("http://example:8080"), &o), "http://http-proxy");
        assert_eq!(get_proxy_for_url(&url("http://[::1]/"), &o), "");
        assert_eq!(get_proxy_for_url(&url("bogus"), &o), "");
    }
}
