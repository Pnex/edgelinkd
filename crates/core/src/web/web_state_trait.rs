//! Trait for core-to-web decoupling: WebStateCore
//! The web crate's WebState implements this trait. Core handlers depend only on the trait, not on the implementation.

use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

use crate::runtime::engine::Engine;
use crate::runtime::registry::RegistryHandle;
use crate::web::WebHandlerRegistry;

/// Trait for core-to-web decoupling: WebStateCore
pub trait WebStateCore: Send + Sync {
    /// The engine
    fn engine(&self) -> &RwLock<Option<Arc<Engine>>>;
    /// The node registry
    fn registry(&self) -> &RwLock<Option<RegistryHandle>>;
    /// The static files directory
    fn static_dir(&self) -> &PathBuf;
    /// The web handler registry
    fn web_handlers(&self) -> &WebHandlerRegistry;
    /// The flows.json path
    fn flows_file_path(&self) -> &RwLock<Option<PathBuf>>;
    /// The cancellation token
    fn cancel_token(&self) -> &RwLock<Option<CancellationToken>>;
}
