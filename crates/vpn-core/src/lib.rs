//! Core domain logic for the VPN client.
//!
//! This crate is deliberately free of I/O: it owns the data model, the
//! subscription parsers and the sing-box configuration generator. Everything
//! that touches the network, the file system or a child process lives in
//! `vpn-backend` (and in the Tauri application shell).

#![forbid(unsafe_code)]

pub mod config;
pub mod library;
pub mod model;
pub mod subscription;

/// Schema version of the persisted data model.
///
/// Bumped whenever the on-disk JSON shape changes in a backwards-incompatible
/// way. `crate::model::AppSettings::migrate` is the single place that turns an
/// older value into the current one.
pub const SCHEMA_VERSION: u32 = 1;

/// Errors produced by this crate.
pub mod error {
    use thiserror::Error;

    /// Error type returned by every fallible operation in `vpn-core`.
    #[derive(Debug, Error)]
    pub enum CoreError {
        /// A subscription body was empty or contained nothing usable.
        #[error("subscription is empty")]
        EmptySubscription,

        /// The subscription body did not match any supported format.
        #[error("unsupported subscription format: {0}")]
        UnsupportedFormat(String),

        /// A share link could not be parsed.
        #[error("invalid share link ({kind}): {reason}")]
        InvalidLink {
            /// Link scheme, e.g. `vless`.
            kind: String,
            /// Human readable reason.
            reason: String,
        },

        /// JSON (de)serialisation failure.
        #[error("json error: {0}")]
        Json(#[from] serde_json::Error),

        /// Base64 decoding failure.
        #[error("base64 error: {0}")]
        Base64(#[from] base64::DecodeError),

        /// Invalid URL.
        #[error("invalid url: {0}")]
        Url(#[from] url::ParseError),

        /// The generated configuration failed validation.
        #[error("invalid configuration: {0}")]
        InvalidConfig(String),
    }

    /// Convenience alias.
    pub type Result<T> = std::result::Result<T, CoreError>;
}
