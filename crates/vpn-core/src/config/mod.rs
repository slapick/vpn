//! sing-box configuration generator.
//!
//! The generator is a pure function: `(outbounds, groups, settings) -> JSON`.
//! It applies the routing priority defined by the UI (split-tunnel lists first,
//! then groups top to bottom) and validates its own output before handing it
//! to the backend, so a broken config never reaches the core process.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use crate::{
    error::{CoreError, Result},
    model::{AppSettings, DnsTransport, Outbound, RoutingGroup, RuleTarget, DEFAULT_TAGS},
};

/// Loopback ranges used for `geoip:private`.
///
/// sing-box ships a built-in `geoip:private` database, but it is part of the
/// legacy GeoIP support that recent releases deprecate. Emitting the CIDRs
/// keeps the behaviour identical without a network dependency.
const PRIVATE_CIDRS: &[&str] = &[
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
];

/// Clash API endpoint used by the client for live traffic statistics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClashApi {
    /// Loopback port.
    pub port: u16,
    /// Shared secret. Only visible to the local process tree.
    pub secret: String,
}

impl ClashApi {
    /// Creates the endpoint description.
    pub fn new(port: u16, secret: impl Into<String>) -> Self {
        Self {
            port,
            secret: secret.into(),
        }
    }

    /// Base URL of the controller.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

/// Everything the generator needs.
#[derive(Debug, Clone)]
pub struct ConfigOptions<'a> {
    /// Merged outbounds.
    pub outbounds: &'a [Outbound],
    /// Routing groups, highest priority first.
    pub groups: &'a [RoutingGroup],
    /// User settings.
    pub settings: &'a AppSettings,
    /// Clash API endpoint for statistics.
    pub clash_api: ClashApi,
}

/// Generates the full sing-box configuration.
pub fn generate(options: &ConfigOptions<'_>) -> Result<Value> {
    options.settings.validate()?;
    if options.outbounds.is_empty() {
        return Err(CoreError::InvalidConfig(
            "no outbounds: add a subscription first".into(),
        ));
    }

    let tags: HashSet<&str> = options
        .outbounds
        .iter()
        .map(|outbound| outbound.tag.as_str())
        .collect();
    for reserved in [
        DEFAULT_TAGS.proxy,
        DEFAULT_TAGS.direct,
        DEFAULT_TAGS.block,
        DEFAULT_TAGS.auto,
    ] {
        if tags.contains(reserved) {
            return Err(CoreError::InvalidConfig(format!(
                "outbound tag '{reserved}' is reserved by the client"
            )));
        }
    }

    let outbounds = build_outbounds(options)?;
    let (rules, rule_sets) = build_routing(options)?;

    let mut config = Map::new();
    config.insert(
        "log".into(),
        json!({
            "level": options.settings.log.level.singbox_level(),
            "timestamp": true,
        }),
    );
    config.insert("dns".into(), build_dns(options)?);
    config.insert("inbounds".into(), Value::Array(build_inbounds(options)?));
    config.insert("outbounds".into(), Value::Array(outbounds));

    let mut route = Map::new();
    route.insert("rules".into(), Value::Array(rules));
    if !rule_sets.is_empty() {
        route.insert("rule_set".into(), Value::Array(rule_sets));
    }
    route.insert("final".into(), json!(DEFAULT_TAGS.proxy));
    route.insert("auto_detect_interface".into(), json!(true));
    config.insert("route".into(), Value::Object(route));

    config.insert(
        "experimental".into(),
        json!({
            "clash_api": {
                "external_controller": format!("127.0.0.1:{}", options.clash_api.port),
                "secret": options.clash_api.secret,
            },
            "cache_file": { "enabled": true },
        }),
    );

    let config = Value::Object(config);
    validate(&config)?;
    Ok(config)
}

/// Generates and pretty-prints the configuration (dry-run support).
pub fn generate_pretty(options: &ConfigOptions<'_>) -> Result<String> {
    let value = generate(options)?;
    Ok(serde_json::to_string_pretty(&value)?)
}

fn build_outbounds(options: &ConfigOptions<'_>) -> Result<Vec<Value>> {
    let node_tags: Vec<String> = options
        .outbounds
        .iter()
        .map(|outbound| outbound.tag.clone())
        .collect();

    // "auto" is a valid default: the selector then follows the latency probe.
    let default_tag = options
        .settings
        .selected_outbound
        .clone()
        .filter(|tag| tag == DEFAULT_TAGS.auto || node_tags.iter().any(|node| node == tag))
        .or_else(|| node_tags.first().cloned())
        .ok_or_else(|| CoreError::InvalidConfig("no outbound to select".into()))?;

    let mut selector_targets = vec![DEFAULT_TAGS.auto.to_string()];
    selector_targets.extend(node_tags.iter().cloned());

    let mut outbounds = Vec::with_capacity(options.outbounds.len() + 4);
    outbounds.push(json!({
        "type": "selector",
        "tag": DEFAULT_TAGS.proxy,
        "outbounds": selector_targets,
        "default": default_tag,
        "interrupt_exist_connections": false,
    }));
    outbounds.push(json!({
        "type": "urltest",
        "tag": DEFAULT_TAGS.auto,
        "outbounds": node_tags,
        "url": "https://www.gstatic.com/generate_204",
        "interval": "5m",
        "tolerance": 50,
    }));
    for outbound in options.outbounds {
        outbounds.push(outbound.render());
    }
    outbounds.push(json!({ "type": "direct", "tag": DEFAULT_TAGS.direct }));
    outbounds.push(json!({ "type": "block", "tag": DEFAULT_TAGS.block }));
    Ok(outbounds)
}

fn build_inbounds(options: &ConfigOptions<'_>) -> Result<Vec<Value>> {
    let settings = options.settings;
    let mut inbounds = vec![json!({
        "type": "mixed",
        "tag": "mixed-in",
        "listen": settings.proxy.listen,
        "listen_port": settings.proxy.mixed_port,
    })];

    if settings.tun_enabled {
        inbounds.push(json!({
            "type": "tun",
            "tag": "tun-in",
            "address": ["172.19.0.1/30", "fdfe:dcba:9876::1/126"],
            "mtu": 9000,
            "auto_route": true,
            "strict_route": true,
            "stack": "gvisor",
        }));
    }
    Ok(inbounds)
}

fn build_dns(options: &ConfigOptions<'_>) -> Result<Value> {
    let dns = &options.settings.dns;
    let address = dns_server_address(dns.transport(), &dns.server);
    let detour = if dns.through_vpn {
        DEFAULT_TAGS.proxy
    } else {
        DEFAULT_TAGS.direct
    };

    // A bootstrap resolver is only needed when the upstream is a hostname
    // (DoH endpoints with a domain name). It always goes direct: resolving the
    // resolver through the tunnel would be circular.
    let mut servers = vec![json!({
        "tag": "upstream",
        "address": address,
        "detour": detour,
    })];
    if needs_bootstrap(&address) {
        servers.push(json!({
            "tag": "bootstrap",
            "address": "https://1.1.1.1/dns-query",
            "detour": DEFAULT_TAGS.direct,
        }));
        if let Some(server) = servers.first_mut() {
            if let Some(map) = server.as_object_mut() {
                map.insert("address_resolver".into(), json!("bootstrap"));
            }
        }
    }

    Ok(json!({
        "servers": servers,
        "final": "upstream",
        "strategy": "prefer_ipv4",
        "independent_cache": true,
    }))
}

/// Normalises the user supplied DNS server into a sing-box `address`.
fn dns_server_address(transport: DnsTransport, raw: &str) -> String {
    let trimmed = raw.trim();
    match transport {
        DnsTransport::Https => {
            if trimmed.starts_with("https://") || trimmed.starts_with("h3://") {
                trimmed.to_string()
            } else {
                format!("https://{trimmed}/dns-query")
            }
        }
        DnsTransport::Tls => {
            if trimmed.starts_with("tls://") {
                trimmed.to_string()
            } else {
                format!("tls://{trimmed}")
            }
        }
        DnsTransport::Udp => trimmed.to_string(),
    }
}

fn needs_bootstrap(address: &str) -> bool {
    let host = address
        .trim_start_matches("https://")
        .trim_start_matches("h3://")
        .trim_start_matches("tls://");
    let host = host
        .split(['/', '?'])
        .next()
        .unwrap_or(host)
        .trim_end_matches('/');
    host.parse::<std::net::IpAddr>().is_err()
}

/// Builds route rules and the referenced rule-sets.
fn build_routing(options: &ConfigOptions<'_>) -> Result<(Vec<Value>, Vec<Value>)> {
    let mut rules = Vec::new();
    let mut rule_set_defs: Vec<Value> = Vec::new();
    let mut seen_rule_sets: HashSet<String> = HashSet::new();

    // 1. Split tunnelling wins over everything: it is an explicit, per-app
    //    instruction from the user.
    let split = &options.settings.split_tunnel;
    if split.enabled {
        if !split.direct_only.is_empty() {
            let names = normalize_processes(&split.direct_only)?;
            rules.push(json!({ "process_name": names, "outbound": DEFAULT_TAGS.direct }));
        }
        if !split.vpn_only.is_empty() {
            let names = normalize_processes(&split.vpn_only)?;
            rules.push(json!({ "process_name": names, "outbound": DEFAULT_TAGS.proxy }));
        }
    }

    // 2. Groups, top to bottom.
    for group in options.groups.iter().filter(|group| group.enabled) {
        let outbound = group.target.outbound_tag();
        if let RuleTarget::Outbound(tag) = &group.target {
            if !options
                .outbounds
                .iter()
                .any(|candidate| &candidate.tag == tag)
            {
                return Err(CoreError::InvalidConfig(format!(
                    "group '{}' points at unknown outbound '{}'",
                    group.name, tag
                )));
            }
        }

        let mut processes = Vec::new();
        let mut domains = Vec::new();
        let mut suffixes = Vec::new();
        let mut cidrs = Vec::new();
        let mut rule_sets = Vec::new();
        let mut seen: HashSet<(String, String)> = HashSet::new();

        for rule in group.rules.iter().filter(|rule| rule.enabled) {
            let value = rule.normalized()?;
            if !seen.insert((format!("{:?}", rule.kind), value.clone())) {
                continue;
            }
            match rule.kind {
                crate::model::RuleKind::Process => processes.push(value),
                crate::model::RuleKind::Domain => domains.push(value),
                crate::model::RuleKind::DomainSuffix => suffixes.push(value),
                crate::model::RuleKind::IpCidr => cidrs.push(value),
                crate::model::RuleKind::GeoIp => {
                    if value == "private" {
                        cidrs.extend(PRIVATE_CIDRS.iter().map(|cidr| cidr.to_string()));
                    } else {
                        let tag = format!("geoip-{value}");
                        if seen_rule_sets.insert(tag.clone()) {
                            rule_set_defs.push(build_rule_set(options, &tag)?);
                        }
                        rule_sets.push(tag);
                    }
                }
            }
        }

        if !processes.is_empty() {
            rules.push(json!({ "process_name": processes, "outbound": outbound }));
        }
        if !domains.is_empty() {
            rules.push(json!({ "domain": domains, "outbound": outbound }));
        }
        if !suffixes.is_empty() {
            rules.push(json!({ "domain_suffix": suffixes, "outbound": outbound }));
        }
        if !cidrs.is_empty() {
            rules.push(json!({ "ip_cidr": cidrs, "outbound": outbound }));
        }
        if !rule_sets.is_empty() {
            rules.push(json!({ "rule_set": rule_sets, "outbound": outbound }));
        }
    }

    Ok((rules, rule_set_defs))
}

fn build_rule_set(options: &ConfigOptions<'_>, tag: &str) -> Result<Value> {
    let rule_set = &options.settings.rule_set;
    let hours = rule_set.update_interval_hours.max(1);
    Ok(json!({
        "type": "remote",
        "tag": tag,
        "format": "binary",
        "url": rule_set.srs_url(tag),
        "download_detour": DEFAULT_TAGS.direct,
        "update_interval": format!("{hours}h"),
    }))
}

fn normalize_processes(list: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::with_capacity(list.len());
    for entry in list {
        out.push(crate::model::RuleKind::Process.normalize(entry)?);
    }
    Ok(out)
}

/// Structural validation of a generated configuration.
///
/// This is intentionally independent from [`generate`]: the dry-run preview
/// and the reload path both validate whatever JSON is about to be written.
pub fn validate(config: &Value) -> Result<()> {
    let root = config
        .as_object()
        .ok_or_else(|| CoreError::InvalidConfig("config must be an object".into()))?;

    for required in ["log", "dns", "inbounds", "outbounds", "route"] {
        if !root.contains_key(required) {
            return Err(CoreError::InvalidConfig(format!(
                "missing required section '{required}'"
            )));
        }
    }

    let outbounds = root["outbounds"]
        .as_array()
        .ok_or_else(|| CoreError::InvalidConfig("'outbounds' must be an array".into()))?;
    if outbounds.len() < 2 {
        return Err(CoreError::InvalidConfig(
            "at least one proxy and one direct outbound are required".into(),
        ));
    }

    let mut tags = HashSet::new();
    for outbound in outbounds {
        let tag = outbound
            .get("tag")
            .and_then(Value::as_str)
            .ok_or_else(|| CoreError::InvalidConfig("outbound without tag".into()))?;
        if !tags.insert(tag.to_string()) {
            return Err(CoreError::InvalidConfig(format!(
                "duplicate outbound tag '{tag}'"
            )));
        }
        if outbound.get("type").and_then(Value::as_str).is_none() {
            return Err(CoreError::InvalidConfig(format!(
                "outbound '{tag}' has no type"
            )));
        }
    }

    let route = root["route"]
        .as_object()
        .ok_or_else(|| CoreError::InvalidConfig("'route' must be an object".into()))?;
    let final_tag = route
        .get("final")
        .and_then(Value::as_str)
        .ok_or_else(|| CoreError::InvalidConfig("route.final is missing".into()))?;
    if !tags.contains(final_tag) {
        return Err(CoreError::InvalidConfig(format!(
            "route.final references unknown outbound '{final_tag}'"
        )));
    }

    if let Some(rules) = route.get("rules").and_then(Value::as_array) {
        for (index, rule) in rules.iter().enumerate() {
            let outbound = rule.get("outbound").and_then(Value::as_str);
            if let Some(outbound) = outbound {
                if !tags.contains(outbound) {
                    return Err(CoreError::InvalidConfig(format!(
                        "route.rules[{index}] references unknown outbound '{outbound}'"
                    )));
                }
            }
            let empty = [
                "process_name",
                "domain",
                "domain_suffix",
                "ip_cidr",
                "rule_set",
            ]
            .iter()
            .all(|key| {
                rule.get(*key)
                    .and_then(Value::as_array)
                    .map(Vec::is_empty)
                    .unwrap_or(true)
            });
            if empty {
                return Err(CoreError::InvalidConfig(format!(
                    "route.rules[{index}] has no match condition"
                )));
            }
        }
    }

    let inbounds = root["inbounds"]
        .as_array()
        .ok_or_else(|| CoreError::InvalidConfig("'inbounds' must be an array".into()))?;
    if inbounds.is_empty() {
        return Err(CoreError::InvalidConfig("no inbound enabled".into()));
    }
    for inbound in inbounds {
        if inbound.get("type").and_then(Value::as_str) == Some("tun")
            && inbound
                .get("address")
                .and_then(Value::as_array)
                .map(Vec::is_empty)
                .unwrap_or(true)
        {
            return Err(CoreError::InvalidConfig(
                "tun inbound has no address".into(),
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use crate::model::{RoutingGroup, RoutingRule, RuleTarget};
    use pretty_assertions::assert_eq;

    fn node(tag: &str) -> Outbound {
        Outbound::new(tag, "vless")
            .with_endpoint("a.example", 443)
            .with_param("uuid", "u")
    }

    fn options<'a>(
        outbounds: &'a [Outbound],
        groups: &'a [RoutingGroup],
        settings: &'a AppSettings,
    ) -> ConfigOptions<'a> {
        ConfigOptions {
            outbounds,
            groups,
            settings,
            clash_api: ClashApi::new(9090, "secret"),
        }
    }

    fn sample_groups() -> Vec<RoutingGroup> {
        let mut block = RoutingGroup::new("g1", "Block", RuleTarget::Block);
        block.rules = vec![RoutingRule::new("r1", "*.ads.example")];
        let mut direct = RoutingGroup::new("g2", "Direct", RuleTarget::Direct);
        direct.rules = vec![
            RoutingRule::new("r2", "geoip:ru"),
            RoutingRule::new("r3", "*.ru"),
        ];
        let mut vpn = RoutingGroup::new("g3", "VPN", RuleTarget::Proxy);
        vpn.rules = vec![RoutingRule::new("r4", "firefox.exe")];
        vec![block, direct, vpn]
    }

    #[test]
    fn generates_expected_skeleton() {
        let outbounds = vec![node("nl-1"), node("de-1")];
        let settings = AppSettings::default();
        let groups = sample_groups();
        let config = generate(&options(&outbounds, &groups, &settings)).unwrap();

        assert_eq!(config["log"]["level"], "info");
        assert_eq!(config["inbounds"][0]["type"], "mixed");
        assert_eq!(config["inbounds"].as_array().unwrap().len(), 1);
        assert_eq!(config["outbounds"][0]["type"], "selector");
        assert_eq!(config["outbounds"][0]["default"], "nl-1");
        assert_eq!(config["route"]["final"], "proxy");
        assert_eq!(config["experimental"]["clash_api"]["secret"], "secret");

        let rules = config["route"]["rules"].as_array().unwrap();
        // Block group first: order must follow the UI.
        assert_eq!(rules[0]["domain_suffix"][0], ".ads.example");
        assert_eq!(rules[0]["outbound"], "block");
    }

    #[test]
    fn geoip_maps_to_remote_rule_set() {
        let outbounds = vec![node("a")];
        let settings = AppSettings::default();
        let groups = sample_groups();
        let config = generate(&options(&outbounds, &groups, &settings)).unwrap();
        let rule_sets = config["route"]["rule_set"].as_array().unwrap();
        assert_eq!(rule_sets.len(), 1);
        assert_eq!(rule_sets[0]["tag"], "geoip-ru");
        assert_eq!(rule_sets[0]["format"], "binary");
        assert!(rule_sets[0]["url"]
            .as_str()
            .unwrap()
            .ends_with("/geoip-ru.srs"));
    }

    #[test]
    fn geoip_private_uses_cidrs() {
        let outbounds = vec![node("a")];
        let settings = AppSettings::default();
        let mut group = RoutingGroup::new("g", "Direct", RuleTarget::Direct);
        group.rules = vec![RoutingRule::new("r", "geoip:private")];
        let config = generate(&options(&outbounds, &[group], &settings)).unwrap();
        let rules = config["route"]["rules"].as_array().unwrap();
        let cidrs = rules[0]["ip_cidr"].as_array().unwrap();
        assert!(cidrs.iter().any(|cidr| cidr == "192.168.0.0/16"));
        assert!(config["route"].get("rule_set").is_none());
    }

    #[test]
    fn split_tunnel_has_priority() {
        let outbounds = vec![node("a")];
        let mut settings = AppSettings::default();
        settings.split_tunnel.enabled = true;
        settings.split_tunnel.vpn_only = vec!["firefox.exe".into()];
        settings.split_tunnel.direct_only = vec!["qbittorrent.exe".into()];
        let groups = sample_groups();
        let config = generate(&options(&outbounds, &groups, &settings)).unwrap();
        let rules = config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules[0]["process_name"][0], "qbittorrent.exe");
        assert_eq!(rules[0]["outbound"], "direct");
        assert_eq!(rules[1]["process_name"][0], "firefox.exe");
        assert_eq!(rules[1]["outbound"], "proxy");
    }

    #[test]
    fn tun_inbound_is_added_only_when_enabled() {
        let outbounds = vec![node("a")];
        let mut settings = AppSettings::default();
        settings.tun_enabled = true;
        let config = generate(&options(&outbounds, &[], &settings)).unwrap();
        let inbounds = config["inbounds"].as_array().unwrap();
        assert_eq!(inbounds.len(), 2);
        assert_eq!(inbounds[1]["type"], "tun");
        assert_eq!(inbounds[1]["auto_route"], true);
        assert_eq!(inbounds[1]["strict_route"], true);
    }

    #[test]
    fn auto_can_be_the_selector_default() {
        let outbounds = vec![node("a"), node("b")];
        let mut settings = AppSettings::default();
        settings.selected_outbound = Some("auto".to_string());
        let config = generate(&options(&outbounds, &[], &settings)).unwrap();
        assert_eq!(config["outbounds"][0]["default"], "auto");
        assert!(config["outbounds"][0]["outbounds"][0] == "auto");

        // A stale selection falls back to the first node.
        settings.selected_outbound = Some("gone".to_string());
        let config = generate(&options(&outbounds, &[], &settings)).unwrap();
        assert_eq!(config["outbounds"][0]["default"], "a");
    }

    #[test]
    fn empty_outbounds_is_an_error() {
        let settings = AppSettings::default();
        assert!(generate(&options(&[], &[], &settings)).is_err());
    }

    #[test]
    fn reserved_tag_is_rejected() {
        let outbounds = vec![node("proxy")];
        let settings = AppSettings::default();
        assert!(generate(&options(&outbounds, &[], &settings)).is_err());
    }

    #[test]
    fn disabled_groups_are_skipped() {
        let outbounds = vec![node("a")];
        let settings = AppSettings::default();
        let mut group = RoutingGroup::new("g", "Off", RuleTarget::Direct);
        group.enabled = false;
        group.rules = vec![RoutingRule::new("r", "*.example")];
        let config = generate(&options(&outbounds, &[group], &settings)).unwrap();
        assert!(config["route"]["rules"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dns_detour_follows_settings() {
        let outbounds = vec![node("a")];
        let mut settings = AppSettings::default();
        let config = generate(&options(&outbounds, &[], &settings)).unwrap();
        assert_eq!(config["dns"]["servers"][0]["detour"], "direct");
        assert_eq!(
            config["dns"]["servers"][0]["address"],
            "https://1.1.1.1/dns-query"
        );

        settings.dns.through_vpn = true;
        settings.dns.server = "8.8.8.8".into();
        let config = generate(&options(&outbounds, &[], &settings)).unwrap();
        assert_eq!(config["dns"]["servers"][0]["detour"], "proxy");
        assert_eq!(config["dns"]["servers"][0]["address"], "8.8.8.8");
    }

    #[test]
    fn validation_catches_dangling_references() {
        let bad = json!({
            "log": {},
            "dns": {},
            "inbounds": [{"type": "mixed", "tag": "in"}],
            "outbounds": [{"type": "direct", "tag": "direct"}],
            "route": {"final": "proxy", "rules": []},
        });
        assert!(validate(&bad).is_err());
    }

    #[test]
    fn custom_rule_set_url_is_used() {
        let outbounds = vec![node("a")];
        let mut settings = AppSettings::default();
        settings.rule_set.custom_url = Some("https://mirror.example/srs".into());
        let mut group = RoutingGroup::new("g", "Direct", RuleTarget::Direct);
        group.rules = vec![RoutingRule::new("r", "geoip:ru")];
        let config = generate(&options(&outbounds, &[group], &settings)).unwrap();
        assert_eq!(
            config["route"]["rule_set"][0]["url"],
            "https://mirror.example/srs/geoip-ru.srs"
        );
    }
}
