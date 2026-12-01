//! System tray integration.

use std::sync::Arc;

use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Runtime,
};

use vpn_backend::CoreBackend;

use crate::{service, state::AppState};

/// Builds the tray icon and its menu.
pub fn setup<R: Runtime>(app: &AppHandle<R>, state: Arc<AppState>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open SlapVPN", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Connect", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &toggle, &separator, &quit])?;

    let state_for_menu = Arc::clone(&state);
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("SlapVPN")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "toggle" => {
                let state = Arc::clone(&state_for_menu);
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = service::toggle(&state).await {
                        state.logs.client(
                            vpn_backend::logs::Level::Error,
                            format!("tray toggle failed: {err}"),
                            vpn_core::model::LogLevel::Info,
                        );
                    }
                });
            }
            "quit" => {
                let state = Arc::clone(&state_for_menu);
                tauri::async_runtime::spawn(async move {
                    if state.backend.is_running() {
                        let _ = service::stop_core(&state).await;
                    }
                });
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

// The tray tooltip is intentionally static: the UI shows the live state and
// mutating the icon from a background task would race with the menu handlers.
