//! Prints a full sing-box configuration built from the defaults.
//!
//! Used by `scripts/smoke-test.ps1` to verify that the generated JSON is
//! accepted by the pinned sing-box binary:
//!
//! ```powershell
//! cargo run -q -p vpn-core --example generate_config | Out-File config.json
//! sing-box.exe check -c config.json
//! ```

#![allow(clippy::field_reassign_with_default)]

use vpn_core::{
    config::{generate, ClashApi, ConfigOptions},
    model::{default_routing_groups, AppSettings, LogLevel, Outbound},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let outbounds = vec![
        Outbound::new("Amsterdam", "vless")
            .with_endpoint("ams.example.com", 443)
            .with_param("uuid", "11111111-2222-3333-4444-555555555555")
            .with_param(
                "tls",
                serde_json::json!({"enabled": true, "server_name": "ams.example.com"}),
            ),
        Outbound::new("Direct-node", "trojan")
            .with_endpoint("trojan.example.com", 443)
            .with_param("password", "secret")
            .with_param("tls", serde_json::json!({"enabled": true})),
    ];

    // `--tun` switches the generated config to TUN mode so the smoke test can
    // validate both inbound shapes.
    let tun = std::env::args().any(|arg| arg == "--tun");

    let mut settings = AppSettings::default();
    settings.tun_enabled = tun;
    settings.dns.through_vpn = tun;
    settings.log.level = LogLevel::Info;
    settings.split_tunnel.enabled = true;
    settings.split_tunnel.vpn_only = vec!["firefox.exe".to_string()];
    settings.split_tunnel.direct_only = vec!["qbittorrent.exe".to_string()];

    let groups = default_routing_groups();
    let options = ConfigOptions {
        outbounds: &outbounds,
        groups: &groups,
        settings: &settings,
        clash_api: ClashApi::new(9090, "smoke-test-secret"),
    };

    let config = generate(&options)?;
    println!("{}", serde_json::to_string_pretty(&config)?);
    Ok(())
}
