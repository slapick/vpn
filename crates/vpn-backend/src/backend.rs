//! Core backend abstraction.

use std::path::PathBuf;

use async_trait::async_trait;
use thiserror::Error;

use vpn_core::model::LogLevel;

/// Errors produced by a core backend.
#[derive(Debug, Error)]
pub enum BackendError {
    /// The core binary is missing.
    #[error("core binary not found at {0}")]
    BinaryMissing(PathBuf),

    /// The core is already running.
    #[error("core is already running")]
    AlreadyRunning,

    /// The core is not running.
    #[error("core is not running")]
    NotRunning,

    /// The config file could not be written.
    #[error("failed to write config: {0}")]
    ConfigIo(#[from] std::io::Error),

    /// The process could not be spawned.
    #[error("failed to start core: {0}")]
    Spawn(String),

    /// The core exited unexpectedly.
    #[error("core exited with code {code:?}: {stderr}")]
    Exited {
        /// Exit code, if any.
        code: Option<i32>,
        /// Last error lines captured from stderr.
        stderr: String,
    },

    /// A firewall operation failed.
    #[error("firewall error: {0}")]
    Firewall(String),

    /// Generic runtime problem.
    #[error("{0}")]
    Other(String),
}

/// Alias used across the backend crate.
pub type Result<T> = std::result::Result<T, BackendError>;

/// Lifecycle state of the core process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreStatus {
    /// Not started.
    Stopped,
    /// Process spawned, waiting for the API to answer.
    Starting,
    /// Running and healthy.
    Running,
    /// Shutting down.
    Stopping,
    /// Failed with a message.
    Failed(String),
}

impl CoreStatus {
    /// `true` when the core is considered up.
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running | Self::Starting)
    }

    /// Short label for the UI/tray.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Stopped => "Disconnected",
            Self::Starting => "Connecting",
            Self::Running => "Connected",
            Self::Stopping => "Disconnecting",
            Self::Failed(_) => "Error",
        }
    }
}

/// Everything needed to start the core.
#[derive(Debug, Clone)]
pub struct CoreStartRequest {
    /// Path to the bundled `sing-box.exe`.
    pub binary: PathBuf,
    /// Path to the generated configuration file.
    pub config: PathBuf,
    /// Verbosity requested by the user.
    pub log_level: LogLevel,
    /// `true` when a TUN inbound is present (needs elevation).
    pub tun: bool,
}

/// Abstraction over "something that can run a sing-box configuration".
#[async_trait]
pub trait CoreBackend: Send + Sync {
    /// Starts the core with the given request.
    async fn start(&self, request: CoreStartRequest) -> Result<()>;

    /// Stops the core gracefully (stdin close, then wait, then kill).
    async fn stop(&self) -> Result<()>;

    /// Reloads the core with a new configuration file.
    ///
    /// sing-box has no true hot reload in our setup, so the default
    /// implementation restarts the process. TUN mode is unavailable for a
    /// fraction of a second; the README documents this.
    async fn reload(&self, request: CoreStartRequest) -> Result<()>;

    /// Current lifecycle state.
    fn status(&self) -> CoreStatus;

    /// `true` when the process is alive.
    fn is_running(&self) -> bool;
}
