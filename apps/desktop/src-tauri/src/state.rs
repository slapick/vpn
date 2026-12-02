//! Runtime state of the application: persisted model, in-memory outbounds and
//! the backend handles.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex as StdMutex},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use vpn_backend::{logs::LogStore, SingBoxProcessBackend};
use vpn_core::{
    library::{self, MergeOutcome},
    model::{AppState as Model, Outbound},
};

use crate::paths::AppPaths;

/// How many snapshots of a subscription are kept.
pub const SNAPSHOT_LIMIT: usize = 5;

/// One archived revision of a subscription payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Unix timestamp in seconds.
    pub created_at: i64,
    /// Outbounds parsed from that revision.
    pub outbounds: Vec<Outbound>,
}

/// Mutable part of the state, guarded by an async mutex.
#[derive(Debug, Clone)]
pub struct AppData {
    /// Persisted model.
    pub model: Model,
    /// Outbounds merged from the newest snapshot of every enabled
    /// subscription.
    pub outbounds: Vec<Outbound>,
}

/// Long-lived application state stored in Tauri's managed state.
pub struct AppState {
    /// Filesystem layout.
    pub paths: AppPaths,
    /// Mutable data.
    pub data: Mutex<AppData>,
    /// Core process backend.
    pub backend: Arc<SingBoxProcessBackend>,
    /// Structured log store.
    pub logs: Arc<LogStore>,
    /// HTTP client used for subscriptions.
    pub http: reqwest::Client,
    /// Path of the bundled `sing-box.exe`.
    pub core_binary: PathBuf,
    /// Clash API port.
    pub clash_port: u16,
    /// Clash API secret.
    pub clash_secret: String,
    /// Cached `sing-box version` output.
    pub core_version: StdMutex<Option<String>>,
}

impl AppState {
    /// Loads the persisted state and rebuilds the outbound list.
    pub fn load(
        paths: AppPaths,
        backend: Arc<SingBoxProcessBackend>,
        logs: Arc<LogStore>,
        http: reqwest::Client,
        core_binary: PathBuf,
        clash_port: u16,
        clash_secret: String,
    ) -> Result<Arc<Self>> {
        let mut model = match std::fs::read_to_string(&paths.state_file) {
            Ok(raw) => match Model::from_json(&raw) {
                Ok(model) => model,
                Err(err) => {
                    let backup = paths.state_file.with_extension("json.corrupt");
                    let _ = std::fs::rename(&paths.state_file, &backup);
                    logs.client(
                        vpn_backend::logs::Level::Error,
                        format!("state file is corrupt ({err}), starting fresh"),
                        vpn_core::model::LogLevel::Info,
                    );
                    Model::default()
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Model::default(),
            Err(err) => return Err(err).context("cannot read state.json"),
        };

        if model.subscriptions.is_empty() && model.routing_groups.is_empty() {
            model.routing_groups = vpn_core::model::default_routing_groups();
        }

        let mut data = AppData {
            model,
            outbounds: Vec::new(),
        };
        rebuild_outbounds(&mut data, &paths);

        let state = Arc::new(Self {
            paths,
            data: Mutex::new(data),
            backend,
            logs,
            http,
            core_binary,
            clash_port,
            clash_secret,
            core_version: StdMutex::new(None),
        });
        Ok(state)
    }

    /// Persists the model atomically (write + rename).
    pub fn save(&self, data: &AppData) -> Result<()> {
        let json = data.model.to_json().context("cannot serialise state")?;
        let temporary = self.paths.state_file.with_extension("json.tmp");
        std::fs::write(&temporary, json)
            .with_context(|| format!("cannot write {}", temporary.display()))?;
        std::fs::rename(&temporary, &self.paths.state_file)
            .with_context(|| format!("cannot replace {}", self.paths.state_file.display()))?;
        Ok(())
    }

    /// Cached core version, if already probed.
    pub fn core_version(&self) -> Option<String> {
        self.core_version
            .lock()
            .ok()
            .and_then(|version| version.clone())
    }
}

/// Recomputes [`AppData::outbounds`] from the newest snapshot of every enabled
/// subscription and repairs a stale `selected_outbound`.
pub fn rebuild_outbounds(data: &mut AppData, paths: &AppPaths) {
    let mut sources = Vec::new();
    for index in 0..data.model.subscriptions.len() {
        if !data.model.subscriptions[index].enabled {
            continue;
        }
        let id = data.model.subscriptions[index].id.clone();
        let name = data.model.subscriptions[index].name.clone();
        if let Some(snapshot) = load_snapshots(paths, &id).last() {
            let count = snapshot.outbounds.len();
            sources.push((id, name, snapshot.outbounds.clone()));
            data.model.subscriptions[index].outbound_count = count;
        }
    }

    let MergeOutcome { outbounds, .. } = library::merge_outbounds(sources);
    data.outbounds = outbounds;

    let auto = vpn_core::model::DEFAULT_TAGS.auto;
    let selected =
        data.model.settings.selected_outbound.clone().filter(|tag| {
            tag == auto || data.outbounds.iter().any(|outbound| &outbound.tag == tag)
        });
    // Without an explicit choice, follow the latency probe instead of pinning
    // the first node: providers regularly ship individual dead nodes.
    data.model.settings.selected_outbound = selected.or_else(|| {
        if data.outbounds.is_empty() {
            None
        } else {
            Some(auto.to_string())
        }
    });
}

/// Reads the snapshot history of a subscription, oldest first.
pub fn load_snapshots(paths: &AppPaths, subscription_id: &str) -> Vec<Snapshot> {
    let path = paths.snapshot_file(subscription_id);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<Snapshot>>(&raw).unwrap_or_default()
}

/// Appends a snapshot and prunes the history.
pub fn push_snapshot(
    paths: &AppPaths,
    subscription_id: &str,
    outbounds: Vec<Outbound>,
) -> Result<()> {
    let mut snapshots = load_snapshots(paths, subscription_id);
    let created_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    snapshots.push(Snapshot {
        created_at,
        outbounds,
    });
    if snapshots.len() > SNAPSHOT_LIMIT {
        let excess = snapshots.len() - SNAPSHOT_LIMIT;
        snapshots.drain(0..excess);
    }
    let path = paths.snapshot_file(subscription_id);
    let json = serde_json::to_string(&snapshots)?;
    std::fs::write(&path, json).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use vpn_core::model::{Outbound, Subscription};

    fn paths() -> (TempDir, AppPaths) {
        let dir = TempDir::new().unwrap();
        let paths = AppPaths::from_root(dir.path().join("data")).unwrap();
        (dir, paths)
    }

    fn node(tag: &str) -> Outbound {
        Outbound::new(tag, "vless").with_endpoint("a.example", 443)
    }

    #[test]
    fn snapshots_are_pruned() {
        let (_dir, paths) = paths();
        for index in 0..8 {
            push_snapshot(&paths, "sub", vec![node(&format!("n{index}"))]).unwrap();
        }
        let snapshots = load_snapshots(&paths, "sub");
        assert_eq!(snapshots.len(), SNAPSHOT_LIMIT);
        assert_eq!(snapshots.last().unwrap().outbounds[0].tag, "n7");
    }

    #[test]
    fn rebuild_merges_enabled_subscriptions_only() {
        let (_dir, paths) = paths();
        push_snapshot(&paths, "a", vec![node("A")]).unwrap();
        push_snapshot(&paths, "b", vec![node("B")]).unwrap();

        let mut model = Model::default();
        model.subscriptions.push(Subscription::new("A", "a"));
        let mut disabled = Subscription::new("B", "b");
        disabled.enabled = false;
        model.subscriptions.push(disabled);
        let mut data = AppData {
            model,
            outbounds: Vec::new(),
        };

        rebuild_outbounds(&mut data, &paths);
        assert_eq!(data.outbounds.len(), 1);
        assert_eq!(data.outbounds[0].tag, "A");
        // No explicit selection: the client follows the "auto" group.
        assert_eq!(
            data.model.settings.selected_outbound.as_deref(),
            Some(vpn_core::model::DEFAULT_TAGS.auto)
        );
    }
}
