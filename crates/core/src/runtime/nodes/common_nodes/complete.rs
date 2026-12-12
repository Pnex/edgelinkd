use std::sync::Arc;

use crate::runtime::flow::Flow;
use crate::runtime::nodes::*;
use pnex_flow_macro::*;

#[derive(Debug, Default, Deserialize)]
struct CompleteNodeConfig {
    #[serde(default)]
    scope: FlowNodeScope,

    #[serde(default)]
    uncaught: bool,
}

#[derive(Debug)]
#[flow_node("complete", red_name = "complete")]
#[allow(dead_code)]
pub struct CompleteNode {
    base: BaseFlowNodeState,
    pub scope: FlowNodeScope,
    pub uncaught: bool,
}

impl CompleteNode {
    fn build(
        _flow: &Flow,
        state: BaseFlowNodeState,
        _config: &RedFlowNodeConfig,
        _options: Option<&config::Config>,
    ) -> crate::Result<Box<dyn FlowNodeBehavior>> {
        let config = CompleteNodeConfig::deserialize(&_config.rest)?;
        let node = CompleteNode { base: state, scope: config.scope, uncaught: config.uncaught };
        Ok(Box::new(node))
    }
}

#[async_trait]
impl FlowNodeBehavior for CompleteNode {
    fn get_base(&self) -> &BaseFlowNodeState {
        &self.base
    }

    async fn run(self: Arc<Self>, stop_token: CancellationToken) {
        while !stop_token.is_cancelled() {
            // We are not using the Unit of Work stuff here!
            match self.recv_msg(stop_token.clone()).await {
                Ok(msg) => {
                    if let Err(err) = self.fan_out_one(Envelope { port: 0, msg: msg.clone() }, stop_token.clone()).await
                    {
                        log::error!(
                            "Fatal error: failed to fan out message in CompleteNode(id='{}', name='{}'): {:?}",
                            self.id(),
                            self.name(),
                            err
                        );
                    }
                    self.post_receive(&msg, stop_token.clone()).await;
                }
                Err(ref err) => {
                    if let Some(crate::PnexFlowError::TaskCancelled) = err.downcast_ref::<crate::PnexFlowError>() {
                        break;
                    } else {
                        log::error!("Failed to receive msg: {err:#?}");
                        break;
                    }
                }
            }
        }
    }
}

impl ScopedNodeBehavior for CompleteNode {
    fn get_scope(&self) -> &FlowNodeScope {
        &self.scope
    }
}
