//! Share-link parsers: `vless://`, `vmess://`, `ss://`, `trojan://`,
//! `hysteria2://`.
//!
//! Links are decoded into [`Outbound`] values that carry the exact parameter
//! names sing-box expects. A single broken link never fails the whole
//! subscription: it is reported as a warning and skipped.

use base64::{
    engine::general_purpose::{
        GeneralPurpose, STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD,
    },
    Engine,
};
use serde_json::{json, Map, Value};

use crate::{
    error::{CoreError, Result},
    model::{JsonMap, Outbound},
};

/// Decodes base64 tolerating padding, URL-safe alphabet and embedded newlines.
pub fn decode_base64_text(input: &str) -> Result<String> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    let trimmed = cleaned.trim_end_matches('=');
    let engines: [&GeneralPurpose; 4] =
        [&STANDARD, &URL_SAFE, &STANDARD_NO_PAD, &URL_SAFE_NO_PAD];
    for engine in engines {
        if let Ok(bytes) = engine.decode(trimmed.as_bytes()) {
            if let Ok(text) = String::from_utf8(bytes) {
                return Ok(text);
            }
        }
    }
    // Last resort: padded input that only one of the engines accepts.
    for engine in engines {
        if let Ok(bytes) = engine.decode(cleaned.as_bytes()) {
            if let Ok(text) = String::from_utf8(bytes) {
                return Ok(text);
            }
        }
    }
    Err(CoreError::UnsupportedFormat(
        "payload is not valid base64".into(),
    ))
}

/// Parses a newline separated list of share links.
///
/// Returns the parsed outbounds plus warnings for skipped entries.
pub fn parse_links(text: &str) -> (Vec<Outbound>, Vec<String>) {
    let mut outbounds = Vec::new();
    let mut warnings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with("//")
            || line.starts_with('#') && !line.contains("://")
        {
            continue;
        }
        match parse_link(line) {
            Ok(outbound) => outbounds.push(outbound),
            Err(err) => warnings.push(format!("line {}: {err}", index + 1)),
        }
    }
    (outbounds, warnings)
}

/// Parses one share link.
pub fn parse_link(raw: &str) -> Result<Outbound> {
    let raw = raw.trim();
    let (scheme, rest) = raw
        .split_once("://")
        .ok_or_else(|| CoreError::InvalidLink {
            kind: "unknown".into(),
            reason: "missing scheme".into(),
        })?;
    let scheme = scheme.to_ascii_lowercase();
    match scheme.as_str() {
        "vless" => parse_vless(rest),
        "vmess" => parse_vmess(rest),
        "ss" => parse_shadowsocks(rest),
        "trojan" => parse_trojan(rest),
        "hysteria2" | "hy2" => parse_hysteria2(rest),
        other => Err(CoreError::InvalidLink {
            kind: other.to_string(),
            reason: "unsupported protocol".into(),
        }),
    }
}

// ---------------------------------------------------------------------------
// Link anatomy helpers
// ---------------------------------------------------------------------------

/// The three variable parts of a `scheme://authority?query#fragment` URL.
struct Tail<'a> {
    body: &'a str,
    query: Vec<(String, String)>,
    fragment: Option<String>,
}

fn split_tail(rest: &str) -> Tail<'_> {
    let (rest, fragment) = match rest.split_once('#') {
        Some((body, fragment)) => (body, Some(percent_decode(fragment))),
        None => (rest, None),
    };
    let (body, query) = match rest.split_once('?') {
        Some((body, query)) => (body, parse_query(query)),
        None => (rest, Vec::new()),
    };
    Tail {
        body,
        query,
        fragment,
    }
}

fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => (percent_decode(key), percent_decode(value)),
            None => (percent_decode(pair), String::new()),
        })
        .collect()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn param<'a>(query: &'a [(String, String)], key: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn split_host_port(authority: &str, kind: &str) -> Result<(String, u16)> {
    let authority = authority.trim();
    if authority.is_empty() {
        return Err(invalid(kind, "empty host"));
    }
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| invalid(kind, "unterminated IPv6 literal"))?;
        let port = tail.trim_start_matches(':');
        (host.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), port),
            None => return Err(invalid(kind, "missing port")),
        }
    };
    let port: u16 = port.parse().map_err(|_| invalid(kind, "invalid port"))?;
    if host.is_empty() || port == 0 {
        return Err(invalid(kind, "empty host or port"));
    }
    Ok((host, port))
}

fn invalid(kind: &str, reason: &str) -> CoreError {
    CoreError::InvalidLink {
        kind: kind.to_string(),
        reason: reason.to_string(),
    }
}

fn split_userinfo(body: &str) -> (Option<&str>, &str) {
    match body.rsplit_once('@') {
        Some((userinfo, host)) => (Some(userinfo), host),
        None => (None, body),
    }
}

fn tag_or_default(fragment: Option<&str>, scheme: &str, host: &str, port: u16) -> String {
    match fragment.map(str::trim).filter(|tag| !tag.is_empty()) {
        Some(tag) => tag.to_string(),
        None => format!("{scheme}-{host}:{port}"),
    }
}

// ---------------------------------------------------------------------------
// Protocol builders
// ---------------------------------------------------------------------------

fn apply_tls(outbound: &mut Outbound, enabled: bool, server_name: Option<&str>, insecure: bool) {
    if !enabled {
        return;
    }
    let mut tls = Map::new();
    tls.insert("enabled".into(), Value::Bool(true));
    if let Some(name) = server_name.filter(|name| !name.is_empty()) {
        tls.insert("server_name".into(), Value::String(name.to_string()));
    }
    if insecure {
        tls.insert("insecure".into(), Value::Bool(true));
    }
    outbound.params.insert("tls".into(), Value::Object(tls));
}

#[allow(clippy::too_many_arguments)]
fn apply_transport(
    outbound: &mut Outbound,
    network: Option<&str>,
    header_type: Option<&str>,
    path: Option<&str>,
    host: Option<&str>,
) {
    let network = network.unwrap_or("tcp").to_ascii_lowercase();
    let mut transport = Map::new();
    match network.as_str() {
        "ws" => {
            transport.insert("type".into(), Value::String("ws".into()));
            if let Some(path) = path {
                transport.insert("path".into(), Value::String(path.to_string()));
            }
            if let Some(host) = host {
                let mut headers = Map::new();
                headers.insert("Host".into(), Value::String(host.to_string()));
                transport.insert("headers".into(), Value::Object(headers));
            }
        }
        "grpc" => {
            transport.insert("type".into(), Value::String("grpc".into()));
            if let Some(service) = path.or(host) {
                transport.insert(
                    "service_name".into(),
                    Value::String(service.trim_matches('/').to_string()),
                );
            }
        }
        "http" | "h2" | "h2c" => {
            transport.insert("type".into(), Value::String("http".into()));
            if let Some(host) = host {
                transport.insert("host".into(), json!([host]));
            }
            if let Some(path) = path {
                transport.insert("path".into(), Value::String(path.to_string()));
            }
        }
        "quic" => {
            transport.insert("type".into(), Value::String("quic".into()));
        }
        _ => {
            // `tcp` with `header_type=http` is HTTP/1.1 obfuscation.
            if header_type
                .map(|value| value.eq_ignore_ascii_case("http"))
                .unwrap_or(false)
            {
                transport.insert("type".into(), Value::String("http".into()));
                if let Some(host) = host {
                    transport.insert("host".into(), json!([host]));
                }
                if let Some(path) = path {
                    transport.insert("path".into(), Value::String(path.to_string()));
                }
            } else {
                return;
            }
        }
    }
    if !transport.is_empty() {
        outbound
            .params
            .insert("transport".into(), Value::Object(transport));
    }
}

fn truthy(value: Option<&str>) -> bool {
    matches!(
        value,
        Some("1") | Some("true") | Some("TRUE") | Some("True")
    )
}

fn insert(outbound: &mut Outbound, key: &str, value: Value) {
    outbound.params.insert(key.to_string(), value);
}

// ---------------------------------------------------------------------------
// vless
// ---------------------------------------------------------------------------

fn parse_vless(rest: &str) -> Result<Outbound> {
    let tail = split_tail(rest);
    let (userinfo, authority) = split_userinfo(tail.body);
    let uuid = percent_decode(userinfo.ok_or_else(|| invalid("vless", "missing uuid"))?);
    if uuid.trim().is_empty() {
        return Err(invalid("vless", "empty uuid"));
    }
    let (host, port) = split_host_port(authority, "vless")?;
    let query = tail.query;
    let security = param(&query, "security").unwrap_or("none");
    let sni = param(&query, "sni").or_else(|| param(&query, "peer"));
    let transport_host = param(&query, "host");
    let path = param(&query, "path");
    let network = param(&query, "type");
    let header_type = param(&query, "headerType");

    let mut outbound = Outbound::new(
        tag_or_default(tail.fragment.as_deref(), "vless", &host, port),
        "vless",
    )
    .with_endpoint(host.clone(), port)
    .with_display_name(tag_or_default(
        tail.fragment.as_deref(),
        "vless",
        &host,
        port,
    ));
    insert(&mut outbound, "uuid", json!(uuid));

    if let Some(flow) = param(&query, "flow") {
        insert(&mut outbound, "flow", json!(flow));
    }

    let tls_enabled = matches!(security, "tls" | "xtls" | "reality");
    apply_tls(
        &mut outbound,
        tls_enabled,
        sni.or(transport_host).or(Some(&host)),
        truthy(param(&query, "allowInsecure")) || truthy(param(&query, "insecure")),
    );

    if let Some(fingerprint) = param(&query, "fp") {
        let utls = json!({ "enabled": true, "fingerprint": fingerprint });
        if let Some(tls) = outbound
            .params
            .get_mut("tls")
            .and_then(Value::as_object_mut)
        {
            tls.insert("utls".into(), utls);
        }
    }

    if security == "reality" {
        let public_key = param(&query, "pbk").unwrap_or_default();
        let short_id = param(&query, "sid").unwrap_or_default();
        if let Some(tls) = outbound
            .params
            .get_mut("tls")
            .and_then(Value::as_object_mut)
        {
            tls.insert(
                "reality".into(),
                json!({ "enabled": true, "public_key": public_key, "short_id": short_id }),
            );
        }
    }

    apply_transport(&mut outbound, network, header_type, path, transport_host);
    Ok(outbound)
}

// ---------------------------------------------------------------------------
// vmess
// ---------------------------------------------------------------------------

fn parse_vmess(rest: &str) -> Result<Outbound> {
    let tail = split_tail(rest);
    let decoded = decode_base64_text(tail.body)?;
    let value: Value = serde_json::from_str(&decoded)
        .map_err(|err| invalid("vmess", &format!("invalid json payload: {err}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| invalid("vmess", "payload is not an object"))?;

    let field = |key: &str| -> Option<String> {
        object.get(key).and_then(|value| match value {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
    };
    let host = field("add").ok_or_else(|| invalid("vmess", "missing \"add\""))?;
    let port: u16 = field("port")
        .ok_or_else(|| invalid("vmess", "missing \"port\""))?
        .parse()
        .map_err(|_| invalid("vmess", "invalid \"port\""))?;
    let uuid = field("id").ok_or_else(|| invalid("vmess", "missing \"id\""))?;
    let tag = field("ps")
        .filter(|tag| !tag.trim().is_empty())
        .unwrap_or_else(|| tag_or_default(tail.fragment.as_deref(), "vmess", &host, port));

    let mut outbound = Outbound::new(tag.clone(), "vmess")
        .with_endpoint(host.clone(), port)
        .with_display_name(tag);
    insert(&mut outbound, "uuid", json!(uuid));
    if let Some(alter_id) = field("aid") {
        if let Ok(alter_id) = alter_id.parse::<u32>() {
            insert(&mut outbound, "alter_id", json!(alter_id));
        }
    }
    if let Some(security) = field("scy") {
        if !security.is_empty() && security != "auto" {
            insert(&mut outbound, "security", json!(security));
        }
    }

    let tls = field("tls").unwrap_or_default();
    let sni = field("sni").filter(|value| !value.is_empty());
    apply_tls(
        &mut outbound,
        tls.eq_ignore_ascii_case("tls"),
        sni.as_deref().or(Some(&host)),
        false,
    );

    let network = field("net");
    let header_type = field("type");
    let path = field("path");
    let transport_host = field("host");
    apply_transport(
        &mut outbound,
        network.as_deref(),
        header_type.as_deref(),
        path.as_deref(),
        transport_host.as_deref().filter(|value| !value.is_empty()),
    );

    Ok(outbound)
}

// ---------------------------------------------------------------------------
// shadowsocks (SIP002)
// ---------------------------------------------------------------------------

fn parse_shadowsocks(rest: &str) -> Result<Outbound> {
    let tail = split_tail(rest);
    // SIP002 has two shapes:
    //   ss://base64(method:password)@host:port
    //   ss://base64(method:password@host:port)
    let (credentials, authority, host_hint) = match tail.body.rsplit_once('@') {
        Some((userinfo, authority)) => (percent_decode(userinfo), authority.to_string(), None),
        None => {
            let decoded = decode_base64_text(tail.body)?;
            let (userinfo, authority) = decoded
                .rsplit_once('@')
                .ok_or_else(|| invalid("ss", "payload has no host"))?;
            (
                userinfo.to_string(),
                authority.to_string(),
                Some(authority.to_string()),
            )
        }
    };
    let credentials = if host_hint.is_some() {
        credentials
    } else {
        match decode_base64_text(&credentials) {
            Ok(decoded) if decoded.contains(':') => decoded,
            _ => credentials,
        }
    };
    let (method, password) = credentials
        .split_once(':')
        .ok_or_else(|| invalid("ss", "missing method:password"))?;
    let (host, port) = split_host_port(&authority, "ss")?;

    let tag = tag_or_default(tail.fragment.as_deref(), "ss", &host, port);
    let mut outbound = Outbound::new(tag.clone(), "shadowsocks")
        .with_endpoint(host, port)
        .with_display_name(tag);
    insert(&mut outbound, "method", json!(method.trim()));
    insert(&mut outbound, "password", json!(password.trim()));
    // TODO: MVP does not translate SIP003 plugins (obfs-local / v2ray-plugin).
    Ok(outbound)
}

// ---------------------------------------------------------------------------
// trojan
// ---------------------------------------------------------------------------

fn parse_trojan(rest: &str) -> Result<Outbound> {
    let tail = split_tail(rest);
    let (userinfo, authority) = split_userinfo(tail.body);
    let password = percent_decode(userinfo.ok_or_else(|| invalid("trojan", "missing password"))?);
    if password.is_empty() {
        return Err(invalid("trojan", "empty password"));
    }
    let (host, port) = split_host_port(authority, "trojan")?;
    let query = tail.query;
    let sni = param(&query, "sni").or_else(|| param(&query, "peer"));
    let network = param(&query, "type");
    let header_type = param(&query, "headerType");
    let path = param(&query, "path");
    let transport_host = param(&query, "host");

    let tag = tag_or_default(tail.fragment.as_deref(), "trojan", &host, port);
    let mut outbound = Outbound::new(tag.clone(), "trojan")
        .with_endpoint(host.clone(), port)
        .with_display_name(tag);
    insert(&mut outbound, "password", json!(password));
    apply_tls(
        &mut outbound,
        true,
        sni.or(transport_host).or(Some(&host)),
        truthy(param(&query, "allowInsecure")) || truthy(param(&query, "insecure")),
    );
    apply_transport(&mut outbound, network, header_type, path, transport_host);
    Ok(outbound)
}

// ---------------------------------------------------------------------------
// hysteria2
// ---------------------------------------------------------------------------

fn parse_hysteria2(rest: &str) -> Result<Outbound> {
    let tail = split_tail(rest);
    let (userinfo, authority) = split_userinfo(tail.body);
    let auth = percent_decode(userinfo.ok_or_else(|| invalid("hysteria2", "missing auth"))?);
    let (host, port) = split_host_port(authority, "hysteria2")?;
    let query = tail.query;
    let sni = param(&query, "sni").or_else(|| param(&query, "peer"));

    let tag = tag_or_default(tail.fragment.as_deref(), "hysteria2", &host, port);
    let mut outbound = Outbound::new(tag.clone(), "hysteria2")
        .with_endpoint(host.clone(), port)
        .with_display_name(tag);
    insert(&mut outbound, "password", json!(auth));
    apply_tls(
        &mut outbound,
        true,
        sni.or(Some(&host)),
        truthy(param(&query, "insecure")),
    );
    if let Some(obfs) = param(&query, "obfs") {
        let obfs_password = param(&query, "obfs-password").unwrap_or_default();
        insert(
            &mut outbound,
            "obfs",
            json!({ "type": obfs, "password": obfs_password }),
        );
    }
    Ok(outbound)
}

/// Convenience: parses a link and reports whether it produced an outbound.
pub fn try_parse(raw: &str) -> Option<Outbound> {
    parse_link(raw).ok()
}

/// Renders an empty parameter map (used by tests to keep clippy quiet about
/// unused imports in feature combinations).
#[allow(dead_code)]
fn empty_params() -> JsonMap {
    JsonMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn vless() -> Outbound {
        parse_link("vless://uuid-1@a.example:443?type=ws&path=%2Fwspath&security=tls&sni=a.example&fp=chrome&host=cdn.example#NL%20%231").unwrap()
    }

    #[test]
    fn parses_vless_ws_tls() {
        let outbound = vless();
        assert_eq!(outbound.kind, "vless");
        assert_eq!(outbound.tag, "NL #1");
        assert_eq!(outbound.server.as_deref(), Some("a.example"));
        assert_eq!(outbound.params["uuid"], "uuid-1");
        assert_eq!(outbound.params["tls"]["enabled"], true);
        assert_eq!(outbound.params["tls"]["server_name"], "a.example");
        assert_eq!(outbound.params["tls"]["utls"]["fingerprint"], "chrome");
        assert_eq!(outbound.params["transport"]["type"], "ws");
        assert_eq!(outbound.params["transport"]["path"], "/wspath");
        assert_eq!(
            outbound.params["transport"]["headers"]["Host"],
            "cdn.example"
        );
    }

    #[test]
    fn parses_vless_reality() {
        let outbound = parse_link(
            "vless://uuid@r.example:443?security=reality&pbk=PUB&sid=ab&fp=firefox&sni=www.example",
        )
        .unwrap();
        assert_eq!(outbound.params["tls"]["reality"]["public_key"], "PUB");
        assert_eq!(outbound.params["tls"]["reality"]["short_id"], "ab");
    }

    #[test]
    fn parses_vmess() {
        let payload = json!({
            "v": "2", "ps": "VMess DE", "add": "vm.example", "port": "443",
            "id": "uuid-2", "aid": "0", "scy": "auto", "net": "ws",
            "type": "none", "host": "vm.example", "path": "/vm", "tls": "tls"
        });
        let link = format!("vmess://{}", STANDARD.encode(payload.to_string()));
        let outbound = parse_link(&link).unwrap();
        assert_eq!(outbound.tag, "VMess DE");
        assert_eq!(outbound.port, Some(443));
        assert_eq!(outbound.params["uuid"], "uuid-2");
        assert_eq!(outbound.params["alter_id"], 0);
        assert!(outbound.params.get("security").is_none());
        assert_eq!(outbound.params["transport"]["path"], "/vm");
    }

    #[test]
    fn parses_shadowsocks_sip002() {
        let credentials = STANDARD.encode("aes-256-gcm:secret");
        let link = format!("ss://{credentials}@ss.example:8388#SS%20Node");
        let outbound = parse_link(&link).unwrap();
        assert_eq!(outbound.kind, "shadowsocks");
        assert_eq!(outbound.params["method"], "aes-256-gcm");
        assert_eq!(outbound.params["password"], "secret");
        assert_eq!(outbound.tag, "SS Node");
    }

    #[test]
    fn parses_shadowsocks_legacy_form() {
        let blob = STANDARD.encode("aes-128-gcm:pass@ss.example:8388");
        let outbound = parse_link(&format!("ss://{blob}#Legacy")).unwrap();
        assert_eq!(outbound.server.as_deref(), Some("ss.example"));
        assert_eq!(outbound.port, Some(8388));
        assert_eq!(outbound.params["method"], "aes-128-gcm");
    }

    #[test]
    fn parses_trojan() {
        let outbound =
            parse_link("trojan://p%40ss@t.example:443?sni=t.example&type=grpc#T").unwrap();
        assert_eq!(outbound.params["password"], "p@ss");
        assert_eq!(outbound.params["transport"]["type"], "grpc");
        assert_eq!(outbound.params["tls"]["server_name"], "t.example");
    }

    #[test]
    fn parses_hysteria2_with_obfs() {
        let outbound = parse_link(
            "hysteria2://auth@h.example:8443?sni=h.example&insecure=1&obfs=salamander&obfs-password=xyz#H",
        )
        .unwrap();
        assert_eq!(outbound.params["password"], "auth");
        assert_eq!(outbound.params["tls"]["insecure"], true);
        assert_eq!(outbound.params["obfs"]["type"], "salamander");
        assert_eq!(outbound.params["obfs"]["password"], "xyz");
    }

    #[test]
    fn parses_ipv6_authority() {
        let outbound = parse_link("trojan://pw@[2001:db8::1]:443#v6").unwrap();
        assert_eq!(outbound.server.as_deref(), Some("2001:db8::1"));
        assert_eq!(outbound.port, Some(443));
    }

    #[test]
    fn base64_without_padding_is_accepted() {
        let decoded = decode_base64_text("dmxlc3M6Ly94").unwrap();
        assert_eq!(decoded, "vless://x");
    }

    #[test]
    fn bad_links_are_reported_not_panicked() {
        assert!(parse_link("vless://no-host-here").is_err());
        assert!(parse_link("ss://!!!!").is_err());
        assert!(parse_link("ftp://x").is_err());
    }

    #[test]
    fn list_parsing_skips_broken_lines() {
        let text = "vless://u@a.example:443#ok\n\ngarbage\n";
        let (outbounds, warnings) = parse_links(text);
        assert_eq!(outbounds.len(), 1);
        assert_eq!(warnings.len(), 1);
    }
}
