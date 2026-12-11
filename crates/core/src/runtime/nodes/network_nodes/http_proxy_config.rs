// Licensed under the Apache License, Version 2.0
// Copyright EdgeLink contributors
// Port of Node-RED's `@node-red/nodes/core/network/06-httpproxy.js`.

//! The `http proxy` configuration node. Upstream it only keeps its `url`, its `noproxy` list and
//! its credentials. The `http request` node applies them with `proxyHelper.getProxyForUrl`.

use serde::Deserialize;

use crate::runtime::nodes::*;
use pnex_flow_macro::*;

#[derive(Debug, Clone, Deserialize, Default)]
struct HttpProxyConfigNodeConfig {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    noproxy: Option<Vec<String>>,
}

#[derive(Clone, Default, Deserialize)]
pub(crate) struct HttpProxyCredentials {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

impl std::fmt::Debug for HttpProxyCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpProxyCredentials").field("username", &self.username).finish_non_exhaustive()
    }
}

#[derive(Debug)]
#[global_node("http proxy", red_name = "httpproxy", module = "node-red")]
pub(crate) struct HttpProxyConfigNode {
    base: BaseGlobalNodeState,
    pub url: Option<String>,
    pub noproxy: Vec<String>,
    pub credentials: Option<HttpProxyCredentials>,
}

impl HttpProxyConfigNode {
    fn build(
        engine: &Engine,
        config: &RedGlobalNodeConfig,
        _options: Option<&config::Config>,
    ) -> crate::Result<Box<dyn GlobalNodeBehavior>> {
        let context = engine.get_context_manager().new_context(engine.context(), config.id.to_string());
        let n = HttpProxyConfigNodeConfig::deserialize(&config.rest)?;
        let credentials = config.rest.get("credentials").map(HttpProxyCredentials::deserialize).transpose()?;
        let node = HttpProxyConfigNode {
            base: BaseGlobalNodeState {
                id: config.id,
                name: config.name.clone(),
                type_str: "http proxy",
                ordering: config.ordering,
                context,
                disabled: config.disabled,
            },
            url: n.url,
            noproxy: n.noproxy.unwrap_or_default(),
            credentials,
        };
        Ok(Box::new(node))
    }
}

#[async_trait]
impl GlobalNodeBehavior for HttpProxyConfigNode {
    fn get_base(&self) -> &BaseGlobalNodeState {
        &self.base
    }
}

// Credential fields, as `registerType` declares them in `06-httpproxy.js`.
inventory::submit! {
    crate::runtime::credentials::CredentialsDefinition { type_name: "http proxy", fields: &[("username", "text"), ("password", "password")] }
}
