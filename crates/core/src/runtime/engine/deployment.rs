use super::*;

impl Engine {
    pub async fn redeploy_flows(
        &self,
        json: serde_json::Value,
        reg: &RegistryHandle,
        elcfg: Option<&config::Config>,
    ) -> crate::Result<()> {
        log::info!("-- Redeploying flows...");

        let elcfg = elcfg.or(self.inner.elcfg.as_ref());
        self.publish_event(EngineEvent::FlowDeploymentStarted);

        if self.is_running() {
            // Node-RED closes a node that the new flows do not have with `removed = true`.
            // shortcut: the nodes inside a subflow instance have runtime ids, so they count as
            // removed on each redeploy. Compare by instance when a node needs the exact flag.
            let kept: std::collections::HashSet<ElementId> = json
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|node| node.get("id")?.as_str()?.parse().ok())
                .collect();
            let removed = self
                .inner
                .all_flow_nodes
                .iter()
                .map(|n| *n.key())
                .chain(self.inner.global_nodes.iter().map(|n| *n.key()))
                .filter(|id| !kept.contains(id))
                .collect();
            *self.inner.removed_nodes.lock().expect("removed nodes lock") = removed;
            let stopped = self.stop().await;
            self.inner.removed_nodes.lock().expect("removed nodes lock").clear();
            stopped?;
        }
        // A loaded but never-started engine also owns configuration sessions.
        self.inner.request_sessions.close_all();

        self.inner.flows.clear();
        self.inner.all_flow_nodes.clear();
        self.inner.global_nodes.clear();
        self.publish_event(EngineEvent::DebugChannelReinitialized);

        let mut json = json;
        let stripped = self.inner.credentials.lock().expect("credentials lock").apply_to_flows(&mut json);
        let json_values = json::deser::load_flows_json_value(json).map_err(|e| {
            log::error!("Failed to load NodeRED JSON value: {e}");
            e
        })?;

        {
            let mut hash = self.inner.flows_hash.write().await;
            *hash = Self::calculate_flows_hash(&stripped);
        }

        self.inner.request_sessions.reopen();
        self.load_global_nodes(json_values.global_nodes, reg.clone(), elcfg)?;
        self.load_flows(json_values.flows, reg, elcfg)?;

        let mut active_nodes: Vec<ElementId> = self.inner.flows.iter().map(|f| *f.key()).collect();
        active_nodes.extend(self.inner.all_flow_nodes.iter().map(|n| *n.key()));
        active_nodes.extend(self.inner.global_nodes.iter().map(|n| *n.key()));
        self.inner.context_manager.clean_all(&active_nodes).await?;

        self.start().await?;
        self.publish_event(EngineEvent::FlowDeploymentCompleted);
        log::info!("-- Flows redeployed successfully.");
        Ok(())
    }
}
