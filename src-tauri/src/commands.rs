//! Tauri commands, app state, job bookkeeping and the `thumb://` protocol.

use crate::{db, ingest, query, thumbs};
use rusqlite::Connection;
use serde::Serialize;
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
    pub library: Mutex<PathBuf>,
    /// At most one import runs at a time: (job id, cancel flag).
    pub running: Mutex<Option<(i64, Arc<AtomicBool>)>>,
}

impl AppState {
    pub fn new(app_data: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&app_data)?;
        let db_path = app_data.join("library.db");
        let mut conn = db::open(&db_path)?;
        conn.execute(
            "UPDATE jobs SET state = 'interrupted', finished_at = strftime('%s','now') WHERE state IN ('queued','running')",
            [],
        )?;
        let library = match db::get_setting(&conn, "library_path")? {
            Some(p) => PathBuf::from(p),
            None => {
                let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| app_data.clone());
                let p = home.join("Pictures").join("PhotoArchive");
                db::set_setting(&conn, "library_path", &p.to_string_lossy())?;
                p
            }
        };
        // The UI promises "removed after 30 days"; enforce it at startup.
        let _ = query::purge_expired(&mut conn, &library, 30);
        Ok(Self { reader: Mutex::new(db::open_reader(&db_path)?), db_path, library: Mutex::new(library), running: Mutex::new(None) })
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

#[tauri::command]
pub fn library_info(state: State<AppState>) -> CmdResult<LibraryInfo> {
    let items = query::count_items(&state.reader.lock().unwrap()).map_err(err)?;
    Ok(LibraryInfo { path: state.library.lock().unwrap().to_string_lossy().into_owned(), items })
}

#[tauri::command]
pub fn set_library(path: String, state: State<AppState>) -> CmdResult<()> {
    if state.running.lock().unwrap().is_some() {
        return Err("An import is running; wait for it to finish first.".into());
    }
    let p = PathBuf::from(&path);
    std::fs::create_dir_all(&p).map_err(err)?;
    db::set_setting(&state.reader.lock().unwrap(), "library_path", &path).map_err(err)?;
    *state.library.lock().unwrap() = p;
    Ok(())
}

#[tauri::command]
pub fn get_sections(granularity: String, filter: Option<query::Filter>, state: State<AppState>) -> CmdResult<Vec<query::Section>> {
    query::get_sections(&state.reader.lock().unwrap(), &granularity, &filter.unwrap_or_default()).map_err(err)
}

#[tauri::command]
pub fn get_items(offset: i64, limit: i64, filter: Option<query::Filter>, state: State<AppState>) -> CmdResult<Vec<query::Item>> {
    query::get_items(&state.reader.lock().unwrap(), offset, limit, &filter.unwrap_or_default()).map_err(err)
}

#[tauri::command]
pub fn get_item_detail(id: i64, state: State<AppState>) -> CmdResult<query::Detail> {
    let mut d = query::get_detail(&state.reader.lock().unwrap(), id).map_err(err)?;
    // The UI wants a real location for "reveal in folder / copy path".
    d.path = state.library.lock().unwrap().join("originals").join(&d.path).to_string_lossy().into_owned();
    Ok(d)
}

#[tauri::command]
pub fn set_favorite(ids: Vec<i64>, favorite: bool, state: State<AppState>) -> CmdResult<usize> {
    query::set_favorite(&state.reader.lock().unwrap(), &ids, favorite).map_err(err)
}

#[tauri::command]
pub fn set_trashed(ids: Vec<i64>, trashed: bool, state: State<AppState>) -> CmdResult<usize> {
    query::set_trashed(&state.reader.lock().unwrap(), &ids, trashed).map_err(err)
}

#[tauri::command]
pub fn trash_stats(ids: Option<Vec<i64>>, state: State<AppState>) -> CmdResult<query::TrashStats> {
    query::trash_stats(&state.reader.lock().unwrap(), ids.as_deref()).map_err(err)
}

#[tauri::command]
pub fn delete_permanently(ids: Vec<i64>, state: State<AppState>) -> CmdResult<query::TrashStats> {
    let library = state.library.lock().unwrap().clone();
    query::delete_permanently(&mut state.reader.lock().unwrap(), &library, &ids).map_err(err)
}

#[tauri::command]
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
    pub summary: Option<ingest::Summary>,
    pub error: Option<String>,
}

#[tauri::command]
pub fn import_folder(path: String, app: AppHandle, state: State<AppState>) -> CmdResult<i64> {
    let mut running = state.running.lock().unwrap();
    if running.is_some() {
        return Err("An import is already running.".into());
    }
    let library = state.library.lock().unwrap().clone();
    let mut conn = db::open(&state.db_path).map_err(err)?;
    let progress_conn = db::open_reader(&state.db_path).map_err(err)?; // separate handle so the callback can record progress
    conn.execute(
        "INSERT INTO jobs (kind, state, payload_json, created_at) VALUES ('import_folder','running',?1,strftime('%s','now'))",
        [serde_json::json!({ "path": path }).to_string()],
    )
    .map_err(err)?;
    let id = conn.last_insert_rowid();
    let cancel = Arc::new(AtomicBool::new(false));
    *running = Some((id, cancel.clone()));
    drop(running);

    std::thread::spawn(move || {
        let emit = |ev: JobEvent| {
            let _ = app.emit("job-progress", ev);
        };
        let mut last = Instant::now() - Duration::from_secs(1);
        let result = ingest::import_folder(&mut conn, &library, &PathBuf::from(&path), &cancel, &mut |p| {
            // ~10 Hz, but always deliver the final tick
            if last.elapsed() >= Duration::from_millis(100) || p.done == p.total {
                last = Instant::now();
                let _ = conn_progress(&progress_conn, id, p);
                emit(JobEvent { id, kind: "import_folder", state: "running", done: p.done, total: p.total, summary: None, error: None });
            }
        });
        let (state_s, summary, error): (&'static str, _, _) = match result {
            Ok(s) if s.cancelled => ("cancelled", Some(s), None),
            Ok(s) => ("done", Some(s), None),
            Err(e) => ("failed", None, Some(format!("{e:#}"))),
        };
        let _ = conn.execute(
            "UPDATE jobs SET state = ?1, summary_json = ?2, error = ?3, finished_at = strftime('%s','now') WHERE id = ?4",
            rusqlite::params![state_s, summary.as_ref().map(|s| serde_json::to_string(s).unwrap_or_default()), error, id],
        );
        *app.state::<AppState>().running.lock().unwrap() = None;
        emit(JobEvent { id, kind: "import_folder", state: state_s, done: 0, total: 0, summary, error });
    });
    Ok(id)
}

fn conn_progress(conn: &Connection, id: i64, p: ingest::Progress) -> rusqlite::Result<usize> {
    conn.execute("UPDATE jobs SET progress_done = ?1, progress_total = ?2 WHERE id = ?3", rusqlite::params![p.done as i64, p.total as i64, id])
}

#[tauri::command]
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
    let hash: Option<Vec<u8>> = state.reader.lock().unwrap().query_row("SELECT content_hash FROM assets WHERE id = ?1", [id], |r| r.get(0)).ok();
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

/// `media://localhost/<asset id>` — the original file, with Range support so video can seek.
pub fn media_response(app: &AppHandle, uri_path: &str, range: Option<&str>) -> Response<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let status = |s: StatusCode| Response::builder().status(s).body(Vec::new()).unwrap();
    let Some(id) = uri_path.trim_matches('/').parse::<i64>().ok() else { return status(StatusCode::NOT_FOUND) };
    let state = app.state::<AppState>();
    let rel: Option<String> = state.reader.lock().unwrap().query_row("SELECT path FROM assets WHERE id = ?1", [id], |r| r.get(0)).ok();
    let Some(rel) = rel else { return status(StatusCode::NOT_FOUND) };
    let path = state.library.lock().unwrap().join("originals").join(rel);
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
}
