use std::sync::Arc;

use crate::runtime::engine::{Engine, WeakEngine};
use crate::runtime::node_log_channel::NodeLogMessage;
use crate::runtime::nodes::*;
use pnex_flow_macro::*;

/// A config node for the spec tests, as `test-once` is a flow node for them: it logs `started` and
/// `stopped`, so a spec sees the order of the life cycle of config nodes.
#[derive(Debug)]
#[global_node("test-config", red_name = "test-config", module = "pnex_flow_core")]
struct TestConfigNode {
    base: BaseGlobalNodeState,
    engine: WeakEngine,
    z: Option<ElementId>,
}

impl TestConfigNode {
    fn build(
        engine: &Engine,
        config: &RedGlobalNodeConfig,
        _options: Option<&config::Config>,
    ) -> crate::Result<Box<dyn GlobalNodeBehavior>> {
        let context = engine.get_context_manager().new_context(None, config.id.to_string());
        let node = Self {
            base: BaseGlobalNodeState {
                id: config.id,
                name: config.name.clone(),
                type_str: "test-config",
                ordering: config.ordering,
                disabled: config.disabled,
                context,
            },
            engine: engine.downgrade(),
            z: config.rest.get("z").and_then(crate::runtime::model::json::deser::parse_red_id_value),
        };
        Ok(Box::new(node))
    }

    fn log(&self, msg: &str) {
        if let Some(engine) = self.engine.upgrade() {
            engine.node_log_channel().send(NodeLogMessage {
                id: self.base.id,
                name: self.base.name.clone(),
                z: self.z,
                node_type: self.base.type_str.to_owned(),
                level: "INFO".to_owned(),
                msg: msg.to_owned(),
                path: self.z.map(|z| z.to_string()).unwrap_or_else(|| "global".to_owned()),
            });
        }
    }
}

#[async_trait]
impl GlobalNodeBehavior for TestConfigNode {
    fn get_base(&self) -> &BaseGlobalNodeState {
        &self.base
    }

    async fn start(self: Arc<Self>, _cancel: CancellationToken) -> crate::Result<()> {
        self.log("started");
        Ok(())
    }

    async fn stop(&self) -> crate::Result<()> {
        self.log("stopped");
        Ok(())
    }
}
