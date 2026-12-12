use std::path::PathBuf;
use std::sync::Arc;

use axum::serve;
use axum::{Extension, Router};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use pnex_flow_core::runtime::registry::RegistryHandle;

use crate::api::create_all_routes;
use crate::handlers::theme::Theme;
use crate::handlers::{FlowEngineRestartCallback, WebState};
use crate::red_settings::RedSettings;

pub struct WebServer {
    pub static_dir: PathBuf,
    pub state: Arc<WebState>,
}

impl WebServer {
    pub fn new(static_dir: impl Into<PathBuf>, cancel_token: CancellationToken, cfg: &config::Config) -> Self {
        Self::try_new(static_dir, cancel_token, cfg).expect("invalid `[web]` settings")
    }

    /// The server of the admin API and the editor. Fails when the `[web]` table is not valid.
    pub fn try_new(
        static_dir: impl Into<PathBuf>,
        cancel_token: CancellationToken,
        cfg: &config::Config,
    ) -> pnex_flow_core::Result<Self> {
        let settings = RedSettings::from_config(cfg)?;
        let web_state = Arc::new(WebState {
            theme: Theme::new(&settings),
            settings,
            user_dir: cfg.get_string("home_dir").ok().map(PathBuf::from),
            registry: tokio::sync::RwLock::new(None),
            comms: crate::handlers::CommsManager::new(),
            flows_file_path: tokio::sync::RwLock::new(None),
            deploy_lock: Default::default(),
            restart_callback: tokio::sync::RwLock::new(None),
            engine: tokio::sync::RwLock::new(None),
            cancel_token: tokio::sync::RwLock::new(Some(cancel_token.clone())),
            static_dir: static_dir.into(),
            web_handlers: pnex_flow_core::web::WebHandlerRegistry::new(),
        });

        Ok(Self { static_dir: web_state.static_dir.clone(), state: web_state })
    }

    pub async fn with_registry(self, registry: RegistryHandle) -> Self {
        {
            let mut reg = self.state.registry.write().await;
            *reg = Some(registry);
        }
        self
    }

    pub async fn with_flows_file_path(self, path: PathBuf) -> Self {
        {
            let mut f = self.state.flows_file_path.write().await;
            *f = Some(path);
        }
        self
    }

    pub async fn with_restart_callback(self, callback: FlowEngineRestartCallback) -> Self {
        {
            let mut cb = self.state.restart_callback.write().await;
            *cb = Some(callback);
        }
        self
    }

    pub async fn with_engine(
        self,
        engine: std::sync::Arc<tokio::sync::RwLock<pnex_flow_core::runtime::engine::Engine>>,
        cancel_token: CancellationToken,
    ) -> Self {
        // Get the internal reference of Engine
        let engine_guard = engine.read().await;
        let engine_inner = engine_guard.clone();
        drop(engine_guard); // Release read lock

        {
            let mut eng = self.state.engine.write().await;
            *eng = Some(std::sync::Arc::new(engine_inner));
        }

        // Start event listeners and debug listeners
        self.state.start_event_listeners(cancel_token).await;

        self
    }

    pub fn router(&self) -> Router {
        // The admin API and the editor, under `httpAdminRoot` (none when it is `false`).
        create_all_routes(&self.state)
            .layer(axum::middleware::from_fn(crate::handlers::websocket_node_handler))
            .layer(Extension(self.state.clone()))
            .layer(Extension(
                self.state.clone() as Arc<dyn pnex_flow_core::web::web_state_trait::WebStateCore + Send + Sync>
            ))
    }

    /// Start the web server and return a JoinHandle
    pub async fn spawn(
        self,
        addr: std::net::SocketAddr,
        cancel_token: CancellationToken,
    ) -> pnex_flow_core::Result<tokio::task::JoinHandle<()>> {
        let router = self.router();
        let listener = TcpListener::bind(&addr).await?;
        Ok(tokio::spawn(async move {
            let server = serve(listener, router);
            tokio::select! {
                result = server => {
                    if let Err(e) = result {
                        log::error!("Web server error: {e}");
                    }
                }
                _ = cancel_token.cancelled() => {
                    log::info!("Web server shutting down gracefully...");
                }
            }
        }))
    }
}
