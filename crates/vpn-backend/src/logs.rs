//! Structured, secret-free logging with size based rotation.
//!
//! Three levels are exposed to the user:
//! * **Info** - lifecycle events, errors, no URLs at all;
//! * **Debug** - sing-box details with URLs/keys masked;
//! * **Trace** - raw core output (may contain server addresses).
//!
//! Masking is applied line by line and is best effort: it removes credentials
//! from URLs, UUIDs and long tokens. It cannot recognise an arbitrary secret
//! embedded in an unknown format, which is why Trace is opt-in.

use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use vpn_core::model::LogLevel;

/// Severity of a log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Tracing detail.
    Trace,
    /// Debug detail.
    Debug,
    /// Normal event.
    Info,
    /// Warning.
    Warn,
    /// Error.
    Error,
}

impl Level {
    /// Parses a sing-box level token.
    pub fn from_core(token: &str) -> Option<Self> {
        match token.trim().to_ascii_uppercase().as_str() {
            "TRACE" => Some(Self::Trace),
            "DEBUG" => Some(Self::Debug),
            "INFO" => Some(Self::Info),
            "WARN" | "WARNING" => Some(Self::Warn),
            "ERROR" | "FATAL" | "PANIC" => Some(Self::Error),
            _ => None,
        }
    }

    /// Stable string for the UI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// Where a log line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The client itself.
    Client,
    /// The sing-box child process.
    Core,
}

/// One log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Unix timestamp in milliseconds.
    pub ts_ms: i64,
    /// Severity.
    pub level: Level,
    /// Origin.
    pub source: Source,
    /// Message, already masked according to the level.
    pub message: String,
}

/// Current unix time in milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Parses a raw core line into `(level, message)`.
///
/// sing-box prints `+0800 2024-01-01 12:00:00 INFO message`; when the client
/// passes `--disable-color` the timestamp part is still present, so the parser
/// looks for the first known level token and splits there.
pub fn parse_core_line(line: &str) -> (Level, String) {
    let mut level = Level::Info;
    let mut message = line.trim().to_string();
    for token in line.split_whitespace() {
        if let Some(parsed) = Level::from_core(token) {
            level = parsed;
            if let Some(position) = line.find(token) {
                message = line[position + token.len()..].trim().to_string();
            }
            break;
        }
    }
    (level, message)
}

/// Masks credentials in a single line.
pub fn mask(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for chunk in input.split_inclusive(|c: char| c.is_whitespace()) {
        let (token, trailing) = match chunk.find(|c: char| c.is_whitespace()) {
            Some(index) => (&chunk[..index], &chunk[index..]),
            None => (chunk, ""),
        };
        if token.contains("://") {
            output.push_str(&mask_url(token));
        } else if looks_like_uuid(token) {
            output.push_str("<uuid>");
        } else {
            output.push_str(&mask_bare_secret(token));
        }
        output.push_str(trailing);
    }
    output
}

fn mask_url(token: &str) -> String {
    let Some((scheme, rest)) = token.split_once("://") else {
        return token.to_string();
    };
    let (rest, fragment) = match rest.split_once('#') {
        Some((body, fragment)) => (body, Some(fragment)),
        None => (rest, None),
    };
    let (rest, query) = match rest.split_once('?') {
        Some((body, query)) => (body, Some(query)),
        None => (rest, None),
    };
    let authority = match rest.rsplit_once('@') {
        Some((_, host)) => format!("<redacted>@{host}"),
        None => rest.to_string(),
    };
    let mut masked = format!("{scheme}://{authority}");
    if let Some(query) = query {
        let pairs: Vec<String> = query
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((key, _)) => format!("{key}=***"),
                None => "***".to_string(),
            })
            .collect();
        masked.push('?');
        masked.push_str(&pairs.join("&"));
    }
    if fragment.is_some() {
        masked.push_str("#***");
    }
    masked
}

fn mask_bare_secret(token: &str) -> String {
    let lower = token.to_ascii_lowercase();
    for marker in ["password=", "token=", "secret=", "uuid=", "key="] {
        if let Some(index) = lower.find(marker) {
            let (head, _) = token.split_at(index + marker.len());
            return format!("{head}***");
        }
    }
    if token.len() >= 32
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return "<redacted>".to_string();
    }
    token.to_string()
}

fn looks_like_uuid(token: &str) -> bool {
    if token.len() != 36 {
        return false;
    }
    token.char_indices().all(|(index, ch)| {
        if matches!(index, 8 | 13 | 18 | 23) {
            ch == '-'
        } else {
            ch.is_ascii_hexdigit()
        }
    })
}

/// Rotating file writer.
struct RotatingFile {
    path: PathBuf,
    file: File,
    max_size: u64,
    max_files: usize,
    written: u64,
}

impl RotatingFile {
    fn open(path: &Path, max_size_kb: u64, max_files: u8) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let written = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        Ok(Self {
            path: path.to_path_buf(),
            file,
            max_size: max_size_kb.max(64) * 1024,
            max_files: usize::from(max_files.max(1)),
            written,
        })
    }

    fn write_line(&mut self, line: &str) -> std::io::Result<()> {
        if self.written >= self.max_size {
            self.rotate()?;
        }
        self.file.write_all(line.as_bytes())?;
        self.file.write_all(b"\n")?;
        self.written += line.len() as u64 + 1;
        Ok(())
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        self.file.flush()?;
        // client.log -> client.1.log, client.1.log -> client.2.log, ...
        for index in (1..self.max_files).rev() {
            let from = rotated_path(&self.path, index);
            let to = rotated_path(&self.path, index + 1);
            if from.exists() {
                let _ = fs::rename(&from, &to);
            }
        }
        if self.path.exists() {
            let _ = fs::rename(&self.path, rotated_path(&self.path, 1));
        }
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.written = 0;
        Ok(())
    }
}

fn rotated_path(path: &Path, index: usize) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("client");
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("log");
    path.with_file_name(format!("{stem}.{index}.{extension}"))
}

/// In-memory ring buffer plus optional rotating file.
pub struct LogStore {
    entries: Mutex<VecDeque<LogEntry>>,
    capacity: usize,
    file: Option<Mutex<RotatingFile>>,
}

impl LogStore {
    /// Creates a memory-only store.
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(capacity)),
            capacity: capacity.max(64),
            file: None,
        }
    }

    /// Creates a store that also appends to a rotating file.
    pub fn with_file(
        capacity: usize,
        path: &Path,
        max_size_kb: u64,
        max_files: u8,
    ) -> std::io::Result<Self> {
        let store = Self::new(capacity);
        let file = RotatingFile::open(path, max_size_kb, max_files)?;
        Ok(Self {
            file: Some(Mutex::new(file)),
            ..store
        })
    }

    /// Appends an entry, masking secrets unless the level is Trace.
    ///
    /// The user selected level also acts as a filter: `Info` keeps only
    /// `info`/`warn`/`error` lines, `Debug` adds `debug`, and `Trace`
    /// stores everything verbatim.
    pub fn push(&self, mut entry: LogEntry, level: LogLevel) {
        let too_verbose = match level {
            LogLevel::Info => matches!(entry.level, Level::Debug | Level::Trace),
            LogLevel::Debug => matches!(entry.level, Level::Trace),
            LogLevel::Trace => false,
        };
        if too_verbose {
            return;
        }
        if level != LogLevel::Trace {
            entry.message = mask(&entry.message);
        }
        if let Ok(mut entries) = self.entries.lock() {
            if entries.len() == self.capacity {
                entries.pop_front();
            }
            entries.push_back(entry.clone());
        }
        if let Some(file) = &self.file {
            if let Ok(mut file) = file.lock() {
                let line = format!(
                    "{} [{}] {:?}: {}",
                    entry.ts_ms,
                    entry.level.as_str(),
                    entry.source,
                    entry.message
                );
                let _ = file.write_line(&line);
            }
        }
    }

    /// Convenience helper for client-side events.
    pub fn client(&self, level: Level, message: impl Into<String>, log_level: LogLevel) {
        self.push(
            LogEntry {
                ts_ms: now_ms(),
                level,
                source: Source::Client,
                message: message.into(),
            },
            log_level,
        );
    }

    /// Returns the last `limit` entries, newest last.
    pub fn tail(&self, limit: usize) -> Vec<LogEntry> {
        let Ok(entries) = self.entries.lock() else {
            return Vec::new();
        };
        let skip = entries.len().saturating_sub(limit);
        entries.iter().skip(skip).cloned().collect()
    }

    /// Drops in-memory entries (files are rotated, not truncated).
    pub fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }

    /// Number of buffered entries.
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .map(|entries| entries.len())
            .unwrap_or(0)
    }

    /// `true` when nothing has been logged.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn masks_credentials_in_urls() {
        let masked = mask("fetching https://user:pass@sub.example.com/api?token=abc&x=1#frag");
        assert!(masked.contains("<redacted>@sub.example.com"));
        assert!(masked.contains("token=***"));
        assert!(!masked.contains("abc"));
        assert!(!masked.contains("pass"));
    }

    #[test]
    fn masks_uuids_and_long_tokens() {
        assert_eq!(
            mask("uuid 11111111-2222-3333-4444-555555555555"),
            "uuid <uuid>"
        );
        assert_eq!(
            mask("key ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"),
            "key <redacted>"
        );
    }

    #[test]
    fn masks_inline_password_assignments() {
        assert_eq!(mask("password=hunter2"), "password=***");
    }

    #[test]
    fn parses_core_lines() {
        let (level, message) = parse_core_line("+0300 2024-05-01 10:00:00 INFO router: started");
        assert_eq!(level, Level::Info);
        assert_eq!(message, "router: started");
        let (level, _) = parse_core_line("2024-05-01 ERROR inbound/tun: failed");
        assert_eq!(level, Level::Error);
    }

    #[test]
    fn ring_buffer_keeps_last_entries() {
        let store = LogStore::new(64);
        for index in 0..100 {
            store.client(Level::Info, format!("line {index}"), LogLevel::Info);
        }
        let tail = store.tail(5);
        assert_eq!(tail.len(), 5);
        assert_eq!(tail[4].message, "line 99");
    }

    #[test]
    fn info_level_filters_debug_and_trace_lines() {
        let store = LogStore::new(16);
        store.client(Level::Debug, "debug detail", LogLevel::Info);
        store.client(Level::Trace, "trace detail", LogLevel::Info);
        store.client(Level::Info, "kept", LogLevel::Info);
        assert_eq!(store.len(), 1);

        let store = LogStore::new(16);
        store.client(Level::Debug, "debug detail", LogLevel::Debug);
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn trace_passes_through_but_info_masks() {
        let store = LogStore::new(8);
        store.client(Level::Info, "https://a:b@h/x?token=z", LogLevel::Info);
        assert!(!store.tail(1)[0].message.contains("token=z"));
        store.client(Level::Info, "https://a:b@h/x?token=z", LogLevel::Trace);
        assert!(store.tail(1)[0].message.contains("token=z"));
    }
}
