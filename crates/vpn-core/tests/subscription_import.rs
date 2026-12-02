//! Regression test for the subscription import path.
//!
//! Reproduces the shape of a real provider payload: a base64 list mixing
//! protocols, hysteria2 links with a trailing slash and port hopping, and a
//! REALITY node without an explicit uTLS fingerprint.

use base64::{engine::general_purpose::STANDARD, Engine};
use vpn_core::subscription::parse_with_userinfo;

const LINKS: &[&str] = &[
    "vless://11111111-2222-3333-4444-555555555555@a.example:443?security=reality&pbk=kR4ZJ0m1n2o3p4q5r6s7t8u9v0w1x2y3z4a5b6c7d8e9&sid=ab&fp=chrome&sni=www.example.com&flow=xtls-rprx-vision#NL%20reality",
    "vless://11111111-2222-3333-4444-555555555555@a2.example:443?security=tls&sni=a2.example&type=ws&path=%2Fws#NL%20ws",
    "hysteria2://auth@b.example:443/?sni=b.example&insecure=1#HY%20single",
    "hysteria2://auth@b2.example:443,8443/?sni=b2.example#HY%20hopping",
    "hysteria2://auth@b3.example:1000-2000/?sni=b3.example#HY%20range",
    "hysteria2://auth@b4.example:443?mport=20000-30000&sni=b4.example#HY%20mport",
    "trojan://secret@c.example:443?sni=c.example&alpn=h2%2Chttp%2F1.1#Trojan",
    "ss://YWVzLTI1Ni1nY206cGFzc3dvcmQ=@d.example:8388#SS",
];

#[test]
fn imports_the_whole_mixed_subscription_without_warnings() {
    let body = STANDARD.encode(LINKS.join("\n"));
    let parsed = parse_with_userinfo(&body, None).expect("subscription must parse");

    assert_eq!(parsed.outbounds.len(), LINKS.len());
    assert!(
        parsed.warnings.is_empty(),
        "unexpected warnings: {:?}",
        parsed.warnings
    );
}

#[test]
fn hysteria2_port_hopping_maps_to_server_ports() {
    let body = STANDARD.encode(LINKS.join("\n"));
    let parsed = parse_with_userinfo(&body, None).unwrap();

    let hopping = parsed
        .outbounds
        .iter()
        .find(|outbound| outbound.tag == "HY hopping")
        .expect("hopping node");
    let ports = hopping.params["server_ports"].as_array().unwrap();
    assert_eq!(ports[0], "443:443");
    assert_eq!(ports[1], "8443:8443");
    assert!(hopping.port.is_none(), "server_port must be omitted");

    let single = parsed
        .outbounds
        .iter()
        .find(|outbound| outbound.tag == "HY single")
        .expect("single node");
    assert_eq!(single.port, Some(443));
    assert!(single.params.get("server_ports").is_none());

    let range = parsed
        .outbounds
        .iter()
        .find(|outbound| outbound.tag == "HY range")
        .unwrap();
    assert_eq!(range.params["server_ports"][0], "1000:2000");
}

#[test]
fn reality_node_gets_utls_even_without_fp() {
    let body = STANDARD.encode(LINKS.join("\n"));
    let parsed = parse_with_userinfo(&body, None).unwrap();

    let reality = parsed
        .outbounds
        .iter()
        .find(|outbound| outbound.tag == "NL reality")
        .expect("reality node");
    assert_eq!(reality.params["tls"]["utls"]["enabled"], true);
    assert_eq!(reality.params["tls"]["reality"]["enabled"], true);
    assert_eq!(reality.params["tls"]["server_name"], "www.example.com");
    assert_eq!(reality.params["flow"], "xtls-rprx-vision");
}
