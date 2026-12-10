//! `watch`: port of Node-RED's `23-watch.js`, which uses the `node-watch` module.
//!
//! `node-watch` behaviour kept here: the changed paths are collected for 200 ms from the first
//! event, then each path is sent once, as `update` when it still exists and `remove` when it does
//! not. A path that does not exist when the node starts is an error.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{EventKind, RecursiveMode, Watcher};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::runtime::flow::Flow;
use crate::runtime::nodes::*;
use pnex_flow_macro::*;

/// `node-watch`'s default `delay`.
const DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Deserialize)]
struct WatchNodeConfig {
    #[serde(default)]
    files: String,
    /// The editor default is `""`, which is false (`n.recursive || false`).
    #[serde(default, deserialize_with = "deser_truthy")]
    recursive: bool,
}

/// JavaScript truthiness of a JSON value.
fn deser_truthy<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => b,
        serde_json::Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        serde_json::Value::String(s) => !s.is_empty(),
        _ => true,
    })
}

#[derive(Debug)]
#[flow_node("watch", red_name = "watch")]
pub struct WatchNode {
    base: BaseFlowNodeState,
    files: Vec<String>,
    recursive: bool,
    /// `msg.topic`: the one path, or the JSON array of all of them.
    topic: String,
}

enum WatchEvent {
    Changed(PathBuf),
    Error(String),
}

impl WatchNode {
    fn build(
        _flow: &Flow,
        base_node: BaseFlowNodeState,
        config: &RedFlowNodeConfig,
        _options: Option<&config::Config>,
    ) -> crate::Result<Box<dyn FlowNodeBehavior>> {
        let config = WatchNodeConfig::deserialize(&config.rest)?;
        let files: Vec<String> = config.files.split(',').map(|f| f.trim().to_owned()).collect();
        let topic = if files.len() == 1 { files[0].clone() } else { serde_json::to_string(&files)? };
        Ok(Box::new(WatchNode { base: base_node, files, recursive: config.recursive, topic }))
    }

    /// Start one watcher for all the paths. Errors, such as a missing path, come through `tx`.
    fn start_watcher(&self, tx: mpsc::UnboundedSender<WatchEvent>) -> Option<notify::RecommendedWatcher> {
        let events = tx.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| match res {
            Ok(event) => {
                // Reads change nothing; every other kind is a change in `node-watch` (fs.watch).
                if !matches!(event.kind, EventKind::Access(_)) {
                    for path in event.paths {
                        let _ = events.send(WatchEvent::Changed(path));
                    }
                }
            }
            Err(e) => {
                let _ = events.send(WatchEvent::Error(e.to_string()));
            }
        });
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                let _ = tx.send(WatchEvent::Error(e.to_string()));
                return None;
            }
        };
        let mode = if self.recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
        let mut seen = HashSet::new();
        for file in self.files.iter().filter(|f| seen.insert(f.as_str())) {
            let path = Path::new(file);
            if !path.exists() {
                let _ = tx.send(WatchEvent::Error(format!("{file} does not exist.")));
                continue;
            }
            if let Err(e) = watcher.watch(path, mode) {
                let _ = tx.send(WatchEvent::Error(e.to_string()));
            }
        }
        Some(watcher)
    }

    fn create_message(&self, path: &Path) -> MsgHandle {
        let fpath = path.to_string_lossy().into_owned();
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let event = if path.exists() { "update" } else { "remove" };
        let mut body = VariantObjectMap::new();
        body.insert("payload".into(), Variant::String(fpath.clone()));
        body.insert("topic".into(), Variant::String(self.topic.clone()));
        body.insert("file".into(), Variant::String(file));
        body.insert("filename".into(), Variant::String(fpath));
        body.insert("event".into(), Variant::String(event.into()));
        let (kind, size) = file_type(path);
        if let Some(size) = size {
            body.insert("size".into(), Variant::from(size as i64));
        }
        body.insert("type".into(), Variant::String(kind.into()));
        MsgHandle::with_properties(body)
    }
}

/// `msg.type` (and `msg.size` for a file) from `fs.statSync`, `"none"` when it fails.
fn file_type(path: &Path) -> (&'static str, Option<u64>) {
    let Ok(meta) = std::fs::metadata(path) else {
        return ("none", None);
    };
    let ft = meta.file_type();
    if ft.is_file() {
        return ("file", Some(meta.len()));
    }
    if ft.is_dir() {
        return ("directory", None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if ft.is_block_device() {
            return ("blockdevice", None);
        }
        if ft.is_char_device() {
            return ("characterdevice", None);
        }
        if ft.is_socket() {
            return ("socket", None);
        }
        if ft.is_fifo() {
            return ("fifo", None);
        }
    }
    ("n/a", None)
}

/// `node-watch`'s `getMessages`: unique paths, in arrival order. When an editor saved a file
/// through a temporary one (`name~`, `.#name`, `##`), the temporary paths that are gone are dropped.
fn settle(cache: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut unique: Vec<PathBuf> = cache.iter().filter(|p| seen.insert((*p).clone())).cloned().collect();
    let strip = |p: &PathBuf| {
        let s = p.to_string_lossy();
        let s = s.strip_suffix('~').unwrap_or(&s);
        let s = s.strip_prefix(".#").unwrap_or(s);
        if s == "##" { String::new() } else { s.to_owned() }
    };
    let special = cache.iter().any(|p| {
        let s = p.to_string_lossy();
        s.ends_with('~') || s.starts_with(".#") || s == "##"
    });
    if special {
        let mut stripped = HashSet::new();
        let has_dup = cache.iter().any(|p| !stripped.insert(strip(p)));
        if has_dup {
            unique.retain(|p| p.exists());
        }
    }
    unique
}

#[async_trait]
impl FlowNodeBehavior for WatchNode {
    fn get_base(&self) -> &BaseFlowNodeState {
        &self.base
    }

    async fn run(self: Arc<Self>, stop_token: CancellationToken) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        // Dropping the watcher at the end of `run` stops it, like upstream's `watcher.close()`.
        let _watcher = self.start_watcher(tx);

        let mut cache: Vec<PathBuf> = Vec::new();
        let mut deadline: Option<tokio::time::Instant> = None;
        loop {
            let flush = async {
                match deadline {
                    Some(d) => tokio::time::sleep_until(d).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = stop_token.cancelled() => break,
                _ = flush => {
                    deadline = None;
                    for path in settle(std::mem::take(&mut cache)) {
                        let msg = self.create_message(&path);
                        if let Err(e) = self.fan_out_one(Envelope { port: 0, msg }, stop_token.clone()).await {
                            log::warn!("[watch:{}] {e}", self.name());
                        }
                    }
                }
                event = rx.recv() => match event {
                    Some(WatchEvent::Changed(path)) => {
                        cache.push(path);
                        deadline.get_or_insert_with(|| tokio::time::Instant::now() + DEBOUNCE);
                    }
                    Some(WatchEvent::Error(text)) => {
                        // `node.error(error, { payload: "" })`
                        let mut body = VariantObjectMap::new();
                        body.insert("payload".into(), Variant::String(String::new()));
                        self.report_error(text, MsgHandle::with_properties(body), stop_token.clone()).await;
                    }
                    None => break,
                },
            }
        }
    }
}
