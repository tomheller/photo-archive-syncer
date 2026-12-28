//! Tauri commands, app state, job bookkeeping and the `thumb://` protocol.
//!
//! Commands are `#[tauri::command(async)]`: a plain `#[tauri::command]` runs on the window's own thread, and the whole
//! window stands still until it returns.

use crate::{backup, chats, crypt15, db, dedupe, devices, geo, ingest, query, restore, secrets, takeout, thumbs, whatsapp};
use rusqlite::Connection;
use serde::Serialize;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::http::{header, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub db_path: PathBuf,
    /// Read connection for UI queries (imports use their own writer connection).
    pub reader: Mutex<Connection>,
    /// A second one for what is on screen while scrolling (pages, thumbnails, originals), so a slow query elsewhere
    /// never holds up the grid.
    pub view: Mutex<Connection>,
    pub library: Mutex<PathBuf>,
    /// At most one import runs at a time: (job id, cancel flag).
    pub running: Mutex<Option<(i64, Arc<AtomicBool>)>>,
}

/// Where the library is, noted next to the database, so a lost or damaged database does not also lose that.
const LIBRARY_NOTE: &str = "library_path.txt";

impl AppState {
    pub fn new(app_data: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&app_data)?;
        let db_path = app_data.join("library.db");
        match db::copy_before_upgrade(&db_path) {
            Err(e) if !db::is_damaged(&e) => return Err(e.context("Could not keep a copy of the library before updating it")),
            _ => {} // a damaged one is handled below
        }
        let start = || -> anyhow::Result<Connection> {
            let c = db::open(&db_path)?;
            c.execute("UPDATE jobs SET state = 'interrupted', finished_at = strftime('%s','now') WHERE state IN ('queued','running')", [])?;
            db::get_setting(&c, "library_path")?;
            Ok(c)
        };
        let mut conn = match start() {
            Err(e) if db::is_damaged(&e) => {
                // Without this the app could not open at all, and so not offer to restore a backup either.
                let name = db::move_aside(&db_path)?;
                let c = start()?;
                db::set_setting(&c, restore::DAMAGED, &name)?;
                c
            }
            r => r?,
        };
        let noted = app_data.join(LIBRARY_NOTE);
        let library = match db::get_setting(&conn, "library_path")? {
            Some(p) => PathBuf::from(p),
            None if std::fs::read_to_string(&noted).is_ok_and(|p| std::path::Path::new(p.trim()).is_dir()) => {
                let p = std::fs::read_to_string(&noted)?.trim().to_string();
                db::set_setting(&conn, "library_path", &p)?;
                PathBuf::from(p)
            }
            None => {
                let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| app_data.clone());
                let p = home.join("Pictures").join("PhotoArchive");
                db::set_setting(&conn, "library_path", &p.to_string_lossy())?;
                p
            }
        };
        let _ = std::fs::write(&noted, library.to_string_lossy().as_bytes());
        // No job can be running at startup, so anything in staging is left over from a run that was killed.
        let _ = std::fs::remove_dir_all(library.join(".staging"));
        // The UI promises "removed after 30 days"; enforce it at startup.
        let _ = query::purge_expired(&mut conn, &library, 30);
        Ok(Self { reader: Mutex::new(db::open_reader(&db_path)?), view: Mutex::new(db::open_reader(&db_path)?), db_path, library: Mutex::new(library), running: Mutex::new(None) })
    }
}

type CmdResult<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    pub path: String,
    pub items: i64,
}

#[tauri::command(async)]
pub fn library_info(state: State<AppState>) -> CmdResult<LibraryInfo> {
    let items = query::count_items(&state.reader.lock().unwrap()).map_err(err)?;
    Ok(LibraryInfo { path: state.library.lock().unwrap().to_string_lossy().into_owned(), items })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    pub version: String,
    pub commit: String,
    /// Built from a working tree with uncommitted changes.
    pub dirty: bool,
    pub branch: String,
    /// UTC, ISO 8601.
    pub built_at: String,
    /// "release" or "debug".
    pub profile: String,
}

pub fn build_info() -> BuildInfo {
    BuildInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        commit: env!("PAS_GIT_COMMIT").to_string(),
        dirty: env!("PAS_GIT_DIRTY") == "true",
        branch: env!("PAS_GIT_BRANCH").to_string(),
        built_at: env!("PAS_BUILD_DATE").to_string(),
        profile: env!("PAS_PROFILE").to_string(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsOverview {
    pub build: BuildInfo,
    pub version: String,
    pub library_path: String,
    pub data_dir: String,
    pub items: i64,
    pub db_bytes: u64,
    pub backups: Vec<crate::backup::BackupInfo>,
    pub tools: Vec<ToolStatus>,
}
#[derive(Serialize)]
pub struct ToolStatus {
    pub name: String,
    pub found: bool,
    pub hint: String,
}

fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).any(|d| d.join(tool).is_file())
}

#[tauri::command(async)]
pub fn settings_overview(state: State<AppState>) -> CmdResult<SettingsOverview> {
    let lib = state.library.lock().unwrap().clone();
    let items = query::count_items(&state.reader.lock().unwrap()).map_err(err)?;
    let tools = vec![
        ToolStatus { name: "adb".into(), found: devices::find_adb().is_some(), hint: "Needed to sync Android phones. Install android-tools (adb).".into() },
        ToolStatus { name: "ffmpeg".into(), found: on_path("ffmpeg"), hint: "Needed for video thumbnails and details. Install ffmpeg.".into() },
        ToolStatus { name: "op".into(), found: on_path("op"), hint: "Only if you keep the WhatsApp backup key in 1Password (its command line tool).".into() },
        ToolStatus { name: "rclone".into(), found: on_path("rclone"), hint: "Only to fetch Google Takeout zips from Google Drive.".into() },
    ];
    Ok(SettingsOverview {
        build: build_info(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        library_path: lib.to_string_lossy().into_owned(),
        data_dir: state.db_path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        items,
        db_bytes: std::fs::metadata(&state.db_path).map(|m| m.len()).unwrap_or(0),
        backups: backup::list(&lib),
        tools,
    })
}

/// Snapshot the database and refresh the plain-text export of favorites, trips and chats.
#[tauri::command(async)]
pub fn backup_now(state: State<AppState>) -> CmdResult<backup::BackupInfo> {
    let lib = state.library.lock().unwrap().clone();
    let conn = state.reader.lock().unwrap();
    if restore::unfinished(&conn).is_some() {
        return Err("A restore was stopped half-way. Continue it first, then back up.".into());
    }
    if conn.query_row("SELECT count(*) FROM assets", [], |r| r.get::<_, i64>(0)).map_err(err)? == 0 {
        return Err("The library is empty, so there is nothing to back up.".into()); // it would replace the plain-text export with nothing
    }
    let b = backup::snapshot(&conn, &lib).map_err(err)?;
    backup::export_sidecar(&conn, &lib).map_err(err)?;
    Ok(b)
}

#[tauri::command(async)]
pub fn set_library(path: String, state: State<AppState>) -> CmdResult<()> {
    if state.running.lock().unwrap().is_some() {
        return Err("An import is running; wait for it to finish first.".into());
    }
    let p = PathBuf::from(&path);
    let old = state.library.lock().unwrap().clone();
    if !query::library_moved(&state.reader.lock().unwrap(), &old, &p).map_err(err)? {
        return Err(format!("Your photos are in {}. Close the app, move or copy that whole folder to its new place, then choose it here.", old.display()));
    }
    std::fs::create_dir_all(&p).map_err(err)?;
    db::set_setting(&state.reader.lock().unwrap(), "library_path", &path).map_err(err)?;
    if let Some(d) = state.db_path.parent() { let _ = std::fs::write(d.join(LIBRARY_NOTE), path.as_bytes()); }
    *state.library.lock().unwrap() = p;
    Ok(())
}

/// Optional parts of the app the user has switched on. Off by default.
#[derive(Debug, PartialEq, Serialize)]
pub struct Features {
    pub calendar: bool,
}

fn features(conn: &Connection) -> Features {
    Features { calendar: setting(conn, "feature_calendar").as_deref() == Some("1") }
}

#[tauri::command(async)]
pub fn features_get(state: State<AppState>) -> CmdResult<Features> {
    Ok(features(&state.reader.lock().unwrap()))
}

#[tauri::command(async)]
pub fn features_set(key: String, on: bool, state: State<AppState>) -> CmdResult<Features> {
    if key != "calendar" {
        return Err("Unknown feature.".into());
    }
    let conn = state.reader.lock().unwrap();
    db::set_setting(&conn, "feature_calendar", if on { "1" } else { "0" }).map_err(err)?;
    Ok(features(&conn))
}

#[derive(Debug, Serialize)]
pub struct Onboarding {
    /// Nothing here yet and the guide was never finished or skipped: open it by itself.
    pub suggest: bool,
}

fn onboarding(conn: &Connection, library: &std::path::Path) -> anyhow::Result<Onboarding> {
    let phones: i64 = conn.query_row("SELECT count(*) FROM sources", [], |r| r.get(0))?;
    if setting(conn, "onboarding_done").is_some() || phones > 0 {
        return Ok(Onboarding { suggest: false });
    }
    // A lost library is offered a restore instead.
    let o = restore::options(conn, library)?;
    Ok(Onboarding { suggest: o.items == 0 && o.backups.is_empty() && !o.can_rebuild && o.unfinished.is_none() && o.damaged.is_none() })
}

#[tauri::command(async)]
pub fn onboarding_get(state: State<AppState>) -> CmdResult<Onboarding> {
    let lib = state.library.lock().unwrap().clone();
    onboarding(&state.reader.lock().unwrap(), &lib).map_err(err)
}

#[tauri::command(async)]
pub fn onboarding_done(state: State<AppState>) -> CmdResult<()> {
    db::set_setting(&state.reader.lock().unwrap(), "onboarding_done", "1").map_err(err)
}

/// What can be restored: the backups, and whether the library is empty while its folder still holds photos.
#[tauri::command(async)]
pub fn restore_options(state: State<AppState>) -> CmdResult<restore::Options> {
    let lib = state.library.lock().unwrap().clone();
    restore::options(&state.reader.lock().unwrap(), &lib).map_err(err)
}

/// Go back to the named backup; without a name, continue a stopped restore or rebuild an empty library from its files.
#[tauri::command(async)]
pub fn restore_start(name: Option<String>, app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let data = state.db_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let payload = serde_json::json!({ "name": name });
    let work: Work = Box::new(move |conn, library, cancel, progress| {
        let s = restore::run(conn, library, &data, name.as_deref(), cancel, progress)?;
        Ok((with_trips(conn, serde_json::to_value(&s)?, s.cancelled), s.cancelled))
    });
    start_job(app, &state, "restore", payload, true, work)
}

#[tauri::command(async)]
pub fn get_sections(granularity: String, filter: Option<query::Filter>, state: State<AppState>) -> CmdResult<Vec<query::Section>> {
    query::get_sections(&state.view.lock().unwrap(), &granularity, &filter.unwrap_or_default()).map_err(err)
}

#[tauri::command(async)]
pub fn get_items(offset: i64, limit: i64, filter: Option<query::Filter>, state: State<AppState>) -> CmdResult<Vec<query::Item>> {
    query::get_items(&state.view.lock().unwrap(), offset, limit, &filter.unwrap_or_default()).map_err(err)
}

#[tauri::command(async)]
pub fn get_item_detail(id: i64, state: State<AppState>) -> CmdResult<query::Detail> {
    let mut d = query::get_detail(&state.view.lock().unwrap(), id).map_err(err)?;
    // The UI wants a real location for "reveal in folder / copy path".
    let full = state.library.lock().unwrap().join("originals").join(&d.path);
    if d.kind == "photo" { d.shooting = crate::meta::shooting_details(&full); }
    d.path = full.to_string_lossy().into_owned();
    Ok(d)
}

#[tauri::command(async)]
pub fn set_favorite(ids: Vec<i64>, favorite: bool, state: State<AppState>) -> CmdResult<usize> {
    query::set_favorite(&state.reader.lock().unwrap(), &ids, favorite).map_err(err)
}

#[tauri::command(async)]
pub fn dates_guessed(state: State<AppState>) -> CmdResult<crate::datereview::GuessedOverview> {
    crate::datereview::list_guessed(&state.reader.lock().unwrap()).map_err(err)
}

/// `local` = new date and time (`YYYY-MM-DDTHH:MM`), or none to say the current date is right.
#[tauri::command(async)]
pub fn dates_set(ids: Vec<i64>, local: Option<String>, state: State<AppState>) -> CmdResult<usize> {
    crate::datereview::set_taken(&state.reader.lock().unwrap(), &ids, local.as_deref()).map_err(err)
}

// ---------- people ----------

#[tauri::command(async)]
pub fn faces_scan(app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let _ = db::set_setting(&state.reader.lock().unwrap(), "faces_consent", "1");
    start_job(
        app,
        &state,
        "face_scan",
        serde_json::json!({}),
        false,
        face_scan_work(),
    )
}

/// "This is a real photo" (`class` none) or a manual label; the choice sticks.
#[tauri::command(async)]
pub fn media_class_set(ids: Vec<i64>, class: Option<String>, state: State<AppState>) -> CmdResult<()> {
    let class = class.filter(|c| ["gif", "sticker", "screenshot", "meme"].contains(&c.as_str()));
    crate::media_class::set_class(&state.reader.lock().unwrap(), &ids, class.as_deref()).map_err(err)
}

#[tauri::command(async)]
pub fn search_interpret(query: String, state: State<AppState>) -> CmdResult<crate::search::Interpretation> {
    let conn = state.reader.lock().unwrap();
    let mut r = crate::search::interpret(&conn, &query).map_err(err)?;
    // Words that are not a name, place, date or tag: look for them in the pictures themselves, if the model is installed.
    if !r.filter.text.is_empty() {
        let data = state.db_path.parent().unwrap_or(std::path::Path::new("."));
        if crate::clip::installed(data) {
            let phrase = r.filter.text.join(" ");
            if let Ok(clip) = crate::tagging::engine(data) {
                let ids = crate::tagging::semantic_ids(&conn, &clip, &format!("a photo of {phrase}"), 300).map_err(err)?;
                if !ids.is_empty() {
                    r.filter.only_ids = ids;
                    r.filter.text.clear();
                    r.chips.retain(|c| c.kind != "text");
                    r.chips.push(crate::search::Chip { kind: "content", label: phrase });
                }
            }
        }
    }
    Ok(r)
}

#[tauri::command(async)]
pub fn tags_status(state: State<AppState>) -> CmdResult<crate::tagging::Status> {
    crate::tagging::status(&state.reader.lock().unwrap(), state.db_path.parent().unwrap_or(std::path::Path::new("."))).map_err(err)
}

#[tauri::command(async)]
pub fn tags_set_auto(on: bool, state: State<AppState>) -> CmdResult<()> {
    db::set_setting(&state.reader.lock().unwrap(), "tags_auto", if on { "1" } else { "0" }).map_err(err)
}

#[tauri::command(async)]
pub fn tags_install(app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let data = state.db_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let work: Work = Box::new(move |_conn, _lib, cancel, progress| {
        let cancelled = crate::tagging::install(&data, cancel, progress)?;
        Ok((serde_json::json!({}), cancelled))
    });
    start_job(app, &state, "tags_install", serde_json::json!({}), false, work)
}

#[tauri::command(async)]
pub fn tags_scan(app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    start_job(app, &state, "tag_scan", serde_json::json!({}), false, tag_scan_work(state.db_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf()))
}

fn tag_scan_work(data: PathBuf) -> Work {
    Box::new(move |conn, library, cancel, progress| {
        let s = crate::tagging::scan(conn, library, &data, cancel, progress)?;
        Ok((serde_json::to_value(&s)?, s.cancelled))
    })
}

#[tauri::command(async)]
pub fn on_this_day(state: State<AppState>) -> CmdResult<Vec<crate::query::Memory>> {
    use chrono::Datelike;
    let t = chrono::Local::now();
    crate::query::on_this_day(&state.reader.lock().unwrap(), (t.year(), t.month(), t.day())).map_err(err)
}

#[tauri::command(async)]
pub fn map_clusters(cell: f64, state: State<AppState>) -> CmdResult<Vec<crate::query::Cluster>> {
    crate::query::map_clusters(&state.reader.lock().unwrap(), cell).map_err(err)
}

#[tauri::command(async)]
pub fn cleanup_overview(state: State<AppState>) -> CmdResult<Vec<crate::media_class::CleanupKind>> {
    crate::media_class::cleanup_overview(&state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn people_list(include_singles: Option<bool>, state: State<AppState>) -> CmdResult<crate::faces::PeopleOverview> {
    crate::faces::list_people(&state.reader.lock().unwrap(), include_singles.unwrap_or(false)).map_err(err)
}

#[tauri::command(async)]
pub fn person_get(id: i64, offset: Option<usize>, limit: Option<usize>, state: State<AppState>) -> CmdResult<crate::faces::PersonDetail> {
    crate::faces::get_person(&state.reader.lock().unwrap(), id, offset.unwrap_or(0), limit.unwrap_or(0)).map_err(err)
}

#[tauri::command(async)]
pub fn people_similar(id: i64, limit: Option<usize>, state: State<AppState>) -> CmdResult<Vec<crate::faces::SimilarPerson>> {
    crate::faces::similar_people(&state.reader.lock().unwrap(), id, limit.unwrap_or(3)).map_err(err)
}

#[tauri::command(async)]
pub fn person_rename(id: i64, name: String, state: State<AppState>) -> CmdResult<()> {
    crate::faces::rename(&state.reader.lock().unwrap(), id, &name).map_err(err)
}

#[tauri::command(async)]
pub fn person_set_cover(id: i64, face_id: i64, state: State<AppState>) -> CmdResult<()> {
    crate::faces::set_cover(&state.reader.lock().unwrap(), id, face_id).map_err(err)
}

#[tauri::command(async)]
pub fn person_set_hidden(id: i64, hidden: bool, state: State<AppState>) -> CmdResult<()> {
    crate::faces::set_hidden(&state.reader.lock().unwrap(), id, hidden).map_err(err)
}

#[tauri::command(async)]
pub fn people_merge(ids: Vec<i64>, into: i64, state: State<AppState>) -> CmdResult<Vec<crate::faces::MergeUndo>> {
    crate::faces::merge(&mut state.reader.lock().unwrap(), &ids, into).map_err(err)
}

#[tauri::command(async)]
pub fn people_unmerge(undo: Vec<crate::faces::MergeUndo>, state: State<AppState>) -> CmdResult<()> {
    let mut conn = state.reader.lock().unwrap();
    for u in &undo {
        crate::faces::unmerge(&mut conn, u).map_err(err)?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn faces_move(face_ids: Vec<i64>, person_id: i64, state: State<AppState>) -> CmdResult<()> {
    crate::faces::move_faces(&mut state.reader.lock().unwrap(), &face_ids, person_id).map_err(err)
}

#[tauri::command(async)]
pub fn faces_stats(state: State<AppState>) -> CmdResult<crate::faces::FaceStats> {
    crate::faces::stats(&state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn faces_set_option(key: String, value: bool, state: State<AppState>) -> CmdResult<()> {
    let k = match key.as_str() { "auto" => "faces_auto", "paused" => "faces_paused", _ => return Err("Unknown option.".into()) };
    db::set_setting(&state.reader.lock().unwrap(), k, if value { "1" } else { "0" }).map_err(err)
}

#[tauri::command(async)]
pub fn faces_delete_all(state: State<AppState>) -> CmdResult<()> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    restore::forget_people(&state.library.lock().unwrap());
    crate::faces::delete_all(&mut state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn faces_split_off(face_ids: Vec<i64>, state: State<AppState>) -> CmdResult<i64> {
    crate::faces::split_off(&mut state.reader.lock().unwrap(), &face_ids).map_err(err)
}

#[tauri::command(async)]
pub fn people_regroup(state: State<AppState>) -> CmdResult<()> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    crate::faces::regroup(&mut state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn set_trashed(ids: Vec<i64>, trashed: bool, state: State<AppState>) -> CmdResult<usize> {
    query::set_trashed(&state.reader.lock().unwrap(), &ids, trashed).map_err(err)
}

#[tauri::command(async)]
pub fn trash_stats(ids: Option<Vec<i64>>, state: State<AppState>) -> CmdResult<query::TrashStats> {
    query::trash_stats(&state.reader.lock().unwrap(), ids.as_deref()).map_err(err)
}

#[tauri::command(async)]
pub fn delete_permanently(ids: Vec<i64>, state: State<AppState>) -> CmdResult<query::TrashStats> {
    let library = state.library.lock().unwrap().clone();
    query::delete_permanently(&mut state.reader.lock().unwrap(), &library, &ids).map_err(err)
}

/// How many permanently deleted items are kept out of imports.
#[tauri::command(async)]
pub fn removed_count(state: State<AppState>) -> CmdResult<i64> {
    query::removed_count(&state.reader.lock().unwrap()).map_err(err)
}

/// Let permanently deleted items be imported again.
#[tauri::command(async)]
pub fn removed_allow(state: State<AppState>) -> CmdResult<usize> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    query::removed_allow(&mut state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn list_sources(state: State<AppState>) -> CmdResult<Vec<query::SourceInfo>> {
    query::list_sources(&state.reader.lock().unwrap()).map_err(err)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct JobEvent {
    pub id: i64,
    pub kind: &'static str,
    pub state: &'static str,
    pub done: usize,
    pub total: usize,
    pub summary: Option<serde_json::Value>,
    pub error: Option<String>,
}

/// What a job does: gets the writer connection, the library, the cancel flag and a progress callback;
/// returns a JSON summary and whether it was cancelled.
type Work = Box<dyn FnOnce(&mut Connection, &std::path::Path, &AtomicBool, &mut dyn FnMut(usize, usize)) -> anyhow::Result<(serde_json::Value, bool)> + Send>;

fn new_job(conn: &Connection, kind: &str, payload: serde_json::Value) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO jobs (kind, state, payload_json, created_at) VALUES (?1,'running',?2,strftime('%s','now'))",
        rusqlite::params![kind, payload.to_string()],
    )?;
    Ok(conn.last_insert_rowid())
}

/// A crash inside a job becomes an ordinary failure, so it is shown and the next job can still run.
fn no_panic<T>(f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let why = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "unknown cause".into());
        Err(anyhow::anyhow!("Something went wrong inside the app ({why})."))
    })
}

/// Run one job to completion, recording progress and the outcome. Returns true if it finished without error or cancel.
fn run_job(app: &AppHandle, conn: &mut Connection, progress_conn: &Connection, library: &std::path::Path, id: i64, kind: &'static str, cancel: &AtomicBool, work: Work) -> bool {
    let emit = |ev: JobEvent| {
        let _ = app.emit("job-progress", ev);
    };
    let mut last = Instant::now() - Duration::from_secs(1);
    let result = no_panic(|| work(conn, library, cancel, &mut |done, total| {
        // ~10 Hz, but always deliver the final tick
        if last.elapsed() >= Duration::from_millis(100) || done == total {
            last = Instant::now();
            let _ = conn_progress(progress_conn, id, done, total);
            emit(JobEvent { id, kind, state: "running", done, total, summary: None, error: None });
        }
    }));
    let (state_s, summary, error, ok): (&'static str, _, _, bool) = match result {
        Ok((v, true)) => ("cancelled", Some(v), None, false),
        Ok((v, false)) => ("done", Some(v), None, true),
        Err(e) => ("failed", None, Some(format!("{e:#}")), false),
    };
    let _ = conn.execute(
        "UPDATE jobs SET state = ?1, summary_json = ?2, error = ?3, finished_at = strftime('%s','now') WHERE id = ?4",
        rusqlite::params![state_s, summary.as_ref().map(|s| s.to_string()), error, id],
    );
    emit(JobEvent { id, kind, state: state_s, done: 0, total: 0, summary, error });
    ok
}

fn face_scan_work() -> Work {
    Box::new(|conn, library, cancel, progress| {
        let mut s = crate::faces::scan(conn, library, cancel, progress)?;
        if restore::name_people(conn, library)? > 0 {
            s.people = crate::faces::stats(conn)?.people;
        }
        Ok((serde_json::to_value(&s)?, s.cancelled))
    })
}

fn dup_scan_work(level: String) -> Work {
    Box::new(move |conn, library, cancel, progress| {
        let s = dedupe::scan(conn, library, &level, cancel, progress)?;
        Ok((serde_json::to_value(&s)?, s.cancelled))
    })
}

/// Start a background job (only one at a time, so writers never fight). `then_scan` chains a duplicate scan after it,
/// as the plan asks: near-duplicates are checked after every import and on demand.
fn start_job(app: AppHandle, state: &AppState, kind: &'static str, payload: serde_json::Value, then_scan: bool, work: Work) -> CmdResult<i64> {
    let mut running = state.running.lock().unwrap();
    if running.is_some() {
        return Err("Another job is already running.".into());
    }
    let library = state.library.lock().unwrap().clone();
    let mut conn = db::open(&state.db_path).map_err(err)?;
    let progress_conn = db::open_reader(&state.db_path).map_err(err)?; // separate handle so the callback can record progress
    let level = db::get_setting(&conn, "dup_sensitivity").ok().flatten().unwrap_or_else(|| "normal".into());
    let state_db = state.db_path.clone();
    let id = new_job(&conn, kind, payload).map_err(err)?;
    let cancel = Arc::new(AtomicBool::new(false));
    *running = Some((id, cancel.clone()));
    drop(running);

    /// Frees the job slot however the thread ends.
    struct Free(AppHandle);
    impl Drop for Free {
        fn drop(&mut self) {
            *self.0.state::<AppState>().running.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    std::thread::spawn(move || {
        let _free = Free(app.clone());
        let ok = run_job(&app, &mut conn, &progress_conn, &library, id, kind, &cancel, work);
        if ok && then_scan {
            if let Ok(id2) = new_job(&conn, "dup_scan", serde_json::json!({ "after": kind })) {
                *app.state::<AppState>().running.lock().unwrap() = Some((id2, cancel.clone())); // cancel now targets the scan
                run_job(&app, &mut conn, &progress_conn, &library, id2, "dup_scan", &cancel, dup_scan_work(level));
            }
            // new photos are checked for faces too, if the user has agreed to face scanning and has not switched it off
            let on = |k: &str, default: bool| db::get_setting(&conn, k).ok().flatten().map(|v| v == "1").unwrap_or(default);
            let data = state_db.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
            let tags_on = crate::clip::installed(&data) && on("tags_auto", true);
            if on("faces_consent", false) && on("faces_auto", true) && !on("faces_paused", false) && !cancel.load(Ordering::Relaxed) {
                if let Ok(id3) = new_job(&conn, "face_scan", serde_json::json!({ "after": kind })) {
                    *app.state::<AppState>().running.lock().unwrap() = Some((id3, cancel.clone()));
                    run_job(&app, &mut conn, &progress_conn, &library, id3, "face_scan", &cancel, face_scan_work());
                }
            }
            if tags_on && !cancel.load(Ordering::Relaxed) {
                if let Ok(id4) = new_job(&conn, "tag_scan", serde_json::json!({ "after": kind })) {
                    *app.state::<AppState>().running.lock().unwrap() = Some((id4, cancel.clone()));
                    run_job(&app, &mut conn, &progress_conn, &library, id4, "tag_scan", &cancel, tag_scan_work(data));
                }
            }
        }
        if ok {
            let _ = crate::media_class::classify_pending(&mut conn, &library, &cancel);
            let _ = crate::media_class::measure_pending(&mut conn, &library, &cancel);
            let _ = crate::geo::geocode_pending(&mut conn); // quick, and a failure must not fail the import
        }
    });
    Ok(id)
}

/// New photos may extend or create trips; cheap enough to do right after an import. A failure must not fail the import.
fn with_trips(conn: &mut Connection, mut v: serde_json::Value, cancelled: bool) -> serde_json::Value {
    if !cancelled {
        if let Ok(t) = geo::detect(conn) {
            v["trips"] = serde_json::to_value(&t).unwrap_or_default();
        }
    }
    v
}

// ---------- phones ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicesView {
    /// Path of the adb tool, or None when it is not installed.
    pub adb: Option<String>,
    pub devices: Vec<devices::DeviceInfo>,
}

/// Asking adb and the desktop takes up to a second, so the database is only locked afterwards.
fn current_devices(state: &AppState) -> Result<DevicesView, String> {
    let adb = devices::find_adb();
    let found = devices::merge_found(adb.as_deref().and_then(|b| devices::adb_devices(b).ok()).unwrap_or_default(), devices::mtp_devices());
    Ok(DevicesView { adb: adb.map(|p| p.to_string_lossy().into_owned()), devices: devices::list(&state.reader.lock().unwrap(), &found).map_err(err)? })
}

#[tauri::command(async)]
pub fn devices_list(state: State<AppState>) -> CmdResult<DevicesView> {
    current_devices(&state)
}

/// Plugging a phone in or out only refreshes its card: nothing is copied until the user presses Sync.
pub fn watch_devices(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: Option<Vec<devices::Found>> = None;
        loop {
            let adb = devices::find_adb().and_then(|bin| devices::adb_devices(&bin).ok()).unwrap_or_default();
            let now = devices::merge_found(adb, devices::mtp_devices());
            if last.as_ref() != Some(&now) {
                last = Some(now);
                let _ = app.emit("devices-changed", ());
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

fn adb_for(serial: &str) -> CmdResult<devices::Adb> {
    let bin = devices::find_adb().ok_or("The adb tool is not installed. Install android-tools (adb) and try again.")?;
    let found = devices::adb_devices(&bin).map_err(err)?;
    match found.iter().find(|f| f.serial == serial) {
        Some(f) if f.state == "device" => Ok(devices::Adb { bin, serial: serial.to_string() }),
        Some(f) if f.state == "unauthorized" => Err("Unlock the phone and tap “Allow” on the USB debugging prompt.".into()),
        Some(_) => Err("The phone is not responding. Unplug it, plug it back in and try again.".into()),
        None => Err("The phone is not connected.".into()),
    }
}

#[tauri::command(async)]
pub fn device_register(serial: String, name: String, state: State<AppState>) -> CmdResult<i64> {
    let (model, profile) = match adb_for(&serial) {
        Ok(adb) => {
            let model = devices::adb_devices(&adb.bin).ok().and_then(|f| f.into_iter().find(|d| d.serial == serial)).and_then(|d| d.model);
            (model, devices::default_profile(&adb.manufacturer(), &adb.sd_volumes()))
        }
        // No USB debugging: a phone in "File transfer" mode can still be set up. Its name tells the maker; SD cards are not reachable.
        Err(e) => match devices::mtp_devices().into_iter().find(|d| d.serial == serial) {
            Some(d) => (d.model.clone(), devices::default_profile(d.model.as_deref().unwrap_or(""), &[])),
            None => return Err(e),
        },
    };
    devices::register(&state.reader.lock().unwrap(), &serial, &name, model.as_deref(), &profile).map_err(err)
}

#[tauri::command(async)]
pub fn device_rename(id: i64, name: String, state: State<AppState>) -> CmdResult<()> {
    devices::rename(&state.reader.lock().unwrap(), id, &name).map_err(err)
}

#[tauri::command(async)]
pub fn source_set_owner(id: i64, owner: String, state: State<AppState>) -> CmdResult<()> {
    devices::set_owner(&state.reader.lock().unwrap(), id, &owner).map_err(err)
}

#[tauri::command(async)]
pub fn device_set_since(id: i64, since: Option<i64>, state: State<AppState>) -> CmdResult<()> {
    devices::set_since(&state.reader.lock().unwrap(), id, since).map_err(err)
}

/// The WhatsApp database pulled from this phone at its last sync, if any.
#[tauri::command(async)]
pub fn wa_backup_path(id: i64, state: State<AppState>) -> CmdResult<Option<devices::WaDbReport>> {
    Ok(devices::read_wa_db_report(&state.library.lock().unwrap(), id))
}

#[tauri::command(async)]
pub fn device_set_roots(id: i64, roots: Vec<devices::Root>, state: State<AppState>) -> CmdResult<()> {
    devices::set_roots(&state.reader.lock().unwrap(), id, roots).map_err(err)
}

/// adb when debugging is allowed, otherwise the phone's plain file-transfer (MTP) mode.
fn connector_for(serial: &str) -> CmdResult<(Box<dyn devices::DeviceConnector + Send>, &'static str)> {
    match adb_for(serial) {
        Ok(adb) => Ok((Box::new(adb), "adb")),
        Err(e) => {
            if !devices::mtp_devices().iter().any(|d| d.serial == serial) {
                return Err(e);
            }
            Ok((Box::new(devices::MtpPhone::open(serial).map_err(err)?), "mtp"))
        }
    }
}

/// The guide's Test button for a phone: can its folders be read right now?
#[tauri::command]
pub async fn device_test(id: i64, state: State<'_, AppState>) -> CmdResult<devices::PhoneTest> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    let (serial, roots) = { let conn = state.reader.lock().unwrap(); (devices::serial_of(&conn, id).map_err(err)?, devices::roots_of(&conn, id).map_err(err)?) };
    off_main(move || devices::test_phone(&roots, connector_for(&serial)?.0.as_ref()).map_err(err)).await?
}

/// The guide's Test button for WhatsApp: is there a backup on the phone, and is it end-to-end encrypted?
#[tauri::command]
pub async fn device_find_wa_backup(id: i64, state: State<'_, AppState>) -> CmdResult<Option<devices::WaBackupFound>> {
    let serial = devices::serial_of(&state.reader.lock().unwrap(), id).map_err(err)?;
    off_main(move || Ok(devices::find_wa_backup(connector_for(&serial)?.0.as_ref()))).await?
}

/// Copy just the WhatsApp database from the phone (no photos), for matching chats without a full sync.
#[tauri::command]
pub async fn device_fetch_wa_db(id: i64, state: State<'_, AppState>) -> CmdResult<Option<devices::WaDbReport>> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    let serial = devices::serial_of(&state.reader.lock().unwrap(), id).map_err(err)?;
    let library = state.library.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<Option<devices::WaDbReport>> {
        let (phone, _) = connector_for(&serial)?;
        devices::fetch_wa_database(phone.as_ref(), &library, id).map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command(async)]
pub fn device_sync(id: i64, full: Option<bool>, app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let serial = devices::serial_of(&state.reader.lock().unwrap(), id).map_err(err)?;
    let serial_for_job = serial.clone();
    let (phone, via) = connector_for(&serial)?;
    let work: Work = Box::new(move |conn, library, cancel, progress| {
        let s = devices::sync(conn, library, id, phone.as_ref(), full.unwrap_or(false), cancel, &mut |p| progress(p.done, p.total))?;
        let cancelled = s.import.cancelled;
        let _ = db::set_setting(conn, &format!("transport.{id}"), via);
        let matched = s.whatsapp_db.as_ref().and_then(|r| auto_match_chats(conn, id, &serial_for_job, r));
        let mut v = serde_json::to_value(&s)?;
        match matched {
            Some(Ok(m)) => v["whatsappMatch"] = serde_json::to_value(m)?,
            Some(Err(e)) => v["whatsappMatchError"] = serde_json::Value::String(e),
            None => {}
        }
        Ok((with_trips(conn, v, cancelled), cancelled))
    });
    start_job(app, &state, "device_sync", serde_json::json!({ "sourceId": id }), true, work)
}

// ---------- Google Takeout ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeoutStatus {
    pub inbox: String,
    pub exists: bool,
    pub auto_import: bool,
    pub items: Vec<takeout::InboxItem>,
    pub last_import_at: Option<i64>,
    /// Number of imported items that came from Takeout.
    pub items_imported: i64,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn default_inbox() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Takeout inbox")
}

fn inbox_of(conn: &Connection) -> PathBuf {
    db::get_setting(conn, "takeout_inbox").ok().flatten().map(PathBuf::from).unwrap_or_else(default_inbox)
}

fn done_list(conn: &Connection) -> Vec<takeout::Done> {
    db::get_setting(conn, "takeout_done").ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn takeout_status_of(conn: &Connection) -> TakeoutStatus {
    let inbox = inbox_of(conn);
    let (last, count): (Option<i64>, i64) = conn
        .query_row(
            "SELECT last_sync_at, (SELECT count(DISTINCT asset_id) FROM occurrences o WHERE o.source_id = s.id) FROM sources s WHERE kind = 'takeout' LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap_or((None, 0));
    TakeoutStatus {
        exists: inbox.is_dir(),
        auto_import: db::get_setting(conn, "takeout_auto").ok().flatten().as_deref() == Some("1"),
        items: takeout::scan_inbox(&inbox, &done_list(conn), unix_now()),
        inbox: inbox.to_string_lossy().into_owned(),
        last_import_at: last,
        items_imported: count,
    }
}

#[tauri::command(async)]
pub fn takeout_status(state: State<AppState>) -> CmdResult<TakeoutStatus> {
    Ok(takeout_status_of(&state.reader.lock().unwrap()))
}

#[tauri::command(async)]
pub fn takeout_set_inbox(path: String, state: State<AppState>) -> CmdResult<()> {
    let p = PathBuf::from(&path);
    if !p.is_absolute() {
        return Err("Choose a full folder path.".into());
    }
    std::fs::create_dir_all(&p).map_err(|e| format!("Cannot use that folder: {e}"))?;
    db::set_setting(&state.reader.lock().unwrap(), "takeout_inbox", &path).map_err(err)
}

#[tauri::command(async)]
pub fn takeout_set_auto(on: bool, state: State<AppState>) -> CmdResult<()> {
    db::set_setting(&state.reader.lock().unwrap(), "takeout_auto", if on { "1" } else { "0" }).map_err(err)
}

/// Poll the inbox. A new finished export raises `takeout-changed`; with auto-import on it also starts the import.
pub fn watch_inbox(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: Vec<String> = vec![];
        // What the last automatic import was started for. An export with an unreadable file stays "new", and without this it
        // would be imported again every 20 seconds.
        let mut tried: Vec<takeout::InboxItem> = vec![];
        loop {
            std::thread::sleep(Duration::from_secs(20));
            let state = app.state::<AppState>();
            let status = takeout_status_of(&state.reader.lock().unwrap());
            let waiting: Vec<takeout::InboxItem> = status.items.into_iter().filter(|i| i.ready && !i.imported).collect();
            let pending: Vec<String> = waiting.iter().map(|i| i.name.clone()).collect();
            if pending != last {
                last = pending.clone();
                let _ = app.emit("takeout-changed", ());
            }
            if !status.auto_import {
                tried.clear(); // switching it on again is a fresh start
            } else if waiting.iter().any(|w| !tried.contains(w)) && state.running.lock().unwrap().is_none() && start_takeout_import(app.clone(), &state).is_ok() {
                tried = waiting;
            }
        }
    });
}

fn start_takeout_import(app: AppHandle, state: &AppState) -> CmdResult<i64> {
    let inbox = inbox_of(&state.reader.lock().unwrap());
    let work: Work = Box::new(move |conn, library, cancel, progress| {
        let items = takeout::scan_inbox(&inbox, &done_list(conn), unix_now());
        let (opened, errors) = takeout::open_pending(&inbox, &items);
        if opened.is_empty() && !errors.is_empty() {
            anyhow::bail!("{}", errors.join("; "));
        }
        let (infos, archives): (Vec<_>, Vec<_>) = opened.into_iter().unzip();
        let mut s = takeout::import(conn, library, &archives, cancel, &mut |p| progress(p.done, p.total))?;
        s.import.errors.extend(errors);
        // Remember what is fully imported; an export with unreadable files stays "new" so the next run retries them.
        if !s.import.cancelled && s.import.failed == 0 {
            let mut done = done_list(conn);
            done.extend(infos.iter().map(|i| takeout::Done { name: i.name.clone(), size: i.size, mtime: i.mtime }));
            db::set_setting(conn, "takeout_done", &serde_json::to_string(&done)?)?;
        }
        let cancelled = s.import.cancelled;
        Ok((with_trips(conn, serde_json::to_value(&s)?, cancelled), cancelled))
    });
    start_job(app, state, "takeout_import", serde_json::json!({}), true, work)
}

#[tauri::command(async)]
pub fn takeout_import(app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    start_takeout_import(app, &state)
}

// ---------- chats ----------

#[tauri::command(async)]
pub fn chats_overview(state: State<AppState>) -> CmdResult<chats::ChatsOverview> {
    chats::overview(&state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn chat_get(id: i64, state: State<AppState>) -> CmdResult<chats::ChatCard> {
    chats::get_chat(&state.reader.lock().unwrap(), id).map_err(err)
}

#[tauri::command(async)]
pub fn chat_create(name: String, is_group: bool, state: State<AppState>) -> CmdResult<i64> {
    chats::create(&state.reader.lock().unwrap(), &name, is_group).map_err(err)
}

#[tauri::command(async)]
pub fn chat_set_alias(id: i64, alias: String, state: State<AppState>) -> CmdResult<()> {
    chats::set_alias(&state.reader.lock().unwrap(), id, &alias).map_err(err)
}

#[tauri::command(async)]
pub fn chat_set_hidden(id: i64, hidden: bool, state: State<AppState>) -> CmdResult<()> {
    chats::set_hidden(&state.reader.lock().unwrap(), id, hidden).map_err(err)
}

#[tauri::command(async)]
pub fn chats_assign(asset_ids: Vec<i64>, chat_id: i64, state: State<AppState>) -> CmdResult<usize> {
    chats::assign(&mut state.reader.lock().unwrap(), &asset_ids, chat_id).map_err(err)
}

#[tauri::command(async)]
pub fn chats_unassign(asset_ids: Vec<i64>, state: State<AppState>) -> CmdResult<usize> {
    chats::unassign(&state.reader.lock().unwrap(), &asset_ids).map_err(err)
}

#[tauri::command(async)]
pub fn chats_merge(ids: Vec<i64>, state: State<AppState>) -> CmdResult<i64> {
    chats::merge(&mut state.reader.lock().unwrap(), &ids).map_err(err)
}

#[tauri::command(async)]
pub fn chat_delete(id: i64, state: State<AppState>) -> CmdResult<()> {
    chats::delete(&mut state.reader.lock().unwrap(), id).map_err(err)
}

/// Match a phone's WhatsApp files to chats using a decrypted `msgstore.db`. If the phone is plugged in, its contacts
/// are read to name individual chats; if not, chats are named by phone number.
#[tauri::command(async)]
pub fn chats_resolve(source_id: i64, db_path: String, state: State<AppState>) -> CmdResult<whatsapp::ResolveSummary> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    let mut conn = state.reader.lock().unwrap();
    let contacts = devices::serial_of(&conn, source_id).ok().and_then(|serial| adb_for(&serial).ok()).map(|a| a.contacts()).unwrap_or_default();
    whatsapp::resolve_from_db(&mut conn, Some(source_id), std::path::Path::new(&db_path), &contacts).map_err(err)
}

fn key_setting(source_id: Option<i64>) -> String {
    format!("wa_key_ref.{}", source_id.map(|i| i.to_string()).unwrap_or_else(|| "default".into()))
}
fn setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).ok()
}
fn put_setting(conn: &Connection, key: &str, value: Option<&str>) -> rusqlite::Result<()> {
    match value {
        Some(v) => conn.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", rusqlite::params![key, v]).map(|_| ()),
        None => conn.execute("DELETE FROM settings WHERE key = ?1", [key]).map(|_| ()),
    }
}
/// Everything needed to get at one phone's backup key, read from the settings in one go so no lock is held while a keychain or
/// 1Password waits for the user.
struct KeySource {
    source_id: Option<i64>,
    /// Where it is in 1Password.
    reference: Option<String>,
    /// Keep a copy in the system keychain once fetched from 1Password.
    remember: bool,
    /// Name in the system keychain: by serial number, so it still fits after the library was restored or rebuilt.
    account: String,
    in_keychain: bool,
    /// Versions before the keychain kept the key in the database.
    legacy: Option<zeroize::Zeroizing<String>>,
}

fn key_source(conn: &Connection, source_id: Option<i64>) -> KeySource {
    let k = key_setting(source_id);
    let on = |s: &str| setting(conn, &format!("{k}.{s}")).as_deref() == Some("1");
    let phone = source_id.map(|id| devices::serial_of(conn, id).unwrap_or_else(|_| format!("source {id}")));
    KeySource {
        source_id,
        reference: setting(conn, &k),
        remember: on("remember"),
        account: format!("WhatsApp backup key ({})", phone.as_deref().unwrap_or("no phone")),
        in_keychain: on("keychain"),
        legacy: setting(conn, &format!("{k}.key")).map(zeroize::Zeroizing::new),
    }
}

impl KeySource {
    fn cached(&self) -> Option<zeroize::Zeroizing<String>> {
        secrets::cached(self.reference.as_deref().unwrap_or(&self.account))
    }
    fn is_set(&self) -> bool {
        self.reference.is_some() || self.in_keychain || self.legacy.is_some() || self.cached().is_some()
    }
}

/// Decrypt a WhatsApp backup into a private temporary folder (deleted when the returned `TempDir` drops). The key comes from
/// memory, from the system keychain, or from 1Password, in that order. Also returns a key that was just fetched.
fn decrypt_backup(from: &KeySource, src: &std::path::Path, wait: Duration) -> Result<(tempfile::TempDir, PathBuf, Option<zeroize::Zeroizing<String>>), secrets::KeyError> {
    use secrets::{KeyError, KeyProblem};
    let other = |e: &dyn std::fmt::Display| KeyError { problem: KeyProblem::Other, message: e.to_string() };
    let dir = tempfile::tempdir().map_err(|e| other(&e))?;
    let out = dir.path().join("msgstore.db");
    let mut wrong = false;
    let mut problem = None;
    let mut saved = vec![from.cached(), from.legacy.clone()];
    if from.in_keychain && from.cached().is_none() {
        match crate::keychain::load(&from.account) {
            Ok(Some(k)) => saved.push(Some(k)),
            Ok(None) => problem = Some(KeyError { problem: KeyProblem::NotFound, message: "The key is not in this computer's keychain any more. Enter it again.".into() }),
            Err(e) => problem = Some(e),
        }
    }
    for key in saved.into_iter().flatten() {
        match crypt15::decrypt_file(src, &key, &out) {
            Ok(_) => return Ok((dir, out, None)),
            // A saved key that no longer opens the backup is stale (WhatsApp made a new one): 1Password may have the current key.
            Err(crypt15::Crypt15Error::WrongKey) => { secrets::forget_cached(); wrong = true; }
            Err(e) => return Err(other(&e)),
        }
    }
    let wrong_key = || KeyError { problem: KeyProblem::WrongKey, message: "This key does not open the backup. If you switched encrypted backup off and on again, WhatsApp made a new key; also make a new backup in WhatsApp after setting the key.".into() };
    let Some(reference) = &from.reference else {
        return Err(if wrong { wrong_key() } else { problem.unwrap_or(KeyError { problem: KeyProblem::NotFound, message: "Set this phone's WhatsApp backup key first.".into() }) });
    };
    let key = secrets::read_key(reference, wait)?;
    match crypt15::decrypt_file(src, &key, &out) {
        Ok(_) => Ok((dir, out, Some(key))),
        Err(crypt15::Crypt15Error::WrongKey) => { secrets::forget_cached(); Err(wrong_key()) }
        Err(e) => Err(other(&e)),
    }
}

/// After a phone sync: sort the phone's WhatsApp items into chats using the database just copied from it. Nothing for the
/// user to do; the decrypted copy lives only for this call. Returns None when there is nothing to do, Err with a plain message otherwise.
fn auto_match_chats(conn: &mut Connection, source_id: i64, serial: &str, report: &devices::WaDbReport) -> Option<Result<whatsapp::ResolveSummary, String>> {
    let unsorted: i64 = conn.query_row("SELECT count(*) FROM occurrences WHERE wa = 1 AND chat_id IS NULL AND source_id = ?1", [source_id], |r| r.get(0)).unwrap_or(0);
    if unsorted == 0 && !report.pulled {
        return None;
    }
    let from = key_source(conn, Some(source_id));
    if !from.is_set() {
        return Some(Err("Chats were not matched: set this phone's WhatsApp backup key first.".into()));
    }
    let (_keep, db, fresh) = match decrypt_backup(&from, std::path::Path::new(&report.local_path), Duration::from_secs(90)) {
        Ok(x) => x,
        Err(e) => return Some(Err(format!("Chats were not matched: {e}"))),
    };
    if let (true, Some(key)) = (from.remember, fresh) {
        if crate::keychain::save(&from.account, &key).is_ok() { let _ = mark_kept(conn, from.source_id, true); }
    }
    let contacts = adb_for(serial).ok().map(|a| a.contacts()).unwrap_or_default();
    let r = whatsapp::resolve_from_db(conn, Some(source_id), &db, &contacts).map(|mut s| {
        s.backup_modified = Some(report.remote_mtime);
        s
    });
    Some(r.map_err(|e| format!("Chats were not matched: {e:#}")))
}

/// Note whether the keychain holds this phone's key. Either way no copy stays in the database.
fn mark_kept(conn: &Connection, source_id: Option<i64>, kept: bool) -> rusqlite::Result<()> {
    let k = key_setting(source_id);
    put_setting(conn, &format!("{k}.keychain"), kept.then_some("1"))?;
    db::forget_securely(conn, &format!("{k}.key"))
}

/// Earlier versions kept a remembered key in the database. Move such keys to the system keychain, once it can be opened.
pub fn move_keys_to_keychain(db_path: &std::path::Path) -> anyhow::Result<usize> {
    let conn = db::open(db_path)?;
    let old: Vec<String> = conn.prepare("SELECT key FROM settings WHERE key LIKE 'wa_key_ref.%.key'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut moved = 0;
    for name in old {
        let id = name.trim_start_matches("wa_key_ref.").trim_end_matches(".key").parse::<i64>().ok(); // "default" has no phone
        let from = key_source(&conn, id);
        let Some(key) = &from.legacy else { continue };
        crate::keychain::save(&from.account, key)?;
        mark_kept(&conn, id, true)?;
        moved += 1;
    }
    Ok(moved)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaKeyState {
    /// Where the key comes from: "keychain", "onepassword", "memory" (until the app closes, 12 hours at most), or none.
    place: Option<&'static str>,
    /// The 1Password reference, never the key.
    reference: Option<String>,
    /// Keep a copy in the system keychain after it has been fetched once from 1Password.
    remember: bool,
    /// A key is saved on this computer right now.
    stored: bool,
}

fn key_state(conn: &Connection, source_id: Option<i64>) -> WaKeyState {
    let s = key_source(conn, source_id);
    let stored = s.in_keychain || s.legacy.is_some();
    let place = if s.reference.is_some() { Some("onepassword") } else if stored { Some("keychain") } else if s.cached().is_some() { Some("memory") } else { None };
    WaKeyState { place, reference: s.reference, remember: s.remember, stored }
}

async fn off_main<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(err)
}

/// Remove a phone's key from the keychain, the database and memory.
async fn drop_key(source_id: Option<i64>, state: &State<'_, AppState>) -> CmdResult<()> {
    let from = key_source(&state.reader.lock().unwrap(), source_id);
    secrets::forget_cached();
    if from.in_keychain {
        off_main(move || crate::keychain::delete(&from.account)).await?.map_err(err)?;
    }
    mark_kept(&state.reader.lock().unwrap(), source_id, false).map_err(err)
}

#[tauri::command(async)]
pub fn wa_key_get(source_id: Option<i64>, state: State<AppState>) -> CmdResult<WaKeyState> {
    Ok(key_state(&state.reader.lock().unwrap(), source_id))
}

/// Use 1Password: saves the reference and the remember choice. Changing the reference or turning remembering off drops a saved key.
#[tauri::command]
pub async fn wa_key_set(source_id: Option<i64>, reference: String, remember: bool, state: State<'_, AppState>) -> CmdResult<()> {
    let r = reference.trim();
    let changed = setting(&state.reader.lock().unwrap(), &key_setting(source_id)).as_deref().unwrap_or("") != r;
    if changed || !remember {
        drop_key(source_id, &state).await?;
    }
    let (conn, k) = (state.reader.lock().unwrap(), key_setting(source_id));
    put_setting(&conn, &k, (!r.is_empty()).then_some(r)).map_err(err)?;
    put_setting(&conn, &format!("{k}.remember"), remember.then_some("1")).map_err(err)
}

/// Use a key the user typed or pasted. `keep`: save it in the system keychain; otherwise it is only held in memory.
#[tauri::command]
pub async fn wa_key_save(source_id: Option<i64>, key: String, keep: bool, state: State<'_, AppState>) -> CmdResult<WaKeyState> {
    let typed = zeroize::Zeroizing::new(key);
    let key = secrets::extract_key(&typed).ok_or("That is not a WhatsApp backup key. It has 64 characters, only digits and the letters a to f.")?;
    let from = key_source(&state.reader.lock().unwrap(), source_id);
    if keep {
        let (account, k) = (from.account.clone(), key.clone());
        off_main(move || crate::keychain::save(&account, &k)).await?.map_err(err)?;
        secrets::forget_cached();
    } else {
        drop_key(source_id, &state).await?;
        secrets::remember_for_a_while(&from.account, &key);
    }
    let conn = state.reader.lock().unwrap();
    let k = key_setting(source_id);
    put_setting(&conn, &k, None).map_err(err)?; // this key replaces what was in 1Password
    put_setting(&conn, &format!("{k}.remember"), None).map_err(err)?;
    mark_kept(&conn, source_id, keep).map_err(err)?;
    Ok(key_state(&conn, source_id))
}

/// Forget the key on this computer. A 1Password reference stays.
#[tauri::command]
pub async fn wa_key_forget(source_id: Option<i64>, state: State<'_, AppState>) -> CmdResult<()> {
    drop_key(source_id, &state).await
}

/// Checks that 1Password hands back a usable key. Says nothing about the key's value.
#[tauri::command]
pub async fn wa_key_test(source_id: Option<i64>, reference: String, state: State<'_, AppState>) -> CmdResult<secrets::KeyCheck> {
    let r = reference.clone();
    let (check, key) = off_main(move || secrets::check(&r)).await?;
    let from = key_source(&state.reader.lock().unwrap(), source_id);
    if let (Some(key), true) = (key, from.remember && from.reference.as_deref() == Some(reference.trim())) {
        if off_main(move || crate::keychain::save(&from.account, &key)).await?.is_ok() {
            mark_kept(&state.reader.lock().unwrap(), source_id, true).map_err(err)?;
        }
    }
    Ok(check)
}

/// Try a key before saving anything: the typed one, or the one at a 1Password reference. It is tried on the phone's backup when
/// a copy is here.
#[tauri::command]
pub async fn wa_key_try(source_id: Option<i64>, key: Option<String>, reference: Option<String>, state: State<'_, AppState>) -> CmdResult<secrets::KeyCheck> {
    let typed = key.map(zeroize::Zeroizing::new);
    let library = state.library.lock().unwrap().clone();
    let backup = source_id.and_then(|id| devices::read_wa_db_report(&library, id)).map(|r| PathBuf::from(r.local_path));
    off_main(move || try_key(typed.as_ref().map(|k| k.as_str()), reference.as_deref().unwrap_or(""), backup.as_deref())).await
}

fn try_key(typed: Option<&str>, reference: &str, backup: Option<&std::path::Path>) -> secrets::KeyCheck {
    let no = |problem, message: String| secrets::KeyCheck { ok: false, problem: Some(problem), message };
    let (key, found) = match typed {
        Some(t) => match secrets::extract_key(t) {
            Some(k) => (k, "The key has the right form"),
            None => return no(secrets::KeyProblem::NotAKey, "That is not a WhatsApp backup key. It has 64 characters, only digits and the letters a to f.".into()),
        },
        None => match secrets::read_key(reference, Duration::from_secs(45)) {
            Ok(k) => (k, "1Password hands over a key of the right form"),
            Err(e) => return no(e.problem, e.message),
        },
    };
    let Some(backup) = backup else {
        return no(secrets::KeyProblem::NoBackup, format!("{found}, but there is no copy of the phone's WhatsApp backup here to try it on."));
    };
    let opened = tempfile::tempdir().map_err(crypt15::Crypt15Error::Io).and_then(|d| crypt15::decrypt_file(backup, &key, &d.path().join("msgstore.db")).map(|_| ()));
    match opened {
        Ok(()) => secrets::KeyCheck { ok: true, problem: None, message: "The key opens this phone's WhatsApp backup.".into() },
        Err(crypt15::Crypt15Error::WrongKey) => no(secrets::KeyProblem::WrongKey, format!("{found}, but it does not open this phone's backup. Check it for typing mistakes. If WhatsApp made the key after the last backup, tap Back up in WhatsApp and test again.")),
        Err(e) => no(secrets::KeyProblem::Other, e.to_string()),
    }
}

/// The real proof: does the phone's key open the newest backup copied from it?
#[tauri::command]
pub async fn wa_key_verify(source_id: i64, state: State<'_, AppState>) -> CmdResult<secrets::KeyCheck> {
    let no = |problem, message: String| Ok(secrets::KeyCheck { ok: false, problem: Some(problem), message });
    let library = state.library.lock().unwrap().clone();
    let Some(report) = devices::read_wa_db_report(&library, source_id) else {
        return no(secrets::KeyProblem::NoBackup, "No WhatsApp backup has been copied from the phone yet.".into());
    };
    let from = key_source(&state.reader.lock().unwrap(), Some(source_id));
    let (from, r) = off_main(move || { let r = decrypt_backup(&from, std::path::Path::new(&report.local_path), Duration::from_secs(60)).map(|(_, _, fresh)| fresh); (from, r) }).await?;
    match r {
        Err(e) => no(e.problem, e.message),
        Ok(fresh) => {
            if let (true, Some(key)) = (from.remember, fresh) {
                if off_main(move || crate::keychain::save(&from.account, &key)).await?.is_ok() {
                    mark_kept(&state.reader.lock().unwrap(), Some(source_id), true).map_err(err)?;
                }
            }
            Ok(secrets::KeyCheck { ok: true, problem: None, message: "The key opens this phone's WhatsApp backup.".into() })
        }
    }
}

/// Match chats from the *encrypted* backup. The key comes from memory (fetched in the last 12 hours), from the system keychain,
/// or from 1Password. The backup is decrypted into a private temporary folder that is deleted
/// afterwards. A plain `.db` is read as is. `contacts_path` is an optional `.vcf` used to name chats.
#[tauri::command]
pub async fn chats_resolve_backup(source_id: Option<i64>, backup_path: String, contacts_path: Option<String>, state: State<'_, AppState>) -> CmdResult<whatsapp::ResolveSummary> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    let src = PathBuf::from(&backup_path);
    let encrypted = {
        let mut head = [0u8; 15];
        let n = std::fs::File::open(&src).map_err(|e| format!("Could not open the backup: {e}"))?.read(&mut head).map_err(err)?;
        &head[..n] != b"SQLite format 3"
    };
    let from = key_source(&state.reader.lock().unwrap(), source_id);
    let backup_mtime = std::fs::metadata(&src).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
    // Decrypting and the 1Password prompt can take a while: keep them off the main thread.
    let (_keep, db_path) = if encrypted {
        let src2 = src.clone();
        let (dir, out, kept) = off_main(move || {
            decrypt_backup(&from, &src2, Duration::from_secs(60)).map(|(dir, out, fresh)| {
                // Only a key that has just opened a backup is worth keeping.
                let kept = matches!(fresh, Some(key) if from.remember && crate::keychain::save(&from.account, &key).is_ok());
                (dir, out, kept)
            })
        }).await?.map_err(err)?;
        if kept { mark_kept(&state.reader.lock().unwrap(), source_id, true).map_err(err)?; }
        (Some(dir), out)
    } else {
        (None, src)
    };
    let mut contacts = source_id.and_then(|id| devices::serial_of(&state.reader.lock().unwrap(), id).ok()).and_then(|serial| adb_for(&serial).ok()).map(|a| a.contacts()).unwrap_or_default();
    if let Some(v) = contacts_path.filter(|p| !p.trim().is_empty()) {
        let text = std::fs::read_to_string(&v).map_err(|e| format!("Could not read the contacts file: {e}"))?;
        for (number, name) in whatsapp::parse_vcf(&text) { contacts.entry(number).or_insert(name); }
    }
    let mut conn = state.reader.lock().unwrap();
    let mut sum = whatsapp::resolve_from_db(&mut conn, source_id, &db_path, &contacts).map_err(err)?;
    if encrypted { sum.backup_modified = backup_mtime; } // the decrypted copy is new; the backup's own age is what matters
    Ok(sum) // `_keep` drops here and the decrypted copy is deleted
}

#[tauri::command(async)]
pub fn import_folder(path: String, app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let folder = PathBuf::from(&path);
    let work: Work = Box::new(move |conn, library, cancel, progress| {
        let s = ingest::import_folder(conn, library, &folder, cancel, &mut |p| progress(p.done, p.total))?;
        let cancelled = s.cancelled;
        Ok((with_trips(conn, serde_json::to_value(&s)?, cancelled), cancelled))
    });
    start_job(app, &state, "import_folder", serde_json::json!({ "path": path }), true, work)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarPlan {
    pub slots: Vec<crate::calendar::Slot>,
    /// Whether the image model was available to rate how attractive each photo looks.
    pub aesthetics: bool,
}

/// Ranked candidates for a calendar's cover and twelve months, from the photos of `source_year`. Measures blur and rates looks first (once per photo).
#[tauri::command]
pub async fn calendar_candidates(source_year: i32, target_year: i32, per_slot: usize, orientation: crate::calendar::Orientation, state: State<'_, AppState>) -> CmdResult<CalendarPlan> {
    let library = state.library.lock().unwrap().clone();
    let data = state.db_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let todo = crate::calendar::unmeasured(&state.reader.lock().unwrap(), source_year).map_err(err)?;
    if !todo.is_empty() {
        let measured = tauri::async_runtime::spawn_blocking(move || crate::calendar::measure(&library, &todo)).await.map_err(err)?;
        crate::calendar::store_sharpness(&mut state.reader.lock().unwrap(), &measured).map_err(err)?;
    }
    let mut aesthetics = crate::clip::installed(&data);
    if aesthetics {
        let unrated = crate::calendar::unrated(&state.reader.lock().unwrap(), source_year).map_err(err)?;
        if !unrated.is_empty() {
            let rated = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Vec<(i64, f64)>> {
                let model = crate::calendar::AestheticModel::new(&*crate::tagging::engine(&data)?)?;
                Ok(unrated.iter().map(|(id, v)| (*id, model.rate(v))).collect())
            }).await.map_err(err)?;
            match rated {
                Ok(r) => crate::calendar::store_aesthetic(&mut state.reader.lock().unwrap(), &r).map_err(err)?,
                Err(_) => aesthetics = false, // the model would not load: rank without it
            }
        }
    }
    let conn = state.reader.lock().unwrap();
    let chosen: Vec<i64> = crate::calendar::picks(&conn, target_year).map_err(err)?.into_values().collect();
    let slots = crate::calendar::candidates(&conn, source_year, per_slot.clamp(1, 60), orientation, &chosen).map_err(err)?;
    Ok(CalendarPlan { slots, aesthetics })
}

/// The photos chosen so far for a calendar year (slot 0 = cover, 1-12 = months).
#[tauri::command(async)]
pub fn calendar_picks(year: i32, state: State<AppState>) -> CmdResult<std::collections::BTreeMap<u32, i64>> {
    crate::calendar::picks(&state.reader.lock().unwrap(), year).map_err(err)
}

/// Choose (or clear) the photo for one slot. The picks are mirrored into the album "Kalender <year>".
#[tauri::command(async)]
pub fn calendar_set_pick(year: i32, slot: u32, asset_id: Option<i64>, state: State<AppState>) -> CmdResult<std::collections::BTreeMap<u32, i64>> {
    crate::calendar::set_pick(&mut state.reader.lock().unwrap(), year, slot, asset_id).map_err(err)
}

/// Copy the chosen originals into `<folder>/Kalender <year>/`, named 00_Titel, 01_Januar, ... for uploading in order.
#[tauri::command]
pub async fn calendar_export(year: i32, folder: String, state: State<'_, AppState>) -> CmdResult<crate::calendar::ExportResult> {
    let library = state.library.lock().unwrap().clone();
    let db_path = state.db_path.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<crate::calendar::ExportResult> {
        let conn = db::open_reader(&db_path).map_err(err)?;
        crate::calendar::export(&conn, &library, year, &PathBuf::from(folder)).map_err(err)
    }).await.map_err(err)?
}

/// Write the chosen originals (ids, or everything a filter shows) into `<folder>/<name>.zip`.
#[tauri::command(async)]
pub fn export_zip(ids: Option<Vec<i64>>, filter: Option<crate::query::Filter>, name: String, folder: String, app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let ids = crate::export::resolve_ids(&state.reader.lock().unwrap(), ids, filter.as_ref()).map_err(err)?;
    if ids.is_empty() {
        return Err("Nothing to export.".into());
    }
    let dir = PathBuf::from(&folder);
    if !dir.is_dir() {
        return Err("That folder does not exist.".into());
    }
    let mut target = dir.join(crate::export::zip_name(&name));
    let mut n = 2;
    while target.exists() {
        target = dir.join(crate::export::zip_name(&format!("{name} {n}")));
        n += 1;
    }
    let work: Work = Box::new(move |conn, library, cancel, progress| {
        let part = target.with_extension("zip.part");
        let file = std::fs::File::create(&part)?;
        let res = crate::export::write_zip(conn, library, &ids, std::io::BufWriter::new(file), cancel, progress);
        match res {
            Ok((mut s, false)) => { std::fs::rename(&part, &target)?; s.path = target.to_string_lossy().into_owned(); Ok((serde_json::to_value(&s)?, false)) }
            Ok((s, true)) => { let _ = std::fs::remove_file(&part); Ok((serde_json::to_value(&s)?, true)) }
            Err(e) => { let _ = std::fs::remove_file(&part); Err(e) }
        }
    });
    start_job(app, &state, "export", serde_json::json!({ "name": name }), false, work)
}

/// Re-read every original and compare it with the fingerprint taken at import. Runs as a job; the result is kept (see `health_report`).
#[tauri::command(async)]
pub fn health_check(app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let work: Work = Box::new(|conn, library, cancel, progress| {
        let r = crate::health::check(conn, library, cancel, progress)?;
        if !r.cancelled { crate::health::save(conn, &r)?; }
        let c = r.cancelled;
        Ok((serde_json::to_value(&r)?, c))
    });
    start_job(app, &state, "health_check", serde_json::json!({}), false, work)
}

#[tauri::command(async)]
pub fn health_report(state: State<AppState>) -> CmdResult<Option<crate::health::Report>> {
    Ok(crate::health::last(&state.reader.lock().unwrap()))
}

#[tauri::command(async)]
pub fn albums_list(state: State<AppState>) -> CmdResult<Vec<crate::albums::Album>> {
    crate::albums::list(&state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn album_get(id: i64, state: State<AppState>) -> CmdResult<crate::albums::Album> {
    crate::albums::get(&state.reader.lock().unwrap(), id).map_err(err)
}

#[tauri::command(async)]
pub fn album_create(name: String, ids: Option<Vec<i64>>, state: State<AppState>) -> CmdResult<i64> {
    let mut conn = state.reader.lock().unwrap();
    let id = crate::albums::create(&conn, &name).map_err(err)?;
    if let Some(ids) = ids { crate::albums::add(&mut conn, id, &ids).map_err(err)?; }
    Ok(id)
}

#[tauri::command(async)]
pub fn album_rename(id: i64, name: String, state: State<AppState>) -> CmdResult<()> {
    crate::albums::rename(&state.reader.lock().unwrap(), id, &name).map_err(err)
}

#[tauri::command(async)]
pub fn album_delete(id: i64, state: State<AppState>) -> CmdResult<()> {
    crate::albums::delete(&state.reader.lock().unwrap(), id).map_err(err)
}

#[tauri::command(async)]
pub fn album_add(id: i64, ids: Vec<i64>, state: State<AppState>) -> CmdResult<usize> {
    crate::albums::add(&mut state.reader.lock().unwrap(), id, &ids).map_err(err)
}

#[tauri::command(async)]
pub fn album_remove(id: i64, ids: Vec<i64>, state: State<AppState>) -> CmdResult<usize> {
    crate::albums::remove(&mut state.reader.lock().unwrap(), id, &ids).map_err(err)
}

#[tauri::command(async)]
pub fn album_set_cover(id: i64, asset_id: i64, state: State<AppState>) -> CmdResult<()> {
    crate::albums::set_cover(&state.reader.lock().unwrap(), id, asset_id).map_err(err)
}

#[tauri::command(async)]
pub fn trips_list(state: State<AppState>) -> CmdResult<geo::TripsOverview> {
    geo::list_trips(&state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn trip_get(id: i64, state: State<AppState>) -> CmdResult<geo::TripDetail> {
    geo::get_trip(&state.reader.lock().unwrap(), id).map_err(err)
}

#[tauri::command(async)]
pub fn trips_detect(state: State<AppState>) -> CmdResult<geo::DetectSummary> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    geo::detect(&mut state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn trips_mark_reviewed(state: State<AppState>) -> CmdResult<()> {
    geo::mark_reviewed(&state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn trip_rename(id: i64, name: String, state: State<AppState>) -> CmdResult<()> {
    geo::rename(&state.reader.lock().unwrap(), id, &name).map_err(err)
}

#[tauri::command(async)]
pub fn trip_set_cover(id: i64, asset_id: i64, state: State<AppState>) -> CmdResult<()> {
    geo::set_cover(&state.reader.lock().unwrap(), id, asset_id).map_err(err)
}

#[tauri::command(async)]
pub fn trip_set_locked(id: i64, locked: bool, state: State<AppState>) -> CmdResult<()> {
    geo::set_locked(&state.reader.lock().unwrap(), id, locked).map_err(err)
}

#[tauri::command(async)]
pub fn trip_remove_items(id: i64, asset_ids: Vec<i64>, state: State<AppState>) -> CmdResult<()> {
    geo::remove_items(&mut state.reader.lock().unwrap(), id, &asset_ids).map_err(err)
}

#[tauri::command(async)]
pub fn trip_add_items(id: i64, asset_ids: Vec<i64>, state: State<AppState>) -> CmdResult<()> {
    geo::add_items(&mut state.reader.lock().unwrap(), id, &asset_ids).map_err(err)
}

#[tauri::command(async)]
pub fn trips_merge(ids: Vec<i64>, state: State<AppState>) -> CmdResult<i64> {
    geo::merge(&mut state.reader.lock().unwrap(), &ids).map_err(err)
}

#[tauri::command(async)]
pub fn trip_split(id: i64, day: String, state: State<AppState>) -> CmdResult<i64> {
    geo::split(&mut state.reader.lock().unwrap(), id, &day).map_err(err)
}

#[tauri::command(async)]
pub fn trip_delete(id: i64, state: State<AppState>) -> CmdResult<()> {
    geo::delete(&mut state.reader.lock().unwrap(), id).map_err(err)
}

#[tauri::command(async)]
pub fn trips_get_settings(state: State<AppState>) -> CmdResult<geo::TripSettings> {
    Ok(geo::get_settings(&state.reader.lock().unwrap()))
}

#[tauri::command(async)]
pub fn trips_set_settings(settings: geo::TripSettings, state: State<AppState>) -> CmdResult<geo::DetectSummary> {
    if state.running.lock().unwrap().is_some() {
        return Err("Wait for the running job to finish first.".into());
    }
    geo::set_settings(&mut state.reader.lock().unwrap(), &settings).map_err(err)
}

#[tauri::command(async)]
pub fn dup_scan(app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let level = db::get_setting(&state.reader.lock().unwrap(), "dup_sensitivity").ok().flatten().unwrap_or_else(|| "normal".into());
    start_job(app, &state, "dup_scan", serde_json::json!({}), false, dup_scan_work(level))
}

#[tauri::command(async)]
pub fn dup_get_sensitivity(state: State<AppState>) -> CmdResult<String> {
    Ok(db::get_setting(&state.reader.lock().unwrap(), "dup_sensitivity").map_err(err)?.unwrap_or_else(|| "normal".into()))
}

#[tauri::command(async)]
pub fn dup_set_sensitivity(level: String, state: State<AppState>) -> CmdResult<()> {
    if !["strict", "normal", "loose"].contains(&level.as_str()) {
        return Err("Sensitivity must be strict, normal or loose.".into());
    }
    db::set_setting(&state.reader.lock().unwrap(), "dup_sensitivity", &level).map_err(err)
}

#[tauri::command(async)]
pub fn dup_overview(tier: Option<String>, sort: Option<String>, state: State<AppState>) -> CmdResult<dedupe::Overview> {
    dedupe::overview(&state.reader.lock().unwrap(), tier.as_deref(), sort.as_deref().unwrap_or("size")).map_err(err)
}

#[tauri::command(async)]
pub fn dup_group(id: i64, state: State<AppState>) -> CmdResult<dedupe::GroupInfo> {
    dedupe::get_group(&state.reader.lock().unwrap(), id).map_err(err)
}

#[tauri::command(async)]
pub fn dup_merge(group_id: i64, primary_id: i64, state: State<AppState>) -> CmdResult<dedupe::MergeResult> {
    dedupe::merge_group(&mut state.reader.lock().unwrap(), group_id, primary_id).map_err(err)
}

#[tauri::command(async)]
pub fn dup_dismiss(group_id: i64, state: State<AppState>) -> CmdResult<()> {
    dedupe::dismiss_group(&mut state.reader.lock().unwrap(), group_id).map_err(err)
}

#[tauri::command(async)]
pub fn dup_merge_all_exact(state: State<AppState>) -> CmdResult<Vec<i64>> {
    dedupe::merge_all_exact(&mut state.reader.lock().unwrap()).map_err(err)
}

#[tauri::command(async)]
pub fn dup_undo(group_ids: Vec<i64>, state: State<AppState>) -> CmdResult<usize> {
    let mut conn = state.reader.lock().unwrap();
    let mut n = 0;
    for id in group_ids {
        dedupe::undo_merge(&mut conn, id).map_err(err)?;
        n += 1;
    }
    Ok(n)
}

fn conn_progress(conn: &Connection, id: i64, done: usize, total: usize) -> rusqlite::Result<usize> {
    conn.execute("UPDATE jobs SET progress_done = ?1, progress_total = ?2 WHERE id = ?3", rusqlite::params![done as i64, total as i64, id])
}

/// Ask the running job (if any) to stop and wait for it to wind down, so closing the window never leaves a job
/// half-recorded. Returns whether nothing is running any more. Imports stop within a file or two.
pub fn stop_running_job(running: &Mutex<Option<(i64, Arc<AtomicBool>)>>, wait: Duration) -> bool {
    if let Some((_, flag)) = &*running.lock().unwrap() {
        flag.store(true, Ordering::Relaxed);
    }
    let start = Instant::now();
    while running.lock().unwrap().is_some() {
        if start.elapsed() > wait {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

#[tauri::command(async)]
pub fn cancel_job(id: i64, state: State<AppState>) -> bool {
    match &*state.running.lock().unwrap() {
        Some((jid, flag)) if *jid == id => {
            flag.store(true, Ordering::Relaxed);
            true
        }
        _ => false,
    }
}

/// `thumb://localhost/<size>/<asset id>` — served straight from the disk cache, no base64 over IPC.
pub fn thumb_response(app: &AppHandle, uri_path: &str) -> Response<Vec<u8>> {
    let not_found = || Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()).unwrap();
    let mut parts = uri_path.trim_matches('/').split('/');
    let (Some(size), Some(id)) = (parts.next().and_then(|s| s.parse::<u32>().ok()), parts.next().and_then(|s| s.parse::<i64>().ok())) else {
        return not_found();
    };
    if !thumbs::SIZES.contains(&size) {
        return not_found();
    }
    let state = app.state::<AppState>();
    let hash: Option<Vec<u8>> = state.view.lock().unwrap().query_row("SELECT content_hash FROM assets WHERE id = ?1", [id], |r| r.get(0)).ok();
    let Some(hash) = hash else { return not_found() };
    let library = state.library.lock().unwrap().clone();
    let hex = ingest::hex(&hash);
    // fall back to the small size if the large one is missing
    let bytes = [size, 256].iter().find_map(|s| std::fs::read(thumbs::thumb_path(&library, *s, &hex)).ok());
    match bytes {
        Some(b) => Response::builder()
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
            .body(b)
            .unwrap(),
        None => not_found(),
    }
}

const MAX_CHUNK: u64 = 8 * 1024 * 1024;

/// Parse a single `Range: bytes=a-b` header into an inclusive (start, end) clamped to the file and `MAX_CHUNK`.
pub fn parse_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    if len == 0 {
        return None;
    }
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: u64 = n.parse().ok()?; // suffix: last n bytes
            (len.saturating_sub(n), len - 1)
        }
        (s, "") => (s.parse().ok()?, len - 1),
        (s, e) => (s.parse().ok()?, e.parse::<u64>().ok()?.min(len - 1)),
    };
    if start > end || start >= len {
        return None;
    }
    Some((start, end.min(start + MAX_CHUNK - 1)))
}

fn mime_for(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("tif") | Some("tiff") => "image/tiff",
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("avi") => "video/x-msvideo",
        Some("3gp") => "video/3gpp",
        _ => "application/octet-stream",
    }
}

/// Makes (or finds) the playable H.264 copy of a video the viewer cannot decode; `media://localhost/<id>/web` then serves it.
#[tauri::command]
pub async fn video_prepare(id: i64, state: State<'_, AppState>) -> CmdResult<()> {
    let (rel, hash): (String, Vec<u8>) = state.reader.lock().unwrap()
        .query_row("SELECT path, content_hash FROM assets WHERE id = ?1 AND kind = 'video'", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    let lib = state.library.lock().unwrap().clone();
    // Converting takes a while: off the main thread, or the window freezes until ffmpeg is done.
    tauri::async_runtime::spawn_blocking(move || crate::playback::ensure(&lib, &hex, &lib.join("originals").join(rel)).map(|_| ()).map_err(err)).await.map_err(err)?
}

/// The file behind `<asset id>`, or behind `<asset id>/web` (the converted copy made by `video_prepare`).
fn media_path(app: &AppHandle, uri_path: &str) -> Option<PathBuf> {
    let trimmed = uri_path.trim_matches('/');
    let (id_part, converted) = match trimmed.strip_suffix("/web") { Some(i) => (i, true), None => (trimmed, false) };
    let id = id_part.parse::<i64>().ok()?;
    let state = app.state::<AppState>();
    let (rel, hash): (String, Vec<u8>) = state.view.lock().unwrap().query_row("SELECT path, content_hash FROM assets WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
    let lib = state.library.lock().unwrap().clone();
    Some(if converted { crate::playback::cache_path(&lib, &ingest::hex(&hash)) } else { lib.join("originals").join(rel) })
}

/// The whole file and its type, for a browser that did not ask for a part of it: streamed, as a video can be larger than memory.
pub fn media_file(app: &AppHandle, uri_path: &str) -> Option<(std::fs::File, u64, &'static str)> {
    let path = media_path(app, uri_path)?;
    let f = std::fs::File::open(&path).ok()?;
    let len = f.metadata().ok()?.len();
    Some((f, len, mime_for(&path)))
}

/// `media://localhost/<asset id>` — the original file, with Range support so video can seek.
/// `<asset id>/web` is the converted copy made by `video_prepare`.
pub fn media_response(app: &AppHandle, uri_path: &str, range: Option<&str>) -> Response<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let status = |s: StatusCode| Response::builder().status(s).body(Vec::new()).unwrap();
    let Some(path) = media_path(app, uri_path) else { return status(StatusCode::NOT_FOUND) };
    let Ok(mut f) = std::fs::File::open(&path) else { return status(StatusCode::NOT_FOUND) };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return status(StatusCode::NOT_FOUND) };
    let base = |s: StatusCode| {
        Response::builder().status(s).header(header::CONTENT_TYPE, mime_for(&path)).header(header::ACCEPT_RANGES, "bytes")
    };
    match range {
        Some(h) => {
            let Some((start, end)) = parse_range(h, len) else {
                return Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{len}")).body(Vec::new()).unwrap();
            };
            let mut buf = vec![0u8; (end - start + 1) as usize];
            if f.seek(SeekFrom::Start(start)).and_then(|_| f.read_exact(&mut buf)).is_err() {
                return status(StatusCode::INTERNAL_SERVER_ERROR);
            }
            base(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}")).body(buf).unwrap()
        }
        None => {
            let mut buf = Vec::with_capacity(len as usize);
            if f.read_to_end(&mut buf).is_err() {
                return status(StatusCode::INTERNAL_SERVER_ERROR);
            }
            base(StatusCode::OK).body(buf).unwrap()
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn auto_matching_after_a_sync_only_runs_when_it_can() {
        let mut conn = crate::db::open_in_memory().unwrap();
        let report = devices::WaDbReport { name: "msgstore.db.crypt15".into(), local_path: "/nonexistent/x".into(), remote_mtime: 1, size: 1, pulled: false };
        // Nothing unsorted and nothing new: nothing to do.
        assert!(auto_match_chats(&mut conn, 1, "S", &report).is_none());
        // A new database but no key set: says so instead of failing the sync.
        let fresh = devices::WaDbReport { pulled: true, ..report.clone() };
        let r = auto_match_chats(&mut conn, 1, "S", &fresh).unwrap();
        assert!(r.unwrap_err().contains("backup key"));
        // A key reference but an unreadable backup: a plain message, no panic.
        put_setting(&conn, &key_setting(Some(1)), Some("not-a-real-item")).unwrap();
        put_setting(&conn, &format!("{}.key", key_setting(Some(1))), Some(&"ab".repeat(32))).unwrap();
        let r = auto_match_chats(&mut conn, 1, "S", &fresh).unwrap();
        assert!(r.unwrap_err().starts_with("Chats were not matched"));
    }

    #[test]
    fn closing_waits_for_the_job_to_wind_down() {
        let running: Arc<Mutex<Option<(i64, Arc<AtomicBool>)>>> = Arc::new(Mutex::new(None));
        assert!(stop_running_job(&running, Duration::from_millis(100)), "nothing running: returns at once");
        // a job that notices the flag after a little while and then clears itself, like run_job's thread does
        let flag = Arc::new(AtomicBool::new(false));
        *running.lock().unwrap() = Some((1, flag.clone()));
        let r2 = running.clone();
        std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) { std::thread::sleep(Duration::from_millis(5)); }
            std::thread::sleep(Duration::from_millis(100));
            *r2.lock().unwrap() = None;
        });
        assert!(stop_running_job(&running, Duration::from_secs(5)));
        // a job that never stops: give up instead of hanging the app forever
        *running.lock().unwrap() = Some((2, Arc::new(AtomicBool::new(false))));
        assert!(!stop_running_job(&running, Duration::from_millis(150)));
    }

    use super::*;

    #[test]
    fn range_parsing() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("bytes=50-10", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=0-", 0), None);
        // open-ended requests on a huge file are capped so we never load it whole
        assert_eq!(parse_range("bytes=0-", 1 << 40), Some((0, MAX_CHUNK - 1)));
    }

    #[test]
    fn a_crash_in_a_job_is_an_ordinary_failure() {
        let r = no_panic(|| -> anyhow::Result<()> { panic!("bad pixel") });
        assert!(r.unwrap_err().to_string().contains("bad pixel"));
        assert_eq!(no_panic(|| Ok(3)).unwrap(), 3);
    }

    #[test]
    fn a_damaged_database_does_not_keep_the_app_from_starting() {
        let (data, lib) = (tempfile::TempDir::new().unwrap(), tempfile::TempDir::new().unwrap());
        std::fs::write(data.path().join("library.db"), vec![0x5A; 8192]).unwrap();
        std::fs::write(data.path().join(LIBRARY_NOTE), lib.path().to_string_lossy().as_bytes()).unwrap();
        let st = AppState::new(data.path().to_path_buf()).unwrap();
        assert_eq!(*st.library.lock().unwrap(), lib.path(), "still knows where the photos are");
        let kept = restore::options(&st.reader.lock().unwrap(), lib.path()).unwrap().damaged.unwrap();
        assert_eq!(std::fs::read(data.path().join(kept)).unwrap(), vec![0x5A; 8192], "put aside, not deleted");
    }

    #[test]
    fn the_calendar_is_off_until_switched_on() {
        let conn = db::open_in_memory().unwrap();
        assert!(!features(&conn).calendar);
        db::set_setting(&conn, "feature_calendar", "1").unwrap();
        assert!(features(&conn).calendar);
    }

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn phone(conn: &Connection, serial: &str) -> i64 {
        conn.execute("INSERT INTO sources (kind, name, device_serial) VALUES ('phone', ?1, ?1)", [serial]).unwrap();
        conn.last_insert_rowid()
    }

    #[test]
    fn a_key_kept_by_an_earlier_version_moves_to_the_keychain() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("library.db");
        let conn = db::open(&path).unwrap();
        let id = phone(&conn, "MOVE1");
        for (k, v) in [("", "op://a/b/c"), (".remember", "1"), (".key", KEY)] { db::set_setting(&conn, &format!("wa_key_ref.{id}{k}"), v).unwrap(); }
        assert_eq!((key_state(&conn, Some(id)).stored, key_state(&conn, Some(id)).place), (true, Some("onepassword")));
        assert_eq!(move_keys_to_keychain(&path).unwrap(), 1);
        let s = key_source(&conn, Some(id));
        assert!(s.in_keychain && s.legacy.is_none());
        assert_eq!(crate::keychain::load(&s.account).unwrap().unwrap().as_str(), KEY);
        drop(conn);
        for f in ["library.db", "library.db-wal"] {
            let bytes = std::fs::read(dir.path().join(f)).unwrap_or_default();
            assert!(!bytes.windows(KEY.len()).any(|w| w == KEY.as_bytes()), "no trace left in {f}");
        }
    }

    #[test]
    fn a_locked_keychain_loses_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("library.db");
        let conn = db::open(&path).unwrap();
        let id = phone(&conn, "locked1");
        db::set_setting(&conn, &format!("wa_key_ref.{id}.key"), KEY).unwrap();
        assert!(move_keys_to_keychain(&path).is_err());
        assert!(key_source(&conn, Some(id)).legacy.is_some(), "still usable, and tried again next time");
    }

    #[test]
    fn a_key_is_tried_before_it_is_saved() {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(f.path(), crypt15::tests::make(KEY, b"SQLite format 3\0 and the rest")).unwrap();
        let problem = |k: &str, b| try_key(Some(k), "", b).problem;
        assert!(try_key(Some(KEY), "", Some(f.path())).ok);
        assert_eq!(problem(&KEY.replace('0', "1"), Some(f.path())), Some(secrets::KeyProblem::WrongKey));
        assert_eq!(problem(KEY, None), Some(secrets::KeyProblem::NoBackup));
        assert_eq!(problem("hunter2", Some(f.path())), Some(secrets::KeyProblem::NotAKey));
    }

    #[test]
    fn missing_keys_are_explained() {
        let conn = db::open_in_memory().unwrap();
        let id = phone(&conn, "NOKEY1");
        assert!(!key_source(&conn, Some(id)).is_set());
        let f = tempfile::NamedTempFile::new().unwrap();
        let why = |conn: &Connection| decrypt_backup(&key_source(conn, Some(id)), f.path(), Duration::from_secs(1)).unwrap_err();
        assert_eq!(why(&conn).problem, secrets::KeyProblem::NotFound);
        mark_kept(&conn, Some(id), true).unwrap(); // e.g. a library restored on another computer
        assert!(why(&conn).message.contains("not in this computer's keychain"));
        // typed in, not kept
        mark_kept(&conn, Some(id), false).unwrap();
        secrets::remember_for_a_while(&key_source(&conn, Some(id)).account, &zeroize::Zeroizing::new(KEY.into()));
        assert_eq!(key_state(&conn, Some(id)).place, Some("memory"));
    }

    #[test]
    fn the_guide_opens_by_itself_only_for_a_new_library() {
        let (conn, lib) = (db::open_in_memory().unwrap(), tempfile::TempDir::new().unwrap());
        assert!(onboarding(&conn, lib.path()).unwrap().suggest);
        std::fs::create_dir_all(lib.path().join("originals")).unwrap();
        std::fs::write(lib.path().join("originals/a.jpg"), b"x").unwrap();
        assert!(!onboarding(&conn, lib.path()).unwrap().suggest, "a lost library is restored instead");
        std::fs::remove_file(lib.path().join("originals/a.jpg")).unwrap();
        db::set_setting(&conn, "onboarding_done", "1").unwrap();
        assert!(!onboarding(&conn, lib.path()).unwrap().suggest);
    }
}
