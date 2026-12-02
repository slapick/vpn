//! Use-cases that combine the core crate, the backend and the file system.

use std::path::PathBuf;

use anyhow::{anyhow, bail, Context, Result};
use tauri::{AppHandle, Manager, Runtime};
use vpn_backend::{
    backend::{CoreBackend, CoreStartRequest},
    firewall,
    logs::Level,
};
use vpn_core::{
    config::{generate, ClashApi, ConfigOptions},
    model::{LogLevel, Subscription},
    subscription::{self, userinfo},
};

use crate::{
    elevate, secrets,
    state::{push_snapshot, rebuild_outbounds, AppState},
};

/// User agent sent to subscription servers.
const USER_AGENT: &str = "SlapVPN/0.1 (+https://github.com/slapick/vpn)";

/// Finds the bundled sing-box executable.
///
/// Order: environment override, install directory, resource directory, the
/// development path populated by `scripts/fetch-sing-box.ps1`.
pub fn resolve_core_binary<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(override_path) = std::env::var("VPN_SINGBOX_BIN") {
        candidates.push(PathBuf::from(override_path));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("sing-box.exe"));
        }
    }
    if let Ok(resource_dir) = app.path().resource_dir() {
        candidates.push(resource_dir.join("sing-box.exe"));
        candidates.push(resource_dir.join("binaries").join("sing-box.exe"));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join("sing-box-x86_64-pc-windows-msvc.exe"),
    );

    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    Err(anyhow!(
        "sing-box.exe not found. Run scripts/fetch-sing-box.ps1 (searched: {})",
        candidates
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// Downloads and parses one subscription, then stores the snapshot.
pub async fn refresh_subscription(state: &AppState, subscription_id: &str) -> Result<()> {
    let (url, name) = {
        let data = state.data.lock().await;
        let subscription = data
            .model
            .subscriptions
            .iter()
            .find(|subscription| subscription.id == subscription_id)
            .ok_or_else(|| anyhow!("subscription not found"))?;
        (subscription.url.clone(), subscription.name.clone())
    };
    let url = match url {
        Some(url) => url,
        None => secrets::get_url(subscription_id)?
            .ok_or_else(|| anyhow!("URL of '{name}' is missing from the Credential Manager"))?,
    };

    let log_level = {
        let data = state.data.lock().await;
        data.model.settings.log.level
    };

    state.logs.client(
        Level::Info,
        format!("refreshing subscription '{name}'"),
        log_level,
    );

    let result = fetch_and_parse(state, &url).await;
    match result {
        Ok(parsed) => {
            let mut data = state.data.lock().await;
            if let Some(subscription) = data
                .model
                .subscriptions
                .iter_mut()
                .find(|subscription| subscription.id == subscription_id)
            {
                subscription.format = Some(parsed.format);
                subscription.last_updated = Some(now_seconds());
                subscription.userinfo = parsed.userinfo;
                subscription.outbound_count = parsed.outbounds.len();
                subscription.last_error = None;
                subscription.url_hint = subscription::url_hint(&url);
            }
            let outbound_count = parsed.outbounds.len();
            push_snapshot(&state.paths, subscription_id, parsed.outbounds)?;
            rebuild_outbounds(&mut data, &state.paths);
            state.save(&data)?;
            state.logs.client(
                Level::Info,
                format!(
                    "'{name}': {outbound_count} outbounds, {} warnings",
                    parsed.warnings.len()
                ),
                log_level,
            );
            for warning in parsed.warnings.iter().take(20) {
                state.logs.client(Level::Warn, warning.clone(), log_level);
            }
            Ok(())
        }
        Err(err) => {
            let mut data = state.data.lock().await;
            if let Some(subscription) = data
                .model
                .subscriptions
                .iter_mut()
                .find(|subscription| subscription.id == subscription_id)
            {
                subscription.last_error = Some(err.to_string());
            }
            let _ = state.save(&data);
            drop(data);
            state.logs.client(
                Level::Error,
                format!("subscription '{name}' failed: {err}"),
                log_level,
            );
            Err(err)
        }
    }
}

async fn fetch_and_parse(state: &AppState, url: &str) -> Result<subscription::ParsedSubscription> {
    let response = state
        .http
        .get(url)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .context("subscription request failed")?;

    if !response.status().is_success() {
        bail!("subscription server returned HTTP {}", response.status());
    }

    let info = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|value| value.to_str().ok())
        .map(userinfo::parse);

    let body = response
        .text()
        .await
        .context("cannot read subscription body")?;
    Ok(subscription::parse_with_userinfo(&body, info)?)
}

/// Refreshes subscriptions whose interval has elapsed.
///
/// Called by the background worker every 10 minutes; failures are logged and
/// retried on the next tick.
pub async fn refresh_due(state: &AppState) {
    let due: Vec<String> = {
        let data = state.data.lock().await;
        let hours = data.model.settings.subscription_refresh_hours;
        if hours == 0 {
            Vec::new()
        } else {
            let now = now_seconds();
            data.model
                .subscriptions
                .iter()
                .filter(|subscription| subscription.enabled)
                .filter(|subscription| match subscription.last_updated {
                    Some(last) => now - last >= i64::from(hours) * 3600,
                    None => true,
                })
                .map(|subscription| subscription.id.clone())
                .collect()
        }
    };

    for id in due {
        let _ = refresh_subscription(state, &id).await;
    }
}

/// Refreshes every enabled subscription sequentially and returns the failures.
pub async fn refresh_all(state: &AppState) -> Vec<String> {
    let ids: Vec<(String, String)> = {
        let data = state.data.lock().await;
        data.model
            .subscriptions
            .iter()
            .filter(|subscription| subscription.enabled)
            .map(|subscription| (subscription.id.clone(), subscription.name.clone()))
            .collect()
    };
    let mut failures = Vec::new();
    for (id, name) in ids {
        if let Err(err) = refresh_subscription(state, &id).await {
            failures.push(format!("{name}: {err}"));
        }
    }
    failures
}

/// Generates the configuration, writes it to disk and returns the text.
pub async fn build_config(state: &AppState) -> Result<String> {
    let (outbounds, groups, settings) = {
        let data = state.data.lock().await;
        (
            data.outbounds.clone(),
            data.model.routing_groups.clone(),
            data.model.settings.clone(),
        )
    };

    if settings.tun_enabled && !elevate::is_elevated() {
        bail!("TUN mode requires administrator rights: restart the client as administrator first");
    }

    let options = ConfigOptions {
        outbounds: &outbounds,
        groups: &groups,
        settings: &settings,
        clash_api: ClashApi::new(state.clash_port, state.clash_secret.clone()),
    };
    let config = generate(&options)?;
    let text = serde_json::to_string_pretty(&config)?;
    tokio::fs::write(&state.paths.config_file, &text)
        .await
        .with_context(|| format!("cannot write {}", state.paths.config_file.display()))?;
    Ok(text)
}

/// Starts the core with a freshly generated configuration.
pub async fn start_core(state: &AppState) -> Result<()> {
    if state.backend.is_running() {
        return Ok(());
    }
    let _ = build_config(state).await?;

    let settings = {
        let data = state.data.lock().await;
        data.model.settings.clone()
    };

    state.backend.set_log_level(settings.log.level);
    state.backend.set_kill_switch(settings.kill_switch);
    state
        .backend
        .start(CoreStartRequest {
            binary: state.core_binary.clone(),
            config: state.paths.config_file.clone(),
            log_level: settings.log.level,
            tun: settings.tun_enabled,
        })
        .await?;

    if settings.kill_switch {
        arm_kill_switch(state, settings.log.level).await;
    }
    Ok(())
}

/// Stops the core, removing kill switch rules first so the machine is not left
/// without network access.
pub async fn stop_core(state: &AppState) -> Result<()> {
    let log_level = {
        let data = state.data.lock().await;
        data.model.settings.log.level
    };
    if let Err(err) = firewall::disable().await {
        state.logs.client(
            Level::Warn,
            format!("cannot remove kill switch rules: {err}"),
            log_level,
        );
    }
    state.backend.stop().await?;
    Ok(())
}

/// Restarts the core when it is running; used after settings changed.
pub async fn restart_if_running(state: &AppState) -> Result<()> {
    if !state.backend.is_running() {
        // Still regenerate the file so the dry-run view stays in sync.
        let _ = build_config(state).await;
        return Ok(());
    }
    stop_core(state).await?;
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    start_core(state).await
}

async fn arm_kill_switch(state: &AppState, log_level: LogLevel) {
    if !elevate::is_elevated() {
        state.logs.client(
            Level::Warn,
            "kill switch needs administrator rights and was not armed",
            log_level,
        );
        return;
    }
    match firewall::enable(&state.core_binary).await {
        Ok(()) => state
            .logs
            .client(Level::Info, "kill switch armed", log_level),
        Err(err) => state.logs.client(
            Level::Error,
            format!("kill switch could not be armed: {err}"),
            log_level,
        ),
    }
}

/// Applies the selected outbound without restarting the core when possible.
pub async fn select_outbound(state: &AppState, tag: &str) -> Result<()> {
    {
        let mut data = state.data.lock().await;
        let is_auto = tag == vpn_core::model::DEFAULT_TAGS.auto;
        if !is_auto && !data.outbounds.iter().any(|outbound| outbound.tag == tag) {
            bail!("unknown outbound '{tag}'");
        }
        data.model.settings.selected_outbound = Some(tag.to_string());
        state.save(&data)?;
    }

    if !state.backend.is_running() {
        return Ok(());
    }

    // Prefer the Clash API: switching through the selector does not drop the
    // tunnel, while a restart would.
    let url = format!("http://127.0.0.1:{}/proxies/proxy", state.clash_port);
    let response = state
        .http
        .put(url)
        .bearer_auth(&state.clash_secret)
        .json(&serde_json::json!({ "name": tag }))
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await;

    match response {
        Ok(response) if response.status().is_success() => Ok(()),
        Ok(response) => {
            // Fall back to a restart: the selector may not be ready yet.
            let _ = response;
            restart_if_running(state).await
        }
        Err(_) => restart_if_running(state).await,
    }
}

/// Builds the dry-run preview without touching the running core.
pub async fn dry_run(state: &AppState) -> Result<String> {
    let (outbounds, groups, settings) = {
        let data = state.data.lock().await;
        (
            data.outbounds.clone(),
            data.model.routing_groups.clone(),
            data.model.settings.clone(),
        )
    };
    let options = ConfigOptions {
        outbounds: &outbounds,
        groups: &groups,
        settings: &settings,
        clash_api: ClashApi::new(state.clash_port, state.clash_secret.clone()),
    };
    Ok(serde_json::to_string_pretty(&generate(&options)?)?)
}

/// Creates a subscription, storing the URL in the Credential Manager.
pub async fn add_subscription(state: &AppState, name: &str, url: &str) -> Result<Subscription> {
    let url = url.trim();
    if url.is_empty() {
        bail!("subscription URL is empty");
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("subscription URL must use http(s)");
    }

    let id = uuid::Uuid::new_v4().to_string();
    secrets::set_url(&id, url)?;

    let mut subscription = Subscription::new(name.trim(), id.clone());
    subscription.url = Some(url.to_string());
    subscription.url_hint = subscription::url_hint(url);

    {
        let mut data = state.data.lock().await;
        data.model.subscriptions.push(subscription.clone());
        state.save(&data)?;
    }
    Ok(subscription)
}

/// Deletes a subscription, its snapshots and its credential.
pub async fn remove_subscription(state: &AppState, id: &str) -> Result<()> {
    {
        let mut data = state.data.lock().await;
        data.model
            .subscriptions
            .retain(|subscription| subscription.id != id);
        let _ = std::fs::remove_file(state.paths.snapshot_file(id));
        rebuild_outbounds(&mut data, &state.paths);
        state.save(&data)?;
    }
    let _ = secrets::delete_url(id);
    Ok(())
}

/// Updates the stored URL and name, clearing the previous error.
pub async fn update_subscription(
    state: &AppState,
    id: &str,
    name: Option<String>,
    url: Option<String>,
) -> Result<()> {
    if let Some(url) = url.as_deref().map(str::trim).filter(|url| !url.is_empty()) {
        secrets::set_url(id, url)?;
    }
    let mut data = state.data.lock().await;
    if let Some(subscription) = data
        .model
        .subscriptions
        .iter_mut()
        .find(|subscription| subscription.id == id)
    {
        if let Some(name) = name {
            subscription.name = name;
        }
        if let Some(url) = url.filter(|url| !url.trim().is_empty()) {
            subscription.url_hint = subscription::url_hint(&url);
            subscription.url = Some(url);
            subscription.last_error = None;
        }
    }
    state.save(&data)?;
    Ok(())
}

/// Convenience wrapper used by the tray menu.
pub async fn toggle(state: &AppState) -> Result<bool> {
    if state.backend.is_running() {
        stop_core(state).await?;
        Ok(false)
    } else {
        start_core(state).await?;
        Ok(true)
    }
}

/// Probes the core binary version once and caches it.
pub async fn probe_core(state: &AppState) -> Option<String> {
    if let Some(version) = state.core_version() {
        return Some(version);
    }
    let version = vpn_backend::process::probe_binary(&state.core_binary)
        .await
        .ok()?;
    if let Ok(mut cache) = state.core_version.lock() {
        *cache = Some(version.clone());
    }
    Some(version)
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}
