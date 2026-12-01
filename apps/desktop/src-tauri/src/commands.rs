//! Tauri commands: the only surface the webview can talk to.

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;
use vpn_backend::{
    logs::{Level, LogEntry},
    CoreBackend,
};
use vpn_core::model::{AppSettings, LogLevel, RoutingGroup, Subscription};

use crate::{
    elevate, service,
    state::{load_snapshots, AppState, SNAPSHOT_LIMIT},
};

type CmdResult<T> = Result<T, String>;

fn to_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Subscription row for the UI.
#[derive(Debug, Clone, Serialize)]
pub struct SubscriptionView {
    /// Id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Enabled flag.
    pub enabled: bool,
    /// Non-secret URL hint.
    pub url_hint: Option<String>,
    /// Detected format label.
    pub format: Option<String>,
    /// Last successful refresh (unix seconds).
    pub last_updated: Option<i64>,
    /// Traffic/expiry counters.
    pub userinfo: Option<vpn_core::model::SubscriptionUserInfo>,
    /// Number of nodes in the newest snapshot.
    pub outbound_count: usize,
    /// Last error message.
    pub last_error: Option<String>,
    /// Unix timestamps of the stored snapshots, newest last.
    pub history: Vec<i64>,
    /// Whether the URL is present in the Credential Manager.
    pub has_url: bool,
}

/// Outbound row for the server picker.
#[derive(Debug, Clone, Serialize)]
pub struct OutboundView {
    /// Unique tag.
    pub tag: String,
    /// Protocol.
    pub kind: String,
    /// Friendly name.
    pub label: String,
    /// `server:port`.
    pub endpoint: String,
    /// Owning subscription id.
    pub subscription_id: Option<String>,
    /// Whether this is the selected node.
    pub selected: bool,
}

/// Full state pushed to the UI.
#[derive(Debug, Clone, Serialize)]
pub struct UiSnapshot {
    /// Machine readable status.
    pub status: String,
    /// Human readable status.
    pub status_label: String,
    /// Error details, when the core failed.
    pub status_detail: Option<String>,
    /// Live traffic counters.
    pub traffic: vpn_backend::stats::TrafficSnapshot,
    /// Settings.
    pub settings: AppSettings,
    /// Subscriptions.
    pub subscriptions: Vec<SubscriptionView>,
    /// Routing groups in priority order.
    pub groups: Vec<RoutingGroup>,
    /// Available outbounds.
    pub outbounds: Vec<OutboundView>,
    /// Selected outbound tag.
    pub selected_outbound: Option<String>,
    /// Path of the generated config.
    pub config_path: String,
    /// Application data directory.
    pub data_dir: String,
    /// Whether the process is elevated.
    pub is_elevated: bool,
    /// `sing-box version` output, when known.
    pub core_version: Option<String>,
    /// Whether the user asked for the kill switch to be armed.
    pub kill_switch_active: bool,
    /// Schema version of the persisted state.
    pub schema_version: u32,
}

async fn build_snapshot(state: &AppState) -> UiSnapshot {
    let (settings, groups, outbounds, subscriptions) = {
        let data = state.data.lock().await;
        (
            data.model.settings.clone(),
            data.model.routing_groups.clone(),
            data.outbounds.clone(),
            data.model.subscriptions.clone(),
        )
    };

    let selected = settings.selected_outbound.clone();
    let outbound_views: Vec<OutboundView> = outbounds
        .iter()
        .map(|outbound| OutboundView {
            tag: outbound.tag.clone(),
            kind: outbound.kind.clone(),
            label: outbound.label().to_string(),
            endpoint: outbound.endpoint(),
            subscription_id: outbound.subscription_id.clone(),
            selected: selected.as_deref() == Some(outbound.tag.as_str()),
        })
        .collect();

    let subscription_views: Vec<SubscriptionView> = subscriptions
        .iter()
        .map(|subscription| SubscriptionView {
            id: subscription.id.clone(),
            name: subscription.name.clone(),
            enabled: subscription.enabled,
            url_hint: subscription.url_hint.clone(),
            format: subscription.format.map(|format| format.label().to_string()),
            last_updated: subscription.last_updated,
            userinfo: subscription.userinfo,
            outbound_count: subscription.outbound_count,
            last_error: subscription.last_error.clone(),
            history: load_snapshots(&state.paths, &subscription.id)
                .iter()
                .map(|snapshot| snapshot.created_at)
                .collect(),
            has_url: subscription.url.is_some() || secrets_has(&subscription.id),
        })
        .collect();

    let kill_switch_active = settings.kill_switch;
    let status = state.backend.status();
    let (code, detail) = match &status {
        vpn_backend::CoreStatus::Failed(reason) => ("failed", Some(reason.clone())),
        vpn_backend::CoreStatus::Stopped => ("stopped", None),
        vpn_backend::CoreStatus::Starting => ("starting", None),
        vpn_backend::CoreStatus::Running => ("running", None),
        vpn_backend::CoreStatus::Stopping => ("stopping", None),
    };

    UiSnapshot {
        status: code.to_string(),
        status_label: status.label().to_string(),
        status_detail: detail,
        traffic: state.backend.traffic().snapshot(),
        settings,
        subscriptions: subscription_views,
        groups,
        outbounds: outbound_views,
        selected_outbound: selected,
        config_path: state.paths.config_file.display().to_string(),
        data_dir: state.paths.root_display(),
        is_elevated: elevate::is_elevated(),
        core_version: state.core_version(),
        kill_switch_active,
        schema_version: vpn_core::SCHEMA_VERSION,
    }
}

fn secrets_has(subscription_id: &str) -> bool {
    crate::secrets::get_url(subscription_id)
        .map(|url| url.is_some())
        .unwrap_or(false)
}

/// Returns the whole UI state.
#[tauri::command]
pub async fn app_snapshot(state: State<'_, Arc<AppState>>) -> CmdResult<UiSnapshot> {
    Ok(build_snapshot(&state).await)
}

/// Adds a subscription and refreshes it immediately.
#[tauri::command]
pub async fn add_subscription(
    state: State<'_, Arc<AppState>>,
    name: String,
    url: String,
) -> CmdResult<UiSnapshot> {
    let subscription = service::add_subscription(&state, &name, &url)
        .await
        .map_err(to_error)?;
    if let Err(err) = service::refresh_subscription(&state, &subscription.id).await {
        // Surface the error in the row, not as a failed command: the
        // subscription itself was created successfully.
        let _ = err;
    }
    Ok(build_snapshot(&state).await)
}

/// Updates name/url of a subscription.
#[tauri::command]
pub async fn update_subscription(
    state: State<'_, Arc<AppState>>,
    id: String,
    name: Option<String>,
    url: Option<String>,
) -> CmdResult<UiSnapshot> {
    service::update_subscription(&state, &id, name, url)
        .await
        .map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Deletes a subscription.
#[tauri::command]
pub async fn remove_subscription(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<UiSnapshot> {
    service::remove_subscription(&state, &id)
        .await
        .map_err(to_error)?;
    service::restart_if_running(&state)
        .await
        .map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Enables/disables a subscription.
#[tauri::command]
pub async fn set_subscription_enabled(
    state: State<'_, Arc<AppState>>,
    id: String,
    enabled: bool,
) -> CmdResult<UiSnapshot> {
    {
        let mut data = state.data.lock().await;
        if let Some(subscription) = data
            .model
            .subscriptions
            .iter_mut()
            .find(|subscription| subscription.id == id)
        {
            subscription.enabled = enabled;
        }
        crate::state::rebuild_outbounds(&mut data, &state.paths);
        state.save(&data).map_err(to_error)?;
    }
    service::restart_if_running(&state)
        .await
        .map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Refreshes one subscription.
#[tauri::command]
pub async fn refresh_subscription(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<UiSnapshot> {
    service::refresh_subscription(&state, &id)
        .await
        .map_err(to_error)?;
    service::restart_if_running(&state).await.ok();
    Ok(build_snapshot(&state).await)
}

/// Refreshes every enabled subscription.
#[tauri::command]
pub async fn refresh_all_subscriptions(state: State<'_, Arc<AppState>>) -> CmdResult<UiSnapshot> {
    let failures = service::refresh_all(&state).await;
    if !failures.is_empty() {
        state.logs.client(
            Level::Warn,
            format!("{} subscription(s) failed to refresh", failures.len()),
            LogLevel::Info,
        );
    }
    service::restart_if_running(&state).await.ok();
    Ok(build_snapshot(&state).await)
}

/// Persists settings and applies them to the running core.
#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    settings: AppSettings,
) -> CmdResult<UiSnapshot> {
    settings.validate().map_err(to_error)?;
    {
        let mut data = state.data.lock().await;
        data.model.settings = settings.clone();
        state.save(&data).map_err(to_error)?;
    }

    state.backend.set_log_level(settings.log.level);
    state.backend.set_kill_switch(settings.kill_switch);

    let autolaunch = app.autolaunch();
    let autostart_result = if settings.autostart {
        autolaunch.enable()
    } else {
        autolaunch.disable()
    };
    if let Err(err) = autostart_result {
        state.logs.client(
            Level::Warn,
            format!("cannot change the autostart entry: {err}"),
            settings.log.level,
        );
    }

    service::restart_if_running(&state)
        .await
        .map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Replaces the routing groups (order = priority).
#[tauri::command]
pub async fn save_groups(
    state: State<'_, Arc<AppState>>,
    groups: Vec<RoutingGroup>,
) -> CmdResult<UiSnapshot> {
    for group in &groups {
        for rule in &group.rules {
            rule.normalized().map_err(to_error)?;
        }
    }
    {
        let mut data = state.data.lock().await;
        data.model.routing_groups = groups;
        state.save(&data).map_err(to_error)?;
    }
    service::restart_if_running(&state)
        .await
        .map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Selects the active outbound.
#[tauri::command]
pub async fn select_outbound(
    state: State<'_, Arc<AppState>>,
    tag: String,
) -> CmdResult<UiSnapshot> {
    service::select_outbound(&state, &tag)
        .await
        .map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Starts the core.
#[tauri::command]
pub async fn start_core(state: State<'_, Arc<AppState>>) -> CmdResult<UiSnapshot> {
    service::start_core(&state).await.map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Stops the core.
#[tauri::command]
pub async fn stop_core(state: State<'_, Arc<AppState>>) -> CmdResult<UiSnapshot> {
    service::stop_core(&state).await.map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Starts or stops the core depending on the current state.
#[tauri::command]
pub async fn toggle_core(state: State<'_, Arc<AppState>>) -> CmdResult<UiSnapshot> {
    service::toggle(&state).await.map_err(to_error)?;
    Ok(build_snapshot(&state).await)
}

/// Returns the pretty-printed configuration without writing it.
#[tauri::command]
pub async fn dry_run(state: State<'_, Arc<AppState>>) -> CmdResult<String> {
    service::dry_run(&state).await.map_err(to_error)
}

/// Returns the newest log entries.
#[tauri::command]
pub async fn get_logs(
    state: State<'_, Arc<AppState>>,
    limit: Option<usize>,
) -> CmdResult<Vec<LogEntry>> {
    Ok(state.logs.tail(limit.unwrap_or(400).min(2000)))
}

/// Clears the in-memory log buffer.
#[tauri::command]
pub async fn clear_logs(state: State<'_, Arc<AppState>>) -> CmdResult<()> {
    state.logs.clear();
    Ok(())
}

/// Snapshot history of one subscription.
#[tauri::command]
pub async fn subscription_history(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CmdResult<Vec<i64>> {
    Ok(load_snapshots(&state.paths, &id)
        .iter()
        .map(|snapshot| snapshot.created_at)
        .take(SNAPSHOT_LIMIT)
        .collect())
}

/// Opens the application data directory in Explorer.
#[tauri::command]
pub async fn open_data_dir(state: State<'_, Arc<AppState>>) -> CmdResult<()> {
    let path = state.paths.root_display();
    std::process::Command::new("explorer")
        .arg(&path)
        .spawn()
        .map_err(|err| format!("cannot open Explorer: {err}"))?;
    Ok(())
}

/// Reports whether the process is elevated.
#[tauri::command]
pub async fn is_elevated() -> CmdResult<bool> {
    Ok(elevate::is_elevated())
}

/// Relaunches the client with a UAC prompt.
#[tauri::command]
pub async fn request_elevation(app: AppHandle) -> CmdResult<bool> {
    let accepted = elevate::relaunch_elevated().map_err(to_error)?;
    if accepted {
        app.exit(0);
    }
    Ok(accepted)
}

/// Resolves the state directory (used by the settings screen).
#[tauri::command]
pub async fn data_dir(state: State<'_, Arc<AppState>>) -> CmdResult<String> {
    Ok(state.paths.root_display())
}

/// `true` when the URL of a subscription is stored in the Credential Manager.
#[tauri::command]
pub async fn has_stored_url(state: State<'_, Arc<AppState>>, id: String) -> CmdResult<bool> {
    let _ = &state;
    Ok(secrets_has(&id))
}

/// Returns the subscriptions without the full snapshot (lightweight polling).
#[tauri::command]
pub async fn list_subscriptions(state: State<'_, Arc<AppState>>) -> CmdResult<Vec<Subscription>> {
    let mut data = state.data.lock().await;
    for subscription in &mut data.model.subscriptions {
        subscription.url = None;
    }
    Ok(data.model.subscriptions.clone())
}
