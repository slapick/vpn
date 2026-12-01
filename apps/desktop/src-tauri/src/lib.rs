//! Tauri application shell.

mod commands;
mod elevate;
mod paths;
mod secrets;
mod service;
mod state;
mod tray;

use std::{sync::Arc, time::Duration};

use tauri::{Manager, WindowEvent};
use vpn_backend::{logs::LogStore, process::SingBoxProcessBackend};
use vpn_core::model::LogLevel;

use crate::{paths::AppPaths, state::AppState};

/// Loopback port of the sing-box Clash API (traffic statistics, node switch).
const CLASH_PORT: u16 = 9090;

/// How often the background worker looks for due subscriptions.
const REFRESH_TICK: Duration = Duration::from_secs(600);

fn peek_log_settings(state_file: &std::path::Path) -> (u8, u64, LogLevel) {
    let fallback = (5u8, 2048u64, LogLevel::Info);
    let Ok(raw) = std::fs::read_to_string(state_file) else {
        return fallback;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return fallback;
    };
    let log = &value["settings"]["log"];
    (
        log["max_files"].as_u64().unwrap_or(5).clamp(1, 50) as u8,
        log["max_size_kb"]
            .as_u64()
            .unwrap_or(2048)
            .clamp(64, 102_400),
        serde_json::from_value::<LogLevel>(log["level"].clone()).unwrap_or(LogLevel::Info),
    )
}

/// Starts the desktop application.
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .compact()
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            let handle = app.handle().clone();
            let paths = AppPaths::resolve(&handle)?;
            let (max_files, max_size_kb, log_level) = peek_log_settings(&paths.state_file);

            let logs = Arc::new(
                LogStore::with_file(2_000, &paths.log_file, max_size_kb, max_files)
                    .unwrap_or_else(|_| LogStore::new(2_000)),
            );

            let clash_secret = uuid::Uuid::new_v4().simple().to_string();
            let backend =
                SingBoxProcessBackend::new(Arc::clone(&logs), CLASH_PORT, clash_secret.clone());
            backend.set_log_level(log_level);

            let core_binary = match service::resolve_core_binary(&handle) {
                Ok(binary) => binary,
                Err(err) => {
                    logs.client(vpn_backend::logs::Level::Error, format!("{err}"), log_level);
                    std::path::PathBuf::from("sing-box.exe")
                }
            };

            let http = reqwest::Client::builder()
                .user_agent("SlapVPN/0.1")
                .timeout(Duration::from_secs(30))
                .build()?;

            let state = AppState::load(
                paths,
                Arc::clone(&backend),
                Arc::clone(&logs),
                http,
                core_binary,
                CLASH_PORT,
                clash_secret,
            )?;

            app.manage(Arc::clone(&state));
            tray::setup(&handle, Arc::clone(&state))?;

            let bootstrap = Arc::clone(&state);
            let bootstrap_window = handle.clone();
            tauri::async_runtime::spawn(async move {
                let _ = backend.cleanup_stale_firewall_rules().await;
                let _ = service::probe_core(&bootstrap).await;

                {
                    let data = bootstrap.data.lock().await;
                    let settings = data.model.settings.clone();
                    drop(data);
                    bootstrap.logs.client(
                        vpn_backend::logs::Level::Info,
                        format!(
                            "SlapVPN {} started; core: {}; data: {}",
                            env!("CARGO_PKG_VERSION"),
                            bootstrap.core_binary.display(),
                            bootstrap.paths.root_display()
                        ),
                        settings.log.level,
                    );
                    if settings.start_minimized {
                        if let Some(window) = bootstrap_window.get_webview_window("main") {
                            let _ = window.hide();
                        }
                    }
                    if settings.connect_on_start {
                        if let Err(err) = service::start_core(&bootstrap).await {
                            bootstrap.logs.client(
                                vpn_backend::logs::Level::Error,
                                format!("auto-connect failed: {err}"),
                                settings.log.level,
                            );
                        }
                    }
                }
            });

            let refresher = Arc::clone(&state);
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(REFRESH_TICK).await;
                    service::refresh_due(&refresher).await;
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Closing the window keeps the tunnel alive in the tray.
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_snapshot,
            commands::add_subscription,
            commands::update_subscription,
            commands::remove_subscription,
            commands::set_subscription_enabled,
            commands::refresh_subscription,
            commands::refresh_all_subscriptions,
            commands::save_settings,
            commands::save_groups,
            commands::select_outbound,
            commands::start_core,
            commands::stop_core,
            commands::toggle_core,
            commands::dry_run,
            commands::get_logs,
            commands::clear_logs,
            commands::subscription_history,
            commands::open_data_dir,
            commands::is_elevated,
            commands::request_elevation,
            commands::data_dir,
            commands::has_stored_url,
            commands::list_subscriptions,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
