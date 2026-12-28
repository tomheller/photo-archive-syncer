mod backup;
mod albums;
mod calendar;
mod clip;
mod tagging;
mod export;
mod health;
mod media_class;
mod search;
mod web;
mod web_dispatch;
mod chats;
mod crypt15;
mod commands;
mod dates;
mod datereview;
mod db;
mod dedupe;
mod faces;
mod devices;
mod geo;
mod ingest;
mod keychain;
mod meta;
mod playback;
mod query;
mod restore;
mod secrets;
mod takeout;
mod thumbs;
mod updates;
mod whatsapp;

use tauri::Manager;

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Pending::default())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let state = match commands::AppState::new(dir) {
                Ok(s) => s,
                Err(e) => {
                    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                    // Not blocking_show: it waits for the main thread, which is this one.
                    app.webview_windows().values().for_each(|w| { let _ = w.hide(); });
                    app.dialog().message(format!("{e:#}")).title("Photo Archive Syncer cannot start").kind(MessageDialogKind::Error).show(|_| std::process::exit(1));
                    return Ok(());
                }
            };
            app.manage(state);
            app.manage(web::WebServer::default());
            web::autostart(app.handle());
            commands::watch_devices(app.handle().clone());
            commands::watch_inbox(app.handle().clone());
            {
                let db = app.state::<commands::AppState>().db_path.clone();
                std::thread::spawn(move || { let _ = commands::move_keys_to_keychain(&db); }); // may wait for an unlock prompt
            }
            {
                // A daily safety copy of the database, off the main thread so startup is never held up.
                let st = app.state::<commands::AppState>();
                let (db, lib) = (st.db_path.clone(), st.library.lock().unwrap().clone());
                std::thread::spawn(move || { let _ = backup::maybe_snapshot(&db, &lib); });
            }
            {
                // Libraries from before this existed: look at everything not classified yet, in the background.
                let st = app.state::<commands::AppState>();
                let (db, lib) = (st.db_path.clone(), st.library.lock().unwrap().clone());
                std::thread::spawn(move || {
                    if let Ok(mut c) = db::open(&db) {
                        let stop = std::sync::atomic::AtomicBool::new(false);
                        let _ = media_class::classify_pending(&mut c, &lib, &stop);
                        let _ = media_class::measure_pending(&mut c, &lib, &stop);
                        let _ = geo::geocode_pending(&mut c);
                    }
                });
            }
            Ok(())
        })
        // Files are read off the window's thread: a screen of thumbnails would otherwise stop scrolling until all are read.
        .register_asynchronous_uri_scheme_protocol("media", |ctx, req, done| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let range = req.headers().get("range").and_then(|v| v.to_str().ok());
                done.respond(commands::media_response(&app, req.uri().path(), range));
            });
        })
        .register_asynchronous_uri_scheme_protocol("thumb", |ctx, req, done| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || done.respond(commands::thumb_response(&app, req.uri().path())));
        })
        .invoke_handler(tauri::generate_handler![
            app_version,
            updates::update_check,
            updates::update_install,
            updates::update_restart,
            updates::update_auto_get,
            updates::update_auto_set,
            commands::library_info,
            commands::set_library,
            commands::get_sections,
            commands::get_items,
            commands::get_item_detail,
            commands::video_prepare,
            commands::set_favorite,
            commands::dates_guessed,
            commands::faces_scan,
            commands::media_class_set,
            commands::cleanup_overview,
            commands::on_this_day,
            commands::tags_status,
            commands::tags_set_auto,
            commands::tags_install,
            commands::tags_scan,
            commands::albums_list,
            commands::album_get,
            commands::album_create,
            commands::album_rename,
            commands::album_delete,
            commands::album_add,
            commands::album_remove,
            commands::album_set_cover,
            commands::health_check,
            commands::health_report,
            commands::calendar_candidates,
            commands::calendar_picks,
            commands::calendar_set_pick,
            commands::calendar_export,
            commands::export_zip,
            commands::map_clusters,
            commands::search_interpret,
            web::web_status,
            web::web_set,
            commands::people_list,
            commands::person_get,
            commands::person_rename,
            commands::person_set_hidden,
            commands::person_set_cover,
            commands::people_merge,
            commands::people_unmerge,
            commands::people_similar,
            commands::faces_move,
            commands::faces_stats,
            commands::faces_set_option,
            commands::faces_delete_all,
            commands::faces_split_off,
            commands::people_regroup,
            commands::dates_set,
            commands::set_trashed,
            commands::trash_stats,
            commands::delete_permanently,
            commands::removed_count,
            commands::removed_allow,
            commands::list_sources,
            commands::dup_scan,
            commands::dup_get_sensitivity,
            commands::dup_set_sensitivity,
            commands::dup_overview,
            commands::dup_group,
            commands::dup_merge,
            commands::dup_dismiss,
            commands::dup_merge_all_exact,
            commands::dup_undo,
            commands::trips_list,
            commands::trip_get,
            commands::trips_detect,
            commands::trips_mark_reviewed,
            commands::trip_rename,
            commands::trip_set_cover,
            commands::trip_set_locked,
            commands::trip_remove_items,
            commands::trip_add_items,
            commands::trips_merge,
            commands::trip_split,
            commands::trip_delete,
            commands::trips_get_settings,
            commands::trips_set_settings,
            commands::devices_list,
            commands::device_register,
            commands::device_rename,
            commands::source_set_owner,
            commands::device_set_roots,
            commands::device_set_since,
            commands::wa_backup_path,
            commands::device_fetch_wa_db,
            commands::device_sync,
            commands::takeout_status,
            commands::takeout_set_inbox,
            commands::takeout_set_auto,
            commands::takeout_import,
            commands::chats_overview,
            commands::chat_get,
            commands::chat_create,
            commands::chat_set_alias,
            commands::chat_set_hidden,
            commands::chats_assign,
            commands::chats_unassign,
            commands::chats_merge,
            commands::chat_delete,
            commands::chats_resolve,
            commands::settings_overview,
            commands::backup_now,
            commands::features_get,
            commands::features_set,
            commands::restore_options,
            commands::restore_start,
            commands::chats_resolve_backup,
            commands::wa_key_get,
            commands::wa_key_set,
            commands::wa_key_forget,
            commands::wa_key_test,
            commands::wa_key_save,
            commands::wa_key_verify,
            commands::wa_key_try,
            commands::device_test,
            commands::device_find_wa_backup,
            commands::onboarding_get,
            commands::onboarding_done,
            commands::import_folder,
            commands::cancel_job,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Photo Archive Syncer")
        .run(|app, event| {
            // Closing the window while an import runs: let it stop cleanly (the job is recorded as cancelled, staging is cleared)
            // instead of being cut off. Already imported files stay; the next import carries on from there.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = &event {
                let Some(state) = app.try_state::<commands::AppState>() else { return }; // it could not start
                if state.running.lock().unwrap().is_some() {
                    api.prevent_exit();
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        let st = handle.state::<commands::AppState>();
                        commands::stop_running_job(&st.running, std::time::Duration::from_secs(20));
                        handle.exit(0);
                    });
                }
            }
        });
}
