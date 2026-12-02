//! Generates a sing-box configuration from a subscription payload on disk.
//!
//! Useful for debugging a provider: the client applies the same parser and the
//! same generator, so the produced JSON is exactly what sing-box would run.
//!
//! ```powershell
//! # subscription.txt = base64 list or native sing-box JSON
//! cargo run -q -p vpn-core --example generate_from_subscription -- subscription.txt > config.json
//! sing-box.exe check -c config.json
//! ```

#![allow(clippy::field_reassign_with_default)]

use vpn_core::{
    config::{generate, ClashApi, ConfigOptions},
    model::{AppSettings, LogLevel},
    subscription,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: generate_from_subscription <file>")?;
    let body = std::fs::read_to_string(&path)?;
    let parsed = subscription::parse(&body)?;

    for warning in &parsed.warnings {
        eprintln!("warning: {warning}");
    }
    eprintln!(
        "parsed {} outbounds ({:?})",
        parsed.outbounds.len(),
        parsed.format
    );

    let settings = AppSettings {
        log: vpn_core::model::LogSettings {
            level: LogLevel::Debug,
            ..Default::default()
        },
        ..Default::default()
    };
    let groups = vpn_core::model::default_routing_groups();
    let options = ConfigOptions {
        outbounds: &parsed.outbounds,
        groups: &groups,
        settings: &settings,
        clash_api: ClashApi::new(9090, "debug"),
    };

    println!("{}", serde_json::to_string_pretty(&generate(&options)?)?);
    Ok(())
}
