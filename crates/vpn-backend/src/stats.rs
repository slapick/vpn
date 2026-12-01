//! Live traffic statistics through the sing-box Clash API.
//!
//! sing-box exposes `/traffic` on the Clash controller as a WebSocket that
//! emits `{"up": <bytes/s>, "down": <bytes/s>}` once per second. The client
//! sums those rates to display both "current speed" and "session total".

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use futures_util::StreamExt;
use serde::Serialize;
use tokio::time::sleep;

/// A point-in-time view of the tunnel traffic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TrafficSnapshot {
    /// Current upload speed, bytes per second.
    pub up_bps: u64,
    /// Current download speed, bytes per second.
    pub down_bps: u64,
    /// Bytes uploaded since the core started.
    pub total_up: u64,
    /// Bytes downloaded since the core started.
    pub total_down: u64,
    /// Whether the statistics WebSocket is currently connected.
    pub connected: bool,
}

/// Polls the Clash API and keeps the latest counters in memory.
#[derive(Default)]
pub struct TrafficMonitor {
    state: Mutex<TrafficSnapshot>,
    running: Arc<AtomicBool>,
}

impl TrafficMonitor {
    /// Creates a monitor.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Latest snapshot.
    pub fn snapshot(&self) -> TrafficSnapshot {
        self.state.lock().map(|state| *state).unwrap_or_default()
    }

    /// Whether the monitor is currently following the API.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// Starts polling in the background. Calling it twice is a no-op.
    pub fn start(self: &Arc<Self>, controller: String, secret: String) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let url = format!("ws://{controller}/traffic?token={}", urlencoding(&secret));
            while this.running.load(Ordering::SeqCst) {
                match tokio_tungstenite::connect_async(&url).await {
                    Ok((mut socket, _)) => {
                        this.set_connected(true);
                        while this.running.load(Ordering::SeqCst) {
                            let next =
                                match tokio::time::timeout(Duration::from_secs(10), socket.next())
                                    .await
                                {
                                    Ok(Some(Ok(message))) => message,
                                    _ => break,
                                };
                            let Ok(text) = next.to_text() else {
                                continue;
                            };
                            this.apply_traffic(text);
                        }
                        this.set_connected(false);
                    }
                    Err(_) => {
                        this.set_connected(false);
                    }
                }
                if this.running.load(Ordering::SeqCst) {
                    sleep(Duration::from_secs(2)).await;
                }
            }
            this.set_connected(false);
        });
    }

    /// Stops polling and resets the live speed (totals are kept).
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        if let Ok(mut state) = self.state.lock() {
            state.up_bps = 0;
            state.down_bps = 0;
            state.connected = false;
        }
    }

    /// Resets everything, used when a new core starts.
    pub fn reset(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = TrafficSnapshot::default();
        }
    }

    fn set_connected(&self, connected: bool) {
        if let Ok(mut state) = self.state.lock() {
            state.connected = connected;
            if !connected {
                state.up_bps = 0;
                state.down_bps = 0;
            }
        }
    }

    fn apply_traffic(&self, text: &str) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return;
        };
        let up = value
            .get("up")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let down = value
            .get("down")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        if let Ok(mut state) = self.state.lock() {
            state.up_bps = up;
            state.down_bps = down;
            state.total_up = state.total_up.saturating_add(up);
            state.total_down = state.total_down.saturating_add(down);
        }
    }
}

/// Minimal percent-encoding for the token query parameter.
fn urlencoding(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Waits until the Clash controller accepts connections.
///
/// Used as a readiness probe instead of an HTTP request so the backend keeps a
/// single transport dependency.
pub async fn wait_ready(port: u16, timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        sleep(Duration::from_millis(200)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_totals_and_rates() {
        let monitor = TrafficMonitor::new();
        monitor.apply_traffic(r#"{"up":100,"down":200}"#);
        monitor.apply_traffic(r#"{"up":50,"down":25}"#);
        let snapshot = monitor.snapshot();
        assert_eq!(snapshot.up_bps, 50);
        assert_eq!(snapshot.down_bps, 25);
        assert_eq!(snapshot.total_up, 150);
        assert_eq!(snapshot.total_down, 225);
    }

    #[test]
    fn ignores_garbage_frames() {
        let monitor = TrafficMonitor::new();
        monitor.apply_traffic("not json");
        assert_eq!(monitor.snapshot(), TrafficSnapshot::default());
    }

    #[test]
    fn token_is_percent_encoded() {
        assert_eq!(urlencoding("a b&c"), "a%20b%26c");
    }
}
