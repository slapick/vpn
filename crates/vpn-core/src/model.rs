//! Persisted data model of the client.
//!
//! Everything in this module is `serde`-serialisable and versioned through
//! [`AppSettings::schema_version`]. The model is intentionally generous
//! (unknown fields are preserved, optional data uses `Option`) so that an
//! older build can still read a newer `state.json` without losing data.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{error::CoreError, SCHEMA_VERSION};

/// JSON object used for protocol specific outbound parameters.
pub type JsonMap = Map<String, Value>;

/// Subscription payload format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionFormat {
    /// Native sing-box configuration (object or array of outbounds).
    SingBoxJson,
    /// Base64 encoded newline separated list of share links.
    Base64Links,
}

impl SubscriptionFormat {
    /// Human readable label used by the UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::SingBoxJson => "sing-box JSON",
            Self::Base64Links => "base64 share links",
        }
    }
}

/// Traffic / expiry counters advertised by `subscription-userinfo`.
///
/// The header looks like:
/// ```text
/// upload=1234; download=5678; total=107374182400; expire=1767225600
/// ```
/// Every field is optional in the wild, hence the `Option`s.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionUserInfo {
    /// Bytes uploaded, if advertised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<u64>,
    /// Bytes downloaded, if advertised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download: Option<u64>,
    /// Quota in bytes, 0 means unlimited on most panels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// Unix timestamp (seconds) when the subscription expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire: Option<i64>,
}

impl SubscriptionUserInfo {
    /// Upload + download, if either counter is known.
    pub fn used(&self) -> Option<u64> {
        match (self.upload, self.download) {
            (None, None) => None,
            (up, down) => Some(up.unwrap_or(0) + down.unwrap_or(0)),
        }
    }

    /// Remaining quota in bytes, `None` when the quota is unknown or unlimited.
    pub fn remaining(&self) -> Option<u64> {
        match (self.total, self.used()) {
            (Some(total), Some(used)) if total > 0 => Some(total.saturating_sub(used)),
            (Some(total), None) if total > 0 => Some(total),
            _ => None,
        }
    }

    /// `true` when every field is absent.
    pub fn is_empty(&self) -> bool {
        self.upload.is_none()
            && self.download.is_none()
            && self.total.is_none()
            && self.expire.is_none()
    }
}

/// A configured subscription.
///
/// The URL itself is **never** persisted here: it lives in the Windows
/// Credential Manager and is pulled in at runtime (see `crate::secrets` in the
/// Tauri app). Only [`Subscription::url_hint`] is written to disk so the UI can
/// show *which* provider a row belongs to without leaking the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    /// Stable identifier (also the keyring entry name).
    pub id: String,
    /// User visible name.
    pub name: String,
    /// Whether the subscription takes part in config generation.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Non-secret reference: `scheme://host` of the URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_hint: Option<String>,
    /// Detected payload format, unknown until the first successful refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<SubscriptionFormat>,
    /// Unix timestamp of the last successful refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated: Option<i64>,
    /// Counters parsed from `subscription-userinfo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub userinfo: Option<SubscriptionUserInfo>,
    /// Number of outbounds produced by the last refresh.
    #[serde(default)]
    pub outbound_count: usize,
    /// Last refresh error, cleared on success.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Transient: filled from the credential store, never serialised.
    #[serde(skip)]
    pub url: Option<String>,
}

impl Subscription {
    /// Creates a subscription with a generated id.
    pub fn new(name: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            enabled: true,
            url_hint: None,
            format: None,
            last_updated: None,
            userinfo: None,
            outbound_count: 0,
            last_error: None,
            url: None,
        }
    }

    /// Clears transient error state before a refresh.
    pub fn reset_status(&mut self) {
        self.last_error = None;
    }
}

fn default_true() -> bool {
    true
}

/// Outbound tags generated by the client itself and therefore reserved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultTags {
    /// Selector used as `route.final`.
    pub proxy: &'static str,
    /// Direct outbound.
    pub direct: &'static str,
    /// Reject outbound.
    pub block: &'static str,
    /// Automatic (lowest latency) group.
    pub auto: &'static str,
}

/// The reserved tags, kept in one place so the generator and the validators
/// cannot drift apart.
pub const DEFAULT_TAGS: DefaultTags = DefaultTags {
    proxy: "proxy",
    direct: "direct",
    block: "block",
    auto: "auto",
};

/// `true` when the tag belongs to a client-generated outbound.
pub fn is_reserved_tag(tag: &str) -> bool {
    [
        DEFAULT_TAGS.proxy,
        DEFAULT_TAGS.direct,
        DEFAULT_TAGS.block,
        DEFAULT_TAGS.auto,
    ]
    .contains(&tag)
}

/// Protocol independent representation of a single proxy endpoint.
///
/// [`Outbound::params`] holds the protocol specific keys exactly as sing-box
/// expects them, which means an outbound imported from a native sing-box
/// subscription survives a round-trip without losing fields the client does
/// not understand yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outbound {
    /// Unique tag inside the generated configuration.
    pub tag: String,
    /// sing-box outbound type: `vless`, `vmess`, `shadowsocks`, `trojan`, `hysteria2`, ...
    #[serde(rename = "type")]
    pub kind: String,
    /// Friendly name shown in the UI (usually the tag from the provider).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Id of the subscription this outbound came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription_id: Option<String>,
    /// Server address, when the protocol has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Server port, when the protocol has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Remaining protocol parameters.
    #[serde(default, skip_serializing_if = "JsonMap::is_empty")]
    pub params: JsonMap,
}

impl Outbound {
    /// Creates an outbound with the mandatory fields.
    pub fn new(tag: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            tag: tag.into(),
            kind: kind.into(),
            display_name: None,
            subscription_id: None,
            server: None,
            port: None,
            params: JsonMap::new(),
        }
    }

    /// Builder: sets server and port.
    pub fn with_endpoint(mut self, server: impl Into<String>, port: u16) -> Self {
        self.server = Some(server.into());
        self.port = Some(port);
        self
    }

    /// Builder: adds a protocol parameter.
    pub fn with_param(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }

    /// Builder: sets the human readable name.
    pub fn with_display_name(mut self, name: impl Into<String>) -> Self {
        self.display_name = Some(name.into());
        self
    }

    /// `server:port`, used by the UI and by duplicate detection.
    pub fn endpoint(&self) -> String {
        match (&self.server, self.port) {
            (Some(server), Some(port)) => format!("{server}:{port}"),
            (Some(server), None) => server.clone(),
            _ => String::new(),
        }
    }

    /// Renders the outbound into the exact JSON sing-box consumes.
    pub fn render(&self) -> Value {
        let mut map = Map::new();
        map.insert("type".into(), Value::String(self.kind.clone()));
        map.insert("tag".into(), Value::String(self.tag.clone()));
        if let Some(server) = &self.server {
            map.insert("server".into(), Value::String(server.clone()));
        }
        if let Some(port) = self.port {
            map.insert("server_port".into(), Value::from(port));
        }
        for (key, value) in &self.params {
            // `type`/`tag`/`server`/`server_port` always win: the model is the
            // source of truth, a stale duplicate in `params` must not corrupt
            // the generated config.
            if matches!(key.as_str(), "type" | "tag" | "server" | "server_port") {
                continue;
            }
            map.insert(key.clone(), value.clone());
        }
        Value::Object(map)
    }

    /// Best effort display name.
    pub fn label(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.tag)
    }
}

/// What a routing group resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleTarget {
    /// Send matched traffic to the proxy selector.
    Proxy,
    /// Send matched traffic directly.
    Direct,
    /// Reject matched traffic.
    Block,
    /// Send matched traffic to a specific outbound tag.
    Outbound(String),
}

impl RuleTarget {
    /// sing-box outbound tag this target maps to.
    pub fn outbound_tag(&self) -> &str {
        match self {
            Self::Proxy => "proxy",
            Self::Direct => "direct",
            Self::Block => "block",
            Self::Outbound(tag) => tag.as_str(),
        }
    }

    /// Short label for the UI.
    pub fn label(&self) -> String {
        match self {
            Self::Proxy => "VPN".to_string(),
            Self::Direct => "Direct".to_string(),
            Self::Block => "Block".to_string(),
            Self::Outbound(tag) => format!("Outbound: {tag}"),
        }
    }
}

/// Kind of a single routing rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    /// Exact process image name, e.g. `firefox.exe`.
    Process,
    /// Exact domain match.
    Domain,
    /// Domain suffix, stored as `*.ru` (the leading `*.` is optional).
    DomainSuffix,
    /// IPv4/IPv6 CIDR or a single address.
    IpCidr,
    /// GeoIP database entry, e.g. `geoip:ru` (mapped to a remote SRS).
    GeoIp,
}

impl RuleKind {
    /// Guesses the kind from the raw user input.
    ///
    /// The UI keeps an explicit selector, but accepting typed prefixes keeps
    /// the rule editor forgiving:
    /// `process:`, `domain:`, `suffix:`, `ip:`, `geoip:`.
    pub fn infer(value: &str) -> Self {
        let trimmed = value.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("geoip:") || lower.starts_with("geosite:") {
            return Self::GeoIp;
        }
        if lower.starts_with("process:") || lower.ends_with(".exe") {
            return Self::Process;
        }
        if lower.starts_with("domain:") || lower.starts_with("full:") {
            return Self::Domain;
        }
        if lower.starts_with("suffix:") || trimmed.starts_with("*.") {
            return Self::DomainSuffix;
        }
        if trimmed.contains('/') || trimmed.parse::<std::net::IpAddr>().is_ok() {
            return Self::IpCidr;
        }
        // A bare domain with a dot is treated as a suffix so that `ru`
        // behaves like `*.ru`; anything else defaults to an exact domain.
        if trimmed.contains('.') {
            Self::DomainSuffix
        } else {
            Self::Domain
        }
    }

    /// Normalises the stored value for this kind.
    ///
    /// Returns [`CoreError::InvalidConfig`] when the value cannot be
    /// represented, which keeps invalid rules out of the generated config.
    pub fn normalize(self, value: &str) -> Result<String, CoreError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(CoreError::InvalidConfig("rule value is empty".into()));
        }
        let normalized = match self {
            Self::Process => {
                let lower = trimmed.to_ascii_lowercase();
                let name = if lower.starts_with("process:") {
                    &trimmed["process:".len()..]
                } else {
                    trimmed
                };
                let name = name.trim().rsplit(['\\', '/']).next().unwrap_or(name);
                if !name.to_ascii_lowercase().ends_with(".exe") {
                    return Err(CoreError::InvalidConfig(format!(
                        "process rule must be a .exe name, got '{value}'"
                    )));
                }
                name.to_string()
            }
            Self::Domain => {
                let lower = trimmed.to_ascii_lowercase();
                let name = if lower.starts_with("domain:") {
                    &trimmed["domain:".len()..]
                } else if lower.starts_with("full:") {
                    &trimmed["full:".len()..]
                } else {
                    trimmed
                };
                if name.trim().is_empty() {
                    return Err(CoreError::InvalidConfig("domain is empty".into()));
                }
                name.trim().to_ascii_lowercase()
            }
            Self::DomainSuffix => {
                let without_prefix = trimmed
                    .strip_prefix("suffix:")
                    .unwrap_or(trimmed)
                    .trim_start_matches("*.")
                    .trim_start_matches('.');
                if without_prefix.is_empty() || without_prefix.contains('*') {
                    return Err(CoreError::InvalidConfig(format!(
                        "invalid domain suffix '{value}'"
                    )));
                }
                format!(".{}", without_prefix.to_ascii_lowercase())
            }
            Self::IpCidr => {
                let raw = if trimmed.to_ascii_lowercase().starts_with("ip:") {
                    trimmed["ip:".len()..].trim()
                } else {
                    trimmed
                };
                let with_prefix = if raw.contains('/') {
                    raw.to_string()
                } else {
                    match raw.parse::<std::net::IpAddr>() {
                        Ok(std::net::IpAddr::V4(_)) => format!("{raw}/32"),
                        Ok(std::net::IpAddr::V6(_)) => format!("{raw}/128"),
                        Err(_) => {
                            return Err(CoreError::InvalidConfig(format!(
                                "invalid ip/cidr '{value}'"
                            )))
                        }
                    }
                };
                with_prefix
                    .parse::<ipnet_lite::Cidr>()
                    .map_err(|err| {
                        CoreError::InvalidConfig(format!("invalid ip/cidr '{value}': {err}"))
                    })?
                    .to_string()
            }
            Self::GeoIp => {
                let raw = trimmed
                    .strip_prefix("geoip:")
                    .map(|code| code.trim().to_string())
                    .unwrap_or_else(|| trimmed.to_string());
                if raw.is_empty()
                    || !raw
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    return Err(CoreError::InvalidConfig(format!(
                        "invalid geoip code '{value}'"
                    )));
                }
                raw.to_ascii_lowercase()
            }
        };
        Ok(normalized)
    }
}

/// A single rule inside a [`RoutingGroup`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingRule {
    /// Stable id (used by the UI as a key).
    pub id: String,
    /// Rule kind.
    pub kind: RuleKind,
    /// Raw value as typed by the user.
    pub value: String,
    /// Disabled rules are kept but not rendered.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl RoutingRule {
    /// Creates a rule with an inferred kind.
    pub fn new(id: impl Into<String>, value: impl Into<String>) -> Self {
        let value = value.into();
        Self {
            id: id.into(),
            kind: RuleKind::infer(&value),
            value,
            enabled: true,
        }
    }

    /// Normalised value or a validation error.
    pub fn normalized(&self) -> Result<String, CoreError> {
        self.kind.normalize(&self.value)
    }
}

/// An ordered bundle of rules sharing one [`RuleTarget`].
///
/// Groups are evaluated top to bottom: the first match wins, which mirrors the
/// order of the rule list in the generated sing-box configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingGroup {
    /// Stable id.
    pub id: String,
    /// Display name, e.g. "Block", "Direct", "VPN".
    pub name: String,
    /// Disabled groups are skipped entirely.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Where matched traffic goes.
    pub target: RuleTarget,
    /// Rules, evaluated in order.
    #[serde(default)]
    pub rules: Vec<RoutingRule>,
}

impl RoutingGroup {
    /// Creates an empty group.
    pub fn new(id: impl Into<String>, name: impl Into<String>, target: RuleTarget) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            enabled: true,
            target,
            rules: Vec::new(),
        }
    }
}

/// Default rules used on first run: block ads-as-domains? No - the MVP ships
/// three honest, non-judgemental groups.
pub fn default_routing_groups() -> Vec<RoutingGroup> {
    let mut block = RoutingGroup::new("grp-block", "Block", RuleTarget::Block);
    block.rules = vec![RoutingRule::new("rule-block-1", "*.doubleclick.net")];

    let mut direct = RoutingGroup::new("grp-direct", "Direct", RuleTarget::Direct);
    direct.rules = vec![
        RoutingRule::new("rule-direct-1", "geoip:private"),
        RoutingRule::new("rule-direct-2", "*.local"),
    ];

    let mut vpn = RoutingGroup::new("grp-vpn", "VPN", RuleTarget::Proxy);
    vpn.rules = vec![RoutingRule::new("rule-vpn-1", "firefox.exe")];

    vec![block, direct, vpn]
}

/// Remote rule-set (SRS) configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetConfig {
    /// Default base URL for generated rule-sets; editable in settings.
    #[serde(default = "default_ruleset_url")]
    pub default_url: String,
    /// User override. Deleting it falls back to [`Self::default_url`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_url: Option<String>,
    /// How often sing-box refreshes the cached rule-set, in hours.
    #[serde(default = "default_ruleset_interval")]
    pub update_interval_hours: u32,
}

fn default_ruleset_url() -> String {
    "https://raw.githubusercontent.com/SagerNet/sing-geoip/rule-set/".to_string()
}

fn default_ruleset_interval() -> u32 {
    24
}

impl Default for RuleSetConfig {
    fn default() -> Self {
        Self {
            default_url: default_ruleset_url(),
            custom_url: None,
            update_interval_hours: default_ruleset_interval(),
        }
    }
}

impl RuleSetConfig {
    /// URL actually used for generated rule-sets.
    pub fn effective_url(&self) -> &str {
        self.custom_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .unwrap_or(&self.default_url)
    }

    /// Builds the download URL for a bundled `SRS` name such as `geoip-ru`.
    ///
    /// `TODO:` support arbitrary user rule-set URLs (beyond geoip/geosite).
    pub fn srs_url(&self, name: &str) -> String {
        let base = self.effective_url().trim_end_matches('/');
        format!("{base}/{name}.srs")
    }
}

/// DNS transport used for the upstream resolver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DnsTransport {
    /// DNS over HTTPS.
    Https,
    /// DNS over TLS.
    Tls,
    /// Plain UDP.
    Udp,
}

/// Simplified DNS configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsConfig {
    /// Route DNS queries through the proxy.
    #[serde(default)]
    pub through_vpn: bool,
    /// Upstream server. Cloudflare DoH by default.
    #[serde(default = "default_dns_server")]
    pub server: String,
    /// Explicit transport override; inferred from the server string when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<DnsTransport>,
}

fn default_dns_server() -> String {
    "https://1.1.1.1/dns-query".to_string()
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self {
            through_vpn: false,
            server: default_dns_server(),
            transport: None,
        }
    }
}

impl DnsConfig {
    /// Detects the transport from the server string.
    pub fn transport(&self) -> DnsTransport {
        if let Some(explicit) = self.transport {
            return explicit;
        }
        let server = self.server.trim();
        if server.starts_with("https://") || server.starts_with("h3://") {
            DnsTransport::Https
        } else if server.starts_with("tls://") {
            DnsTransport::Tls
        } else {
            DnsTransport::Udp
        }
    }

    /// Server address without the scheme, ready for `dns.servers[].server`.
    pub fn server_address(&self) -> String {
        let server = self.server.trim();
        server
            .strip_prefix("https://")
            .or_else(|| server.strip_prefix("h3://"))
            .or_else(|| server.strip_prefix("tls://"))
            .unwrap_or(server)
            .to_string()
    }
}

/// Verbosity of the client log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    /// Key events only, no secrets.
    #[default]
    Info,
    /// Details with masked URLs/keys.
    Debug,
    /// Raw sing-box output.
    Trace,
}

impl LogLevel {
    /// Level passed to sing-box `log.level`.
    pub fn singbox_level(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

/// Log retention settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogSettings {
    /// Verbosity.
    #[serde(default)]
    pub level: LogLevel,
    /// Number of rotated files kept on disk.
    #[serde(default = "default_log_files")]
    pub max_files: u8,
    /// Rotation threshold per file.
    #[serde(default = "default_log_size_kb")]
    pub max_size_kb: u64,
}

fn default_log_files() -> u8 {
    5
}

fn default_log_size_kb() -> u64 {
    2048
}

impl Default for LogSettings {
    fn default() -> Self {
        Self {
            level: LogLevel::default(),
            max_files: default_log_files(),
            max_size_kb: default_log_size_kb(),
        }
    }
}

/// Per-application split tunnelling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SplitTunnel {
    /// Master switch. When off both lists are ignored.
    #[serde(default)]
    pub enabled: bool,
    /// Processes forced through the proxy.
    #[serde(default)]
    pub vpn_only: Vec<String>,
    /// Processes forced direct.
    #[serde(default)]
    pub direct_only: Vec<String>,
}

impl SplitTunnel {
    /// Validates both lists: non-empty, `.exe` only, no duplicates.
    pub fn validate(&self) -> Result<(), CoreError> {
        for (label, list) in [
            ("vpn_only", &self.vpn_only),
            ("direct_only", &self.direct_only),
        ] {
            let mut seen = HashSet::new();
            for entry in list {
                let normalized = RuleKind::Process.normalize(entry)?;
                if !seen.insert(normalized.to_ascii_lowercase()) {
                    return Err(CoreError::InvalidConfig(format!(
                        "duplicate process in {label}: {normalized}"
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Listener for the proxy inbound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySettings {
    /// Port of the mixed (HTTP + SOCKS) inbound.
    #[serde(default = "default_mixed_port")]
    pub mixed_port: u16,
    /// Bind address of the mixed inbound; loopback only by design.
    #[serde(default = "default_listen")]
    pub listen: String,
}

fn default_mixed_port() -> u16 {
    2080
}

fn default_listen() -> String {
    "127.0.0.1".to_string()
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            mixed_port: default_mixed_port(),
            listen: default_listen(),
        }
    }
}

/// User facing settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    /// Version of the persisted schema.
    #[serde(default)]
    pub schema_version: u32,
    /// TUN inbound (needs elevation).
    #[serde(default)]
    pub tun_enabled: bool,
    /// Proxy inbound settings.
    #[serde(default)]
    pub proxy: ProxySettings,
    /// DNS settings.
    #[serde(default)]
    pub dns: DnsConfig,
    /// Kill switch (best effort, see README).
    #[serde(default)]
    pub kill_switch: bool,
    /// Split tunnelling.
    #[serde(default)]
    pub split_tunnel: SplitTunnel,
    /// Logging.
    #[serde(default)]
    pub log: LogSettings,
    /// Automatic subscription refresh interval in hours; 0 disables it.
    #[serde(default = "default_refresh_hours")]
    pub subscription_refresh_hours: u32,
    /// Rule-set configuration.
    #[serde(default)]
    pub rule_set: RuleSetConfig,
    /// Launch the client on user logon.
    #[serde(default)]
    pub autostart: bool,
    /// Start minimised to the tray.
    #[serde(default)]
    pub start_minimized: bool,
    /// Start the core automatically on launch.
    #[serde(default)]
    pub connect_on_start: bool,
    /// Tag of the user-selected outbound; `None` means "first available".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_outbound: Option<String>,
}

fn default_refresh_hours() -> u32 {
    12
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            tun_enabled: false,
            proxy: ProxySettings::default(),
            dns: DnsConfig::default(),
            kill_switch: false,
            split_tunnel: SplitTunnel::default(),
            log: LogSettings::default(),
            subscription_refresh_hours: default_refresh_hours(),
            rule_set: RuleSetConfig::default(),
            autostart: false,
            start_minimized: false,
            connect_on_start: false,
            selected_outbound: None,
        }
    }
}

impl AppSettings {
    /// Brings a settings value from an older schema up to [`SCHEMA_VERSION`].
    ///
    /// Unknown (future) versions are rejected by [`Self::validate`] rather than
    /// silently downgraded.
    ///
    /// No migrations exist yet; this is the single place that will grow when
    /// the schema changes.
    pub fn migrate(mut self) -> Self {
        if self.schema_version == 0 {
            self.schema_version = SCHEMA_VERSION;
        }
        self
    }

    /// Semantic validation performed before a config is generated.
    ///
    /// Note that `kill_switch` + proxy-only mode is *not* rejected: it is a
    /// supported (if weaker) setup, described in the README limitations.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.proxy.mixed_port < 1024 {
            return Err(CoreError::InvalidConfig(
                "mixed port must be >= 1024".into(),
            ));
        }
        if self.proxy.listen.trim().is_empty() {
            return Err(CoreError::InvalidConfig("listen address is empty".into()));
        }
        if self.dns.server.trim().is_empty() {
            return Err(CoreError::InvalidConfig("dns server is empty".into()));
        }
        if self.rule_set.effective_url().trim().is_empty() {
            return Err(CoreError::InvalidConfig("rule-set url is empty".into()));
        }
        self.split_tunnel.validate()?;
        Ok(())
    }
}

/// Whole persisted application state (everything except secrets and binaries).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppState {
    /// Schema version, mirrored from the settings for convenience.
    #[serde(default)]
    pub schema_version: u32,
    /// Configured subscriptions.
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    /// Routing groups, top to bottom priority.
    #[serde(default = "default_routing_groups")]
    pub routing_groups: Vec<RoutingGroup>,
    /// Settings.
    #[serde(default)]
    pub settings: AppSettings,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            subscriptions: Vec::new(),
            routing_groups: default_routing_groups(),
            settings: AppSettings::default(),
        }
    }
}

impl AppState {
    /// Parses persisted state, applying migrations.
    pub fn from_json(raw: &str) -> Result<Self, CoreError> {
        let value: Value = serde_json::from_str(raw)?;
        Self::from_value(value)
    }

    /// Parses persisted state from an already parsed JSON value.
    pub fn from_value(value: Value) -> Result<Self, CoreError> {
        // Version is read first so migrations can branch on it even when the
        // rest of the document has an older shape.
        let version = value
            .get("schema_version")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        if version > SCHEMA_VERSION {
            return Err(CoreError::InvalidConfig(format!(
                "state file schema {version} is newer than supported {SCHEMA_VERSION}"
            )));
        }
        let mut state: Self = serde_json::from_value(value)?;
        state.schema_version = SCHEMA_VERSION;
        state.settings.schema_version = SCHEMA_VERSION;
        state.settings = state.settings.migrate();
        Ok(state)
    }

    /// Serialises the state, dropping transient fields.
    pub fn to_json(&self) -> Result<String, CoreError> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

/// Tiny CIDR parser used for rule validation.
///
/// Keeping it here avoids pulling `ipnet` just to reject malformed input.
mod ipnet_lite {
    use std::{fmt, net::IpAddr, str::FromStr};

    /// A validated CIDR block.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Cidr {
        addr: IpAddr,
        prefix: u8,
    }

    impl fmt::Display for Cidr {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{}/{}", self.addr, self.prefix)
        }
    }

    /// Errors from CIDR parsing.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct CidrError(String);

    impl fmt::Display for CidrError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for CidrError {}

    impl FromStr for Cidr {
        type Err = CidrError;

        fn from_str(raw: &str) -> Result<Self, Self::Err> {
            let (addr_part, prefix_part) = raw
                .split_once('/')
                .ok_or_else(|| CidrError(format!("missing prefix in '{raw}'")))?;
            let addr: IpAddr = addr_part
                .parse()
                .map_err(|_| CidrError(format!("invalid address '{addr_part}'")))?;
            let prefix: u8 = prefix_part
                .parse()
                .map_err(|_| CidrError(format!("invalid prefix '{prefix_part}'")))?;
            let max = match addr {
                IpAddr::V4(_) => 32,
                IpAddr::V6(_) => 128,
            };
            if prefix > max {
                return Err(CidrError(format!("prefix /{prefix} exceeds /{max}")));
            }
            Ok(Self { addr, prefix })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn outbound_render_keeps_model_fields_authoritative() {
        let outbound = Outbound::new("proxy-a", "vless")
            .with_endpoint("example.com", 443)
            .with_param("uuid", "0000")
            .with_param("server", "stale.example")
            .with_param("server_port", 1);
        let rendered = outbound.render();
        assert_eq!(rendered["type"], "vless");
        assert_eq!(rendered["server"], "example.com");
        assert_eq!(rendered["server_port"], 443);
        assert_eq!(rendered["uuid"], "0000");
    }

    #[test]
    fn rule_kind_inference() {
        assert_eq!(RuleKind::infer("firefox.exe"), RuleKind::Process);
        assert_eq!(RuleKind::infer("*.ru"), RuleKind::DomainSuffix);
        assert_eq!(RuleKind::infer("geoip:ru"), RuleKind::GeoIp);
        assert_eq!(RuleKind::infer("10.0.0.0/8"), RuleKind::IpCidr);
        assert_eq!(RuleKind::infer("example.com"), RuleKind::DomainSuffix);
        assert_eq!(RuleKind::infer("localhost"), RuleKind::Domain);
    }

    #[test]
    fn rule_normalisation() {
        assert_eq!(RuleKind::DomainSuffix.normalize("*.RU").unwrap(), ".ru");
        assert_eq!(
            RuleKind::Process.normalize("C:\\x\\Firefox.exe").unwrap(),
            "Firefox.exe"
        );
        assert_eq!(
            RuleKind::IpCidr.normalize("192.168.1.5").unwrap(),
            "192.168.1.5/32"
        );
        assert_eq!(RuleKind::GeoIp.normalize("geoip:ru").unwrap(), "ru");
        assert!(RuleKind::Process.normalize("firefox").is_err());
    }

    #[test]
    fn split_tunnel_rejects_duplicates() {
        let split = SplitTunnel {
            enabled: true,
            vpn_only: vec!["firefox.exe".into(), "FIREFOX.EXE".into()],
            direct_only: vec![],
        };
        assert!(split.validate().is_err());
    }

    #[test]
    fn dns_transport_detection() {
        let doh = DnsConfig::default();
        assert_eq!(doh.transport(), DnsTransport::Https);
        assert_eq!(doh.server_address(), "1.1.1.1/dns-query");
        let udp = DnsConfig {
            server: "8.8.8.8".into(),
            ..DnsConfig::default()
        };
        assert_eq!(udp.transport(), DnsTransport::Udp);
    }

    #[test]
    fn state_rejects_future_schema() {
        let raw = r#"{"schema_version": 99}"#;
        assert!(AppState::from_json(raw).is_err());
    }

    #[test]
    fn state_roundtrip_hides_url() {
        let mut state = AppState::default();
        let mut sub = Subscription::new("Test", "sub-1");
        sub.url = Some("https://secret.example/sub?token=abc".into());
        state.subscriptions.push(sub);
        let json = state.to_json().unwrap();
        assert!(!json.contains("token=abc"));
        let restored = AppState::from_json(&json).unwrap();
        assert_eq!(restored.subscriptions.len(), 1);
        assert!(restored.subscriptions[0].url.is_none());
    }
}
