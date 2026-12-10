use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::runtime::{model::ElementId, nodes::StatusObject};

/// Status message, in the Node-RED format
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusMessage {
    pub sender_id: ElementId,
    pub status: StatusObject,
}

/// Status message channel
#[derive(Debug, Clone)]
pub struct StatusChannel {
    sender: broadcast::Sender<StatusMessage>,
}

impl StatusChannel {
    /// Create a status channel
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }

    /// Send a status message
    pub fn send(&self, message: StatusMessage) {
        // `broadcast::Sender::send` only fails when nobody is subscribed, which is the normal state
        // in headless mode (or with the editor closed): that is not a failure worth a warning.
        if self.sender.send(message).is_err() {
            log::trace!("Dropped a status message: no subscriber is listening");
        }
    }

    /// Get the status message receiver
    pub fn subscribe(&self) -> broadcast::Receiver<StatusMessage> {
        self.sender.subscribe()
    }
}
