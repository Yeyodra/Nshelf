mod commands;
mod config;
mod mover;
mod state;
mod tray;
mod watcher;

use std::sync::Arc;

use tauri::{Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

use crate::state::{AppState, SharedState};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Logger sederhana
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .try_init();

    let cfg = config::load_config().unwrap_or_default();
    let activity = config::load_activity();
    let shared: SharedState = Arc::new(AppState::new(cfg, activity));

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .manage(shared.clone())
        .setup(move |app| {
            // Bikin tray
            tray::build(&app.handle())?;

            // Start semua rule yg enabled
            {
                let state = app.state::<SharedState>();
                let shared_inner: SharedState = state.inner().clone();
                let rules = shared_inner.config.read().rules.clone();
                let mut reg = shared_inner.watchers.lock();
                for r in rules {
                    if r.enabled {
                        if let Err(e) = reg.start(r.clone(), shared_inner.clone()) {
                            log::error!("Gagal start watcher {}: {}", r.name, e);
                        }
                    }
                }
            }

            // Handle start_hidden: cek flag --hidden / settings
            let start_hidden = {
                let state = app.state::<SharedState>();
                state.settings().start_hidden
                    || std::env::args().any(|a| a == "--hidden")
            };
            if let Some(win) = app.get_webview_window("main") {
                if !start_hidden {
                    let _ = win.show();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let minimize = window
                    .app_handle()
                    .try_state::<SharedState>()
                    .map(|s| s.settings().minimize_to_tray_on_close)
                    .unwrap_or(true);
                if minimize {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::get_activity,
            commands::get_status,
            commands::set_running,
            commands::save_rule,
            commands::delete_rule,
            commands::toggle_rule,
            commands::save_settings,
            commands::undo_activity,
            commands::dry_run,
            commands::run_now,
            commands::open_config_dir,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nshelf");
}
