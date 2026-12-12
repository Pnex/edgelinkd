use std::sync::Arc;

use crate::runtime::flow::Flow;
use crate::runtime::nodes::*;
use pnex_flow_macro::*;

#[flow_node("test-once", red_name = "test-once", module = "pnex_flow_core")]
struct TestOnceNode {
    base: BaseFlowNodeState,
}

impl TestOnceNode {
    fn build(
        _flow: &Flow,
        state: BaseFlowNodeState,
        _config: &RedFlowNodeConfig,
        _options: Option<&config::Config>,
    ) -> crate::Result<Box<dyn FlowNodeBehavior>> {
        let node = TestOnceNode { base: state };
        Ok(Box::new(node))
    }
}

#[async_trait]
impl FlowNodeBehavior for TestOnceNode {
    fn get_base(&self) -> &BaseFlowNodeState {
        &self.base
    }

    async fn run(self: Arc<Self>, stop_token: CancellationToken) {
        while !stop_token.is_cancelled() {
            let engine = self.engine().expect("The engine cannot be released");

            match self.recv_msg(stop_token.clone()).await {
                Ok(msg) => {
                    engine.recv_final_msg(msg.clone()).expect("Shoud send final msg to the engine");
                    self.post_receive(&msg, stop_token.clone()).await;
                }
                Err(e) => {
                    match e.downcast_ref::<PnexFlowError>() {
                        Some(PnexFlowError::TaskCancelled) => (),
                        None | Some(_) => eprintln!("Failed to recv_msg(): {e:?}"),
                    }
                    break;
                }
            }
        }
    }
}
