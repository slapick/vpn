//! Filesystem layout of the client.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tauri::{AppHandle, Manager, Runtime};

/// Every location the client writes to.
#[derive(Debug, Clone)]
pub struct AppPaths {
    /// `%APPDATA%\\com.slapick.vpn`
    pub root: PathBuf,
    /// `state.json` - subscriptions metadata, routing, settings.
    pub state_file: PathBuf,
    /// `singbox/config.json` - last generated configuration.
    pub config_file: PathBuf,
    /// `logs/`
    pub logs_dir: PathBuf,
    /// `logs/client.log`
    pub log_file: PathBuf,
    /// `snapshots/` - subscription history.
    pub snapshots_dir: PathBuf,
}

impl AppPaths {
    /// Resolves and creates the directories.
    pub fn resolve<R: Runtime>(app: &AppHandle<R>) -> Result<Self> {
        let root = app
            .path()
            .app_data_dir()
            .context("cannot resolve the application data directory")?;
        Self::from_root(root)
    }

    /// Builds the layout from an explicit root (also used by tests).
    pub fn from_root(root: PathBuf) -> Result<Self> {
        let paths = Self {
            state_file: root.join("state.json"),
            config_file: root.join("singbox").join("config.json"),
            logs_dir: root.join("logs"),
            log_file: root.join("logs").join("client.log"),
            snapshots_dir: root.join("snapshots"),
            root,
        };
        paths.ensure_dirs()?;
        Ok(paths)
    }

    /// Creates the directory tree.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.root,
            &self.logs_dir,
            &self.snapshots_dir,
            self.config_file.parent().unwrap_or(&self.root),
        ] {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        Ok(())
    }

    /// Path of the snapshot file of a subscription.
    pub fn snapshot_file(&self, subscription_id: &str) -> PathBuf {
        self.snapshots_dir.join(format!("{subscription_id}.json"))
    }

    /// Human readable root, used by the UI.
    pub fn root_display(&self) -> String {
        self.root.display().to_string()
    }

    /// `true` when the path lives inside the application data directory.
    #[allow(dead_code)]
    pub fn is_inside_root(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }
}
