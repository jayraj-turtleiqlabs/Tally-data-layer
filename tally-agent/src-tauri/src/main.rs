// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use veebooks_tally_connector_lib::{
    spawn_auto_sync_loop, spawn_heartbeat_loop, AgentState, AgentStatus, AppSettings, CompanyItem,
    DeviceAuthPublicSession, SyncReminderState,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager, RunEvent, WindowEvent,
};

static IS_QUITTING: AtomicBool = AtomicBool::new(false);

const DEFAULT_TALLY_PORT: u16 = 9000;

fn validate_startup_config(tally_port: u16) -> Result<(), String> {
    veebooks_tally_connector_lib::tally_client::TallyEndpoint::new("127.0.0.1", tally_port)
        .map_err(|e| format!("Refusing to start: {e}"))?;
    Ok(())
}

#[tauri::command]
async fn get_companies(state: tauri::State<'_, Arc<AgentState>>) -> Result<Vec<CompanyItem>, String> {
    Ok(state.get_companies_cached().await)
}

#[tauri::command]
async fn refresh_companies(state: tauri::State<'_, Arc<AgentState>>) -> Result<Vec<CompanyItem>, String> {
    state.discover_and_merge_companies().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn initiate_company_connection(
    company_name: String,
    company_guid: Option<String>,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<DeviceAuthPublicSession, String> {
    state
        .start_company_device_login(&company_name, company_guid.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn poll_company_connection(
    company_name: String,
    company_guid: Option<String>,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<String, String> {
    state
        .poll_company_device_login(&company_name, company_guid.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sync_company(
    connection_id: String,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    let result = state.sync_company(&connection_id).await.map_err(|e| e.to_string())?;
    if result.success {
        Ok(())
    } else {
        Err(result.error_message.unwrap_or_else(|| "Sync failed. Please try again.".into()))
    }
}

#[tauri::command]
async fn reset_checkpoint(
    connection_id: String,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    state.reset_checkpoint_for_connection(&connection_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn full_resync_company(
    connection_id: String,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    let result = state.full_resync_company(&connection_id).await.map_err(|e| e.to_string())?;
    if result.success {
        Ok(())
    } else {
        Err(result.error_message.unwrap_or_else(|| "Full resync failed.".into()))
    }
}

#[tauri::command]
async fn disconnect_company(
    connection_id: String,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    state.disconnect_company(&connection_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_agent_status(state: tauri::State<'_, Arc<AgentState>>) -> Result<AgentStatus, String> {
    Ok(state.get_status().await)
}

#[tauri::command]
async fn initiate_device_login(
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<DeviceAuthPublicSession, String> {
    state
        .start_device_login()
        .await
        .map_err(|e| {
            let msg = format!("{}", e);
            log::error!("[initiate_device_login] Error: {}", msg);
            msg
        })
}

#[tauri::command]
async fn poll_device_login(
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<String, String> {
    state
        .poll_device_login()
        .await
        .map_err(|e| {
            let msg = format!("{}", e);
            log::error!("[poll_device_login] Error: {}", msg);
            msg
        })
}

#[tauri::command]
async fn cancel_device_login(
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    state.cancel_device_login().await;
    Ok(())
}

#[tauri::command]
async fn login_via_browser(
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<String, String> {
    state
        .login_via_browser()
        .await
        .map_err(|e| {
            let msg = format!("{}", e);
            log::error!("[login_via_browser] Error: {}", msg);
            msg
        })
}

#[tauri::command]
async fn sync_now(state: tauri::State<'_, Arc<AgentState>>) -> Result<(), String> {
    let result = state.sync_now().await.map_err(|e| e.to_string())?;
    if result.success {
        Ok(())
    } else {
        Err(result
            .error_message
            .unwrap_or_else(|| "Sync failed. Please try again.".into()))
    }
}

#[tauri::command]
async fn disconnect_agent(state: tauri::State<'_, Arc<AgentState>>) -> Result<(), String> {
    state.disconnect().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn show_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn get_app_settings(state: tauri::State<'_, Arc<AgentState>>) -> Result<AppSettings, String> {
    state.settings_store.load().map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_app_settings(
    settings: AppSettings,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    state.settings_store.save(&settings).map_err(|e| e.to_string())?;
    let _ = veebooks_tally_connector_lib::autostart::set_autostart_registered(settings.autostart_enabled);
    Ok(())
}

#[tauri::command]
async fn get_sync_reminder(state: tauri::State<'_, Arc<AgentState>>) -> Result<SyncReminderState, String> {
    Ok(state.get_sync_reminder().await)
}

#[tauri::command]
async fn dismiss_sync_reminder(
    snooze_minutes: Option<i64>,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    state.dismiss_sync_reminder(snooze_minutes).await
}

#[tauri::command]
async fn check_tally_status(state: tauri::State<'_, Arc<AgentState>>) -> Result<bool, String> {
    Ok(state.check_tally_reachable().await)
}

#[tauri::command]
async fn get_backup_path(state: tauri::State<'_, Arc<AgentState>>) -> Result<Option<String>, String> {
    let settings = state.settings_store.load().map_err(|e| e.to_string())?;
    Ok(settings.backup_path)
}

#[tauri::command]
async fn set_backup_path(
    path: Option<String>,
    state: tauri::State<'_, Arc<AgentState>>,
) -> Result<(), String> {
    let mut settings = state.settings_store.load().map_err(|e| e.to_string())?;
    settings.backup_path = path;
    state.settings_store.save(&settings).map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_backup_folder() -> Result<Option<String>, String> {
    let folder = rfd::AsyncFileDialog::new()
        .set_title("Choose Tally Backup Location")
        .pick_folder()
        .await;
    Ok(folder.map(|f| f.path().to_string_lossy().to_string()))
}

fn main() {
    let _ = veebooks_tally_connector_lib::logging::init_logging();

    let tally_port = std::env::var("TALLY_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_TALLY_PORT);

    log::info!(
        "VeeBooks Tally Connector v{} started (Tally port: {})",
        env!("CARGO_PKG_VERSION"),
        tally_port
    );

    if let Err(e) = validate_startup_config(tally_port) {
        log::error!("{e}");
        std::process::exit(1);
    }

    let is_autostart = std::env::args().any(|arg| arg == "--autostart" || arg == "--minimized");

    let agent_state = Arc::new(
        AgentState::new(tally_port).expect("Failed to initialize agent state"),
    );

    let state_for_setup = agent_state.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .manage(agent_state)
        .invoke_handler(tauri::generate_handler![
            get_companies,
            refresh_companies,
            initiate_company_connection,
            poll_company_connection,
            sync_company,
            reset_checkpoint,
            full_resync_company,
            disconnect_company,
            get_agent_status,
            initiate_device_login,
            poll_device_login,
            cancel_device_login,
            login_via_browser,
            sync_now,
            disconnect_agent,
            show_window,
            get_app_settings,
            update_app_settings,
            get_sync_reminder,
            dismiss_sync_reminder,
            check_tally_status,
            get_backup_path,
            set_backup_path,
            pick_backup_folder,
        ])
        .setup(move |app| {
            let show_i = MenuItem::with_id(app, "show", "Show VeeBooks Connector", true, None::<&str>)?;
            let sync_i = MenuItem::with_id(app, "sync", "Sync Now", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &sync_i, &quit_i])?;

            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .tooltip("VeeBooks Tally Connector")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.unminimize();
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "sync" => {
                        let state = app.state::<Arc<AgentState>>().inner().clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = state.sync_now().await;
                        });
                    }
                    "quit" => {
                        IS_QUITTING.store(true, Ordering::SeqCst);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.unminimize();
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    _ => {}
                })
                .build(app)?;

            // Store app handle for sync phase events
            {
                let handle = app.handle().clone();
                let state = state_for_setup.clone();
                tauri::async_runtime::spawn(async move {
                    state.set_app_handle(handle).await;
                });
            }

            // Start background loops
            spawn_heartbeat_loop(app.handle().clone(), state_for_setup.clone());
            spawn_auto_sync_loop(app.handle().clone(), state_for_setup.clone());

            if is_autostart {
                log::info!("[startup] Launched via autostart/minimized. Window initially kept hidden in tray.");
                let app_handle = app.handle().clone();
                let state_clone = state_for_setup.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    let reachable = state_clone.check_tally_reachable().await;
                    if !reachable {
                        log::warn!("[startup] Tally is offline on boot. Showing window with reminder.");
                        if let Some(w) = app_handle.get_webview_window("main") {
                            let _ = w.unminimize();
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                        let _ = app_handle.emit("tally-offline-detected", true);
                    }
                });
            } else {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.unminimize();
                    let _ = w.show();
                    let _ = w.set_focus();
                }
                let app_handle = app.handle().clone();
                let state_clone = state_for_setup.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    let reachable = state_clone.check_tally_reachable().await;
                    if !reachable {
                        let _ = app_handle.emit("tally-offline-detected", true);
                    }
                });
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let RunEvent::WindowEvent {
                label,
                event: win_event,
                ..
            } = event
            {
                if label == "main" {
                    match win_event {
                        WindowEvent::CloseRequested { api, .. } => {
                            if !IS_QUITTING.load(Ordering::SeqCst) {
                                api.prevent_close();
                                if let Some(w) = app_handle.get_webview_window("main") {
                                    let _ = w.hide();
                                }
                            }
                        }
                        WindowEvent::Resized(_) => {
                            if let Some(w) = app_handle.get_webview_window("main") {
                                if let Ok(true) = w.is_minimized() {
                                    let _ = w.hide();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        });
}
