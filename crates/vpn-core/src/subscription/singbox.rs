//! Native sing-box JSON subscription support.
//!
//! Three shapes are accepted:
//! * a full configuration object (`{"outbounds": [...]}`);
//! * a bare array of outbounds;
//! * a single outbound object.
//!
//! Group outbounds (`selector`, `urltest`) and terminal outbounds
//! (`direct`, `block`, `dns`) are dropped: the client generates its own
//! groupings, and importing them would create dangling references.

use serde_json::Value;

use crate::{
    error::{CoreError, Result},
    model::{JsonMap, Outbound},
};

/// Outbound types that represent an actual proxy endpoint.
///
/// `TODO:` the list is intentionally a superset of the MVP protocols so that a
/// provider using e.g. `tuic` still imports instead of silently losing nodes.
const PROXY_TYPES: &[&str] = &[
    "vless",
    "vmess",
    "shadowsocks",
    "shadowsocksr",
    "trojan",
    "hysteria",
    "hysteria2",
    "tuic",
    "wireguard",
    "ssh",
    "anytls",
    "shadowtls",
    "tor",
    "http",
    "socks",
];

const IGNORED_TYPES: &[&str] = &["direct", "block", "dns", "selector", "urltest"];

/// Parsed native subscription.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParsedSingBox {
    /// Imported proxy outbounds.
    pub outbounds: Vec<Outbound>,
    /// Non-fatal problems.
    pub warnings: Vec<String>,
}

/// Parses a native sing-box JSON document.
pub fn parse(body: &str) -> Result<ParsedSingBox> {
    let value: Value = serde_json::from_str(body)?;
    parse_value(&value)
}

/// Parses an already decoded JSON value.
pub fn parse_value(value: &Value) -> Result<ParsedSingBox> {
    let mut parsed = ParsedSingBox::default();
    let list = match value {
        Value::Array(items) => items.clone(),
        Value::Object(map) => {
            if let Some(Value::Array(items)) = map.get("outbounds") {
                items.clone()
            } else if map.contains_key("type") {
                vec![value.clone()]
            } else {
                return Err(CoreError::UnsupportedFormat(
                    "sing-box JSON has no \"outbounds\" array".into(),
                ));
            }
        }
        _ => {
            return Err(CoreError::UnsupportedFormat(
                "sing-box JSON must be an object or an array".into(),
            ))
        }
    };

    for (index, item) in list.iter().enumerate() {
        let Some(map) = item.as_object() else {
            parsed
                .warnings
                .push(format!("outbounds[{index}] is not an object"));
            continue;
        };
        match convert_outbound(map, index) {
            Ok(Some(outbound)) => parsed.outbounds.push(outbound),
            Ok(None) => {}
            Err(err) => parsed.warnings.push(format!("outbounds[{index}]: {err}")),
        }
    }

    if parsed.outbounds.is_empty() {
        return Err(CoreError::EmptySubscription);
    }
    Ok(parsed)
}

fn convert_outbound(map: &JsonMap, index: usize) -> Result<Option<Outbound>> {
    let kind = map
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| CoreError::InvalidConfig("outbound without \"type\"".into()))?;

    if IGNORED_TYPES.contains(&kind) {
        return Ok(None);
    }
    if !PROXY_TYPES.contains(&kind) {
        return Err(CoreError::InvalidConfig(format!(
            "unsupported outbound type '{kind}'"
        )));
    }

    let tag = map
        .get("tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("{kind}-{index}"));

    let server = map
        .get("server")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let port = map
        .get("server_port")
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok());

    let mut params = map.clone();
    for key in ["type", "tag", "server", "server_port", "remarks", "remark"] {
        params.remove(key);
    }

    Ok(Some(Outbound {
        tag,
        kind: kind.to_string(),
        display_name: None,
        subscription_id: None,
        server,
        port,
        params,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_config() {
        let body = r#"{
            "outbounds": [
                {"type": "selector", "tag": "proxy", "outbounds": ["a"]},
                {"type": "vless", "tag": "a", "server": "a.example", "server_port": 443,
                 "uuid": "uuid-1", "tls": {"enabled": true}},
                {"type": "direct", "tag": "direct"}
            ]
        }"#;
        let parsed = parse(body).unwrap();
        assert_eq!(parsed.outbounds.len(), 1);
        assert_eq!(parsed.outbounds[0].tag, "a");
        assert_eq!(parsed.outbounds[0].port, Some(443));
        assert_eq!(parsed.outbounds[0].params["uuid"], "uuid-1");
        assert!(parsed.outbounds[0].params.get("tls").is_some());
    }

    #[test]
    fn parses_bare_array_and_generates_tags() {
        let body = r#"[{"type":"trojan","server":"t.example","server_port":443,"password":"x"}]"#;
        let parsed = parse(body).unwrap();
        assert_eq!(parsed.outbounds[0].tag, "trojan-0");
    }

    #[test]
    fn rejects_config_without_outbounds() {
        assert!(matches!(
            parse(r#"{"inbounds": []}"#),
            Err(CoreError::UnsupportedFormat(_))
        ));
    }

    #[test]
    fn warns_on_unknown_type() {
        let body = r#"[{"type":"vless","tag":"ok","server":"a","server_port":1,"uuid":"u"},{"type":"weird","tag":"x"}]"#;
        let parsed = parse(body).unwrap();
        assert_eq!(parsed.outbounds.len(), 1);
        assert_eq!(parsed.warnings.len(), 1);
    }
}
