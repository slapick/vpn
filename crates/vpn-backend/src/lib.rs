//! Process backend for the sing-box sidecar.
//!
//! Responsibilities:
//! * spawn / stop / reload the bundled `sing-box.exe`;
//! * parse its output into structured, secret-free log entries;
//! * expose live traffic counters through the Clash API;
//! * best-effort kill switch through Windows Firewall.
//!
//! The [`backend::CoreBackend`] trait keeps the door open for other cores
//! (e.g. an embedded `sing-box` library build) without touching the app.

#![forbid(unsafe_code)]

pub mod backend;
pub mod firewall;
pub mod logs;
pub mod process;
pub mod stats;

pub use backend::{CoreBackend, CoreStartRequest, CoreStatus};
pub use process::SingBoxProcessBackend;
