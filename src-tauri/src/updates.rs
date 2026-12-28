//! In-app updates. The updater plugin reads `latest.json` from the project's GitHub releases (`plugins.updater` in
//! tauri.conf.json), checks the download's signature against the public key there, and replaces the app. Nothing downloads until
//! the user asks: `update_check` only looks, `update_install` downloads and installs, `update_restart` starts the new version.
//! These commands are not in commands.rs, so web access never gets them.
use crate::{commands::AppState, db};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

const AUTO: &str = "update_checks";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    /// What changed, from the changelog.
    pub notes: Option<String>,
}

/// The update found by the last check, kept so that installing does not look again.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

fn explain(e: &Error) -> &'static str {
    match e {
        Error::Minisign(_) | Error::Base64(_) | Error::SignatureUtf8(_) => "The download could not be verified, so nothing was installed.",
        Error::ReleaseNotFound | Error::Reqwest(_) | Error::Network(_) | Error::EmptyEndpoints => "Could not reach the release page. Try again later.",
        _ => "The update could not be installed here. Download it from GitHub instead.",
    }
}

#[tauri::command]
pub async fn update_check(app: AppHandle, pending: State<'_, Pending>) -> Result<Option<UpdateInfo>, String> {
    let found = app.updater().map_err(|e| explain(&e))?.check().await.map_err(|e| explain(&e))?;
    let info = found.as_ref().map(|u| UpdateInfo { version: u.version.clone(), current: u.current_version.clone(), notes: u.body.as_deref().map(str::trim).filter(|b| !b.is_empty()).map(str::to_owned) });
    *pending.0.lock().unwrap() = found;
    Ok(info)
}

/// Download and install what the last check found. The running app stays the old version until it restarts.
#[tauri::command]
pub async fn update_install(pending: State<'_, Pending>) -> Result<(), String> {
    let update = pending.0.lock().unwrap().clone().ok_or("Check for updates first.")?;
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| explain(&e))?;
    pending.0.lock().unwrap().take();
    Ok(())
}

#[tauri::command]
pub fn update_restart(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish, then restart.".into());
    }
    app.restart()
}

fn auto(conn: &rusqlite::Connection) -> bool {
    db::get_setting(conn, AUTO).ok().flatten().as_deref() != Some("0")
}

/// Whether the app looks for updates by itself. On unless switched off.
#[tauri::command(async)]
pub fn update_auto_get(state: State<AppState>) -> bool {
    auto(&state.reader.lock().unwrap())
}

#[tauri::command(async)]
pub fn update_auto_set(on: bool, state: State<AppState>) -> Result<(), String> {
    db::set_setting(&state.reader.lock().unwrap(), AUTO, if on { "1" } else { "0" }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_by_itself_unless_switched_off() {
        let c = db::open_in_memory().unwrap();
        assert!(auto(&c));
        db::set_setting(&c, AUTO, "0").unwrap();
        assert!(!auto(&c));
    }

    #[test]
    fn a_bad_signature_is_named_as_such() {
        assert!(explain(&Error::SignatureUtf8("x".into())).contains("verified"));
        assert!(explain(&Error::ReleaseNotFound).contains("reach"));
        assert!(explain(&Error::BinaryNotFoundInArchive).contains("GitHub"));
    }
}
