use std::sync::{Arc, Weak};

use json::RedFlowConfig;
use smallvec::SmallVec;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use super::{
    engine::Engine,
    flow::{Flow, FlowSettings},
    nodes::FlowNodeBehavior,
};
use serde::Deserialize;

use crate::runtime::model::*;
use crate::runtime::nodes::StatusObject;

#[derive(Debug)]
pub(crate) struct SubflowOutputPort {
    pub index: usize,
    pub instance_node: Option<Weak<dyn FlowNodeBehavior>>,
    pub msg_tx: MsgSender,
    pub msg_rx: MsgReceiverHolder,
}

#[derive(Debug)]
pub(crate) struct SubflowState {
    pub instance_node: Option<Arc<dyn FlowNodeBehavior>>,
    /// The status output of the subflow (upstream `subflowDef.status`): what it receives becomes
    /// the status of the instance node.
    pub status_port: Option<(json::RedSubflowPort, Arc<SubflowOutputPort>)>,
    pub in_nodes: std::sync::RwLock<Vec<Arc<dyn FlowNodeBehavior>>>,
    /// The senders that the input of the subflow feeds directly: an output (or the status output)
    /// wired to the input itself.
    pub passthrough: Vec<MsgSender>,
    pub tx_ports: std::sync::RwLock<SmallVec<[Arc<SubflowOutputPort>; 4]>>,
    pub tx_tasks: tokio::sync::Mutex<JoinSet<()>>,
}

impl SubflowOutputPort {
    pub(crate) async fn tx_task(&self, stop_token: CancellationToken) {
        while !stop_token.is_cancelled() {
            match self.msg_rx.recv_msg(stop_token.clone()).await {
                Ok(msg) => {
                    // Find out the subflow:xxx node
                    if let Some(instance_node) = self.instance_node.clone().and_then(|x| x.upgrade()) {
                        let envelope = Envelope { port: self.index, msg };
                        if let Err(e) = instance_node.fan_out_one(envelope, stop_token.clone()).await {
                            log::warn!("Failed to fan-out message: {e:?}");
                        }
                    } else {
                        log::warn!("The sub-flow does not have a subflow node");
                    }
                }

                Err(e) => {
                    log::error!("Failed to receive msg in subflow_tx_task: {e:?}");
                }
            }
        }
    }

    /// Upstream `subflow-status` node: a message becomes the status of the instance node.
    pub(crate) async fn status_task(&self, stop_token: CancellationToken) {
        while !stop_token.is_cancelled() {
            let Ok(msg) = self.msg_rx.recv_msg(stop_token.clone()).await else { continue };
            let status = status_of_msg(&*msg.read().await);
            if let (Some(status), Some(instance)) = (status, self.instance_node.as_ref().and_then(|x| x.upgrade())) {
                instance.report_status(status, stop_token.clone()).await;
            }
        }
    }
}

/// The status that a message sent to the status output of a subflow sets (`Subflow.js`).
fn status_of_msg(msg: &Msg) -> Option<StatusObject> {
    let to_status =
        |v: &Variant| serde_json::to_value(v).ok().and_then(|j| serde_json::from_value::<StatusObject>(j).ok());
    match (msg.get("payload"), msg.get("status")) {
        (Some(Variant::String(text)), _) => Some(StatusObject { text: Some(text.clone()), ..Default::default() }),
        (Some(Variant::Object(obj)), _)
            if obj.is_empty() || ["text", "fill", "shape"].iter().any(|k| obj.contains_key(*k)) =>
        {
            to_status(&Variant::Object(obj.clone()))
        }
        (Some(other), _) => {
            // shortcut: JSON text in place of `util.inspect`, which only differs in spacing and quotes.
            let mut text = match other {
                Variant::Number(n) => n.to_string(),
                Variant::Bool(b) => b.to_string(),
                _ => serde_json::to_string(other).unwrap_or_default(),
            };
            if text.chars().count() > 32 {
                text = text.chars().take(32).collect::<String>() + "...";
            }
            Some(StatusObject { text: Some(text), ..Default::default() })
        }
        (None, Some(status)) => {
            let mut status = to_status(status)?;
            if let Some(text) = status.text.as_mut().filter(|t| t.starts_with("common.")) {
                *text = format!("node-red:{text}");
            }
            Some(status)
        }
        (None, None) => None,
    }
}

impl SubflowState {
    pub(crate) fn new(engine: &Engine, flow_config: &RedFlowConfig, args: &FlowSettings) -> crate::Result<Self> {
        let subflow_instance = flow_config.subflow_node_id.and_then(|x| engine.find_flow_node_by_id(&x));

        // Add empty subflow forward ports
        let mut tx_ports = SmallVec::with_capacity(flow_config.out_ports.len());
        for (index, _) in flow_config.out_ports.iter().enumerate() {
            let (msg_root_tx, msg_rx) = tokio::sync::mpsc::channel(args.node_msg_queue_capacity);

            tx_ports.insert(
                index,
                Arc::new(SubflowOutputPort {
                    index,
                    instance_node: subflow_instance.clone().map(|x| Arc::downgrade(&x)),
                    msg_tx: msg_root_tx.clone(),
                    msg_rx: MsgReceiverHolder::new(msg_rx),
                }),
            );
        }

        let status_port = match flow_config.rest.get("status") {
            Some(status) if !status.is_null() => {
                let config = json::RedSubflowPort::deserialize(status)?;
                let (msg_tx, msg_rx) = tokio::sync::mpsc::channel(args.node_msg_queue_capacity);
                let port = SubflowOutputPort {
                    index: 0,
                    instance_node: subflow_instance.clone().map(|x| Arc::downgrade(&x)),
                    msg_tx,
                    msg_rx: MsgReceiverHolder::new(msg_rx),
                };
                Some((config, Arc::new(port)))
            }
            _ => None,
        };

        let tx_of = |port: &json::RedSubflowPort, tx: &MsgSender| {
            port.wires.iter().any(|w| w.id == flow_config.id).then(|| tx.clone())
        };
        let passthrough = flow_config
            .out_ports
            .iter()
            .zip(tx_ports.iter())
            .filter_map(|(config, port): (_, &Arc<SubflowOutputPort>)| tx_of(config, &port.msg_tx))
            .chain(status_port.as_ref().and_then(|(config, port)| tx_of(config, &port.msg_tx)))
            .collect();

        let mut this = Self {
            instance_node: None, //
            passthrough,
            status_port,
            in_nodes: std::sync::RwLock::new(Vec::new()),
            tx_tasks: tokio::sync::Mutex::new(JoinSet::new()),
            tx_ports: std::sync::RwLock::new(tx_ports),
        };

        this.instance_node = subflow_instance;

        Ok(this)
    }

    pub(crate) fn populate_in_nodes(&self, flow: &Flow, flow_config: &RedFlowConfig) -> crate::Result<()> {
        // this is a subflow with in ports
        let mut in_nodes = self.in_nodes.write().expect("`in_nodes` write lock");
        for wire_obj in flow_config.in_ports.iter().flat_map(|x| x.wires.iter()) {
            if let Some(node) = flow.get_node_by_id(&wire_obj.id) {
                in_nodes.push(node.clone());
            } else {
                log::warn!("Can not found node(id='{}')", wire_obj.id);
            }
        }
        Ok(())
    }

    pub(crate) async fn start_tx_tasks(&self, stop_token: CancellationToken) -> crate::Result<()> {
        let mut tasks = self.tx_tasks.lock().await;
        let tx_ports = self.tx_ports.read().expect("tx_ports read lock").clone();
        for tx_port in tx_ports.iter() {
            let child_stop_token = stop_token.clone();
            let port_cloned = tx_port.clone();
            tasks.spawn(async move {
                port_cloned.tx_task(child_stop_token.clone()).await;
            });
        }
        if let Some((_, port)) = &self.status_port {
            let (port, stop_token) = (port.clone(), stop_token.clone());
            tasks.spawn(async move { port.status_task(stop_token).await });
        }
        Ok(())
    }

    /*
    async fn stop_tx_tasks(&mut self) -> crate::Result<()> {
        while self.tx_tasks.join_next().await.is_some() {
            //
        }
        Ok(())
    }
    */
}
