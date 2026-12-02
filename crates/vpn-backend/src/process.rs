//! `sing-box.exe` sidecar process management.

use std::{
    path::PathBuf,
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use async_trait::async_trait;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::{ChildStdin, Command},
    sync::Mutex as AsyncMutex,
    time::{sleep, timeout},
};
use vpn_core::model::LogLevel;

use crate::{
    backend::{BackendError, CoreBackend, CoreStartRequest, CoreStatus, Result},
    firewall,
    logs::{now_ms, parse_core_line, Level, LogEntry, LogStore, Source},
    stats::{self, TrafficMonitor},
};

/// Windows `CREATE_NO_WINDOW`: the sidecar must not flash a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Grace period for the core to exit after stdin is closed.
///
/// sing-box 1.11 does not treat stdin EOF as a shutdown signal, so in practice
/// this is a short courtesy wait before the process is terminated.
const GRACEFUL_STOP: Duration = Duration::from_secs(2);
/// Grace period after `taskkill /F`.
const FORCED_STOP: Duration = Duration::from_secs(2);
/// How long the core may take to open the Clash API.
const READY_TIMEOUT: Duration = Duration::from_secs(20);

/// Builds a command that never opens a console window.
///
/// `netsh`, `taskkill` and `sing-box version` are console programs; spawning
/// them without `CREATE_NO_WINDOW` makes a black window flash over the GUI.
pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

struct Inner {
    pid: u32,
    stdin: Option<ChildStdin>,
    stop_requested: Arc<AtomicBool>,
}

/// Runs the bundled sing-box binary as a child process.
pub struct SingBoxProcessBackend {
    inner: Arc<AsyncMutex<Option<Inner>>>,
    status: Arc<Mutex<CoreStatus>>,
    logs: Arc<LogStore>,
    log_level: Arc<Mutex<LogLevel>>,
    traffic: Arc<TrafficMonitor>,
    clash_port: u16,
    clash_secret: String,
    last_binary: Arc<Mutex<Option<PathBuf>>>,
    kill_switch: Arc<AtomicBool>,
}

impl SingBoxProcessBackend {
    /// Creates a backend bound to a Clash API port/secret.
    pub fn new(logs: Arc<LogStore>, clash_port: u16, clash_secret: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            inner: Arc::new(AsyncMutex::new(None)),
            status: Arc::new(Mutex::new(CoreStatus::Stopped)),
            logs,
            log_level: Arc::new(Mutex::new(LogLevel::Info)),
            traffic: TrafficMonitor::new(),
            clash_port,
            clash_secret: clash_secret.into(),
            last_binary: Arc::new(Mutex::new(None)),
            kill_switch: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Traffic monitor shared with the UI.
    pub fn traffic(&self) -> Arc<TrafficMonitor> {
        Arc::clone(&self.traffic)
    }

    /// Log store shared with the UI.
    pub fn logs(&self) -> Arc<LogStore> {
        Arc::clone(&self.logs)
    }

    /// Changes the verbosity used for lines emitted by the core.
    pub fn set_log_level(&self, level: LogLevel) {
        if let Ok(mut current) = self.log_level.lock() {
            *current = level;
        }
    }

    /// Enables/disables the kill switch that engages when the core dies.
    pub fn set_kill_switch(&self, enabled: bool) {
        self.kill_switch.store(enabled, Ordering::SeqCst);
    }

    /// Clash API port used by this backend.
    pub fn clash_port(&self) -> u16 {
        self.clash_port
    }

    /// Clash API secret used by this backend.
    pub fn clash_secret(&self) -> &str {
        &self.clash_secret
    }

    fn set_status(&self, status: CoreStatus) {
        if let Ok(mut current) = self.status.lock() {
            *current = status;
        }
    }

    async fn is_alive(&self) -> bool {
        self.inner.lock().await.is_some()
    }

    async fn wait_until_stopped(&self, limit: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        while tokio::time::Instant::now() < deadline {
            if !self.is_alive().await {
                return true;
            }
            sleep(Duration::from_millis(100)).await;
        }
        !self.is_alive().await
    }

    /// Removes kill switch rules left behind by a previous crash.
    pub async fn cleanup_stale_firewall_rules(&self) -> Result<()> {
        if firewall::is_enabled().await {
            firewall::disable().await?;
            self.logs.client(
                Level::Info,
                "removed stale kill switch firewall rules",
                self.current_log_level(),
            );
        }
        Ok(())
    }

    fn current_log_level(&self) -> LogLevel {
        self.log_level
            .lock()
            .map(|level| *level)
            .unwrap_or_default()
    }
}

#[async_trait]
impl CoreBackend for SingBoxProcessBackend {
    async fn start(&self, request: CoreStartRequest) -> Result<()> {
        let mut guard = self.inner.lock().await;
        if guard.is_some() {
            return Err(BackendError::AlreadyRunning);
        }
        if !request.binary.exists() {
            return Err(BackendError::BinaryMissing(request.binary.clone()));
        }

        let mut command = hidden_command(&request.binary);
        command
            .arg("run")
            .arg("-c")
            .arg(&request.config)
            .arg("--disable-color")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("NO_COLOR", "1")
            .kill_on_drop(false);

        let mut child = command
            .spawn()
            .map_err(|err| BackendError::Spawn(format!("{}: {err}", request.binary.display())))?;

        let pid = child.id().unwrap_or_default();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        if let Some(stdout) = stdout {
            spawn_reader(
                stdout,
                Source::Core,
                self.logs.clone(),
                self.log_level.clone(),
            );
        }
        if let Some(stderr) = stderr {
            spawn_reader(
                stderr,
                Source::Core,
                self.logs.clone(),
                self.log_level.clone(),
            );
        }

        let stop_requested = Arc::new(AtomicBool::new(false));
        *guard = Some(Inner {
            pid,
            stdin,
            stop_requested: Arc::clone(&stop_requested),
        });
        drop(guard);

        if let Ok(mut binary) = self.last_binary.lock() {
            *binary = Some(request.binary.clone());
        }
        self.traffic.reset();
        self.set_status(CoreStatus::Starting);
        self.logs.client(
            Level::Info,
            format!(
                "starting sing-box (pid {pid}, tun={}, log={})",
                request.tun,
                request.log_level.singbox_level()
            ),
            self.current_log_level(),
        );

        // Supervisor: owns the child handle, detects unexpected exits.
        let inner = Arc::clone(&self.inner);
        let status = Arc::clone(&self.status);
        let logs = Arc::clone(&self.logs);
        let traffic = Arc::clone(&self.traffic);
        let kill_switch = Arc::clone(&self.kill_switch);
        let binary_path = request.binary.clone();
        let stop_flag = Arc::clone(&stop_requested);
        let level_handle = Arc::clone(&self.log_level);
        tokio::spawn(async move {
            let exit = child.wait().await;
            let requested = stop_flag.load(Ordering::SeqCst);

            let mut guard = inner.lock().await;
            let is_same = guard.as_ref().map(|inner| inner.pid) == Some(pid);
            if is_same {
                *guard = None;
            }
            drop(guard);

            traffic.stop();
            let log_level = level_handle.lock().map(|level| *level).unwrap_or_default();

            if requested {
                if let Ok(mut current) = status.lock() {
                    *current = CoreStatus::Stopped;
                }
                logs.client(Level::Info, "sing-box stopped", log_level);
            } else {
                let code = match &exit {
                    Ok(exit) => format!("{:?}", exit.code()),
                    Err(err) => err.to_string(),
                };
                if let Ok(mut current) = status.lock() {
                    *current = CoreStatus::Failed(format!("core exited unexpectedly ({code})"));
                }
                logs.client(
                    Level::Error,
                    format!("sing-box exited unexpectedly (code {code})"),
                    log_level,
                );
                if kill_switch.load(Ordering::SeqCst) && !binary_path.as_os_str().is_empty() {
                    match firewall::enable(&binary_path).await {
                        Ok(()) => logs.client(
                            Level::Warn,
                            "kill switch engaged: outbound traffic blocked",
                            log_level,
                        ),
                        Err(err) => logs.client(
                            Level::Error,
                            format!("kill switch failed: {err}"),
                            log_level,
                        ),
                    }
                }
            }
        });

        // Readiness probe: the Clash API listener only appears once the core
        // finished initialising (TUN adapters, rule-sets, ...).
        let status = Arc::clone(&self.status);
        let traffic = Arc::clone(&self.traffic);
        let logs = Arc::clone(&self.logs);
        let level_handle = Arc::clone(&self.log_level);
        let stop_flag = Arc::clone(&stop_requested);
        let port = self.clash_port;
        let secret = self.clash_secret.clone();
        tokio::spawn(async move {
            let ready = stats::wait_ready(port, READY_TIMEOUT).await;
            let stopped = stop_flag.load(Ordering::SeqCst);
            let log_level = level_handle.lock().map(|level| *level).unwrap_or_default();
            if ready && !stopped {
                if let Ok(mut current) = status.lock() {
                    if matches!(*current, CoreStatus::Starting) {
                        *current = CoreStatus::Running;
                    }
                }
                traffic.start(format!("127.0.0.1:{port}"), secret);
                logs.client(Level::Info, "sing-box is ready", log_level);
            } else if !stopped {
                if let Ok(mut current) = status.lock() {
                    if matches!(*current, CoreStatus::Starting) {
                        *current = CoreStatus::Failed(
                            "core did not open the statistics API in time".into(),
                        );
                    }
                }
                logs.client(
                    Level::Error,
                    "sing-box did not become ready, see the core log",
                    log_level,
                );
            }
        });

        Ok(())
    }

    async fn stop(&self) -> Result<()> {
        let (pid, stop_flag) = {
            let mut guard = self.inner.lock().await;
            let Some(inner) = guard.as_mut() else {
                return Err(BackendError::NotRunning);
            };
            inner.stop_requested.store(true, Ordering::SeqCst);
            // Closing stdin is the documented graceful shutdown for the
            // sidecar: sing-box removes routes/DNS and exits 0.
            if let Some(stdin) = inner.stdin.take() {
                drop(stdin);
            }
            (inner.pid, Arc::clone(&inner.stop_requested))
        };
        stop_flag.store(true, Ordering::SeqCst);
        self.set_status(CoreStatus::Stopping);
        self.logs.client(
            Level::Info,
            format!("stopping sing-box (pid {pid})"),
            self.current_log_level(),
        );

        if self.wait_until_stopped(GRACEFUL_STOP).await {
            self.set_status(CoreStatus::Stopped);
            return Ok(());
        }

        // Fallback: the sidecar ignored EOF. TerminateProcess would skip the
        // TUN teardown, so this is logged loudly.
        self.logs.client(
            Level::Debug,
            "core did not exit on stdin EOF (expected for sing-box 1.11), terminating it",
            self.current_log_level(),
        );
        let status = hidden_command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status()
            .await
            .map_err(|err| BackendError::Other(format!("taskkill failed: {err}")))?;
        if !status.success() {
            return Err(BackendError::Other(format!(
                "taskkill exited with {:?}",
                status.code()
            )));
        }
        if self.wait_until_stopped(FORCED_STOP).await {
            self.set_status(CoreStatus::Stopped);
            Ok(())
        } else {
            self.set_status(CoreStatus::Failed("core did not stop".into()));
            Err(BackendError::Other("core is still running".into()))
        }
    }

    async fn reload(&self, request: CoreStartRequest) -> Result<()> {
        // Keep the log level of the running backend in sync with the request.
        self.set_log_level(request.log_level);
        if self.is_alive().await {
            self.stop().await?;
            // Give Windows a moment to release the TUN adapter and the port.
            sleep(Duration::from_millis(250)).await;
        }
        self.start(request).await
    }

    fn status(&self) -> CoreStatus {
        self.status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_else(|_| CoreStatus::Failed("status lock poisoned".into()))
    }

    fn is_running(&self) -> bool {
        match self.inner.try_lock() {
            Ok(guard) => guard.is_some(),
            // The lock is held by start/stop: the process exists in both paths
            // until they complete, and both set the status accordingly.
            Err(_) => self.status().is_running(),
        }
    }
}

fn spawn_reader<R>(reader: R, source: Source, logs: Arc<LogStore>, level: Arc<Mutex<LogLevel>>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let (severity, message) = parse_core_line(&line);
                    let log_level = level.lock().map(|level| *level).unwrap_or_default();
                    logs.push(
                        LogEntry {
                            ts_ms: now_ms(),
                            level: severity,
                            source,
                            message,
                        },
                        log_level,
                    );
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
    });
}

/// Small helper used by tests and the app: is the binary runnable?
pub async fn probe_binary(binary: &std::path::Path) -> Result<String> {
    let output = timeout(
        Duration::from_secs(10),
        hidden_command(binary).arg("version").output(),
    )
    .await
    .map_err(|_| BackendError::Other("core version check timed out".into()))?
    .map_err(|err| BackendError::Spawn(format!("{}: {err}", binary.display())))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
