//! Tauri 2 desktop shell wiring `secondbrain-core` to the `main` and `capture` windows.

pub mod commands;
pub mod geometry;

use std::sync::Mutex;
use std::time::Duration;

use chrono::Utc;
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::config::{
    ensure_default_categories_file, load_categories_file, AppSettings,
};
use secondbrain_core::store::Store;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;

use crate::commands::AppState;

const CAPTURE_SHORTCUT: &str = "CmdOrCtrl+Shift+Space";
const REMINDER_POLL_INTERVAL: Duration = Duration::from_secs(30);

fn toggle_capture_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("capture") {
        let is_visible = win.is_visible().unwrap_or(false);
        if is_visible {
            let _ = win.hide();
        } else {
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

/// Initializes `secondbrain-core`, global shortcut, system tray, reminder timer, and Tauri runtime.
pub fn run() {
    let paths = AppPaths::resolve(None).expect("failed to resolve application data directory");
    let store = Store::open(&paths).expect("failed to open local store");
    if let Ok(cat_path) = ensure_default_categories_file(&paths) {
        if let Ok(specs) = load_categories_file(&cat_path) {
            let _ = store.sync_categories(&specs);
        }
    }
    let settings = AppSettings::load(&paths).unwrap_or_default();

    let app_state = AppState {
        store: Mutex::new(store),
        paths,
        settings: Mutex::new(settings),
    };

    tauri::Builder::default()
        .manage(app_state)
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle_capture_window(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let _ = app.global_shortcut().register(CAPTURE_SHORTCUT);

            let capture_item = MenuItem::with_id(app, "capture", "Capture", true, None::<&str>)?;
            let quick_search_item =
                MenuItem::with_id(app, "quick-search", "Quick Search", true, None::<&str>)?;
            let show_main_item =
                MenuItem::with_id(app, "show-main", "Show Main Window", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[&capture_item, &quick_search_item, &show_main_item, &quit_item],
            )?;

            if let Some(icon) = app.default_window_icon().cloned() {
                let _ = TrayIconBuilder::new()
                    .icon(icon)
                    .menu(&menu)
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "capture" => toggle_capture_window(app),
                        "quick-search" => {
                            if let Some(win) = app.get_webview_window("main") {
                                let _ = win.show();
                                let _ = win.set_focus();
                                let _ = win.emit("open-command-palette", ());
                            }
                        }
                        "show-main" => {
                            if let Some(win) = app.get_webview_window("main") {
                                let _ = win.show();
                                let _ = win.set_focus();
                            }
                        }
                        "quit" => app.exit(0),
                        _ => {}
                    })
                    .build(app);
            }

            // Lightweight in-process reminder notification timer (no external daemon).
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(REMINDER_POLL_INTERVAL);
                let now = Utc::now();
                let due = {
                    let state = handle.state::<AppState>();
                    let Ok(store) = state.store.lock() else {
                        continue;
                    };
                    let list = store.list_due_to_fire(now).unwrap_or_default();
                    for n in &list {
                        let _ = store.mark_reminder_fired(&n.reminder_id, now);
                    }
                    list
                };
                for n in due {
                    let _ = handle
                        .notification()
                        .builder()
                        .title("SecondBrain Reminder")
                        .body(n.item_title)
                        .show();
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::list_items,
            commands::get_item_detail,
            commands::create_item_capture,
            commands::update_item,
            commands::delete_item,
            commands::attach_file,
            commands::get_attachment_preview,
            commands::open_attachment_in_os,
            commands::delete_attachment,
            commands::list_categories,
            commands::preview_category,
            commands::correct_item_category,
            commands::update_booking_fields,
            commands::search_items,
            commands::command_palette_search,
            commands::list_due_soon_reminders,
            commands::list_active_reminders,
            commands::create_reminder,
            commands::snooze_reminder,
            commands::dismiss_reminder,
            commands::get_settings,
            commands::save_settings,
            commands::test_model_connection,
            commands::reclassify_all_items,
            commands::export_backup_cmd,
            commands::import_backup_cmd,
            commands::hide_capture_window,
            commands::open_main_window,
            commands::save_window_geometry_cmd,
            commands::load_window_geometry_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SecondBrain desktop application");
}
