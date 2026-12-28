//! Getting a library back. Two ways in, which share the second half:
//! - from a snapshot in `backups/`: the saved database replaces the current one (which is saved first), then files in `originals/`
//!   that the snapshot does not know yet are added again;
//! - from the files alone, when there is no usable snapshot: everything in `originals/` is read again and the plain-text export in
//!   `sidecar/` puts favorites, albums, trips, chats, dates and names back.
//!
//! Originals are only ever read here, never written, moved or deleted.

use crate::meta::{self, Kind, Meta};
use crate::{backup, dates, db, ingest, thumbs};
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use walkdir::WalkDir;

const BATCH: usize = 64;
/// Set while a restore is under way, so one that was cancelled or cut off can be continued: "snapshot" or "rebuild".
const UNFINISHED: &str = "restore_unfinished";
/// Set when a damaged database was found at startup and put aside: the name of the file it was moved to.
pub const DAMAGED: &str = "db_damaged";

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// "snapshot" or "rebuild"
    pub mode: String,
    /// Files in `originals/` that were not in the database and were added.
    pub added: usize,
    /// Known photos whose file was found under another name.
    pub relinked: usize,
    /// Items the snapshot still had but which were deleted permanently (or merged away) after it was made.
    pub dropped: usize,
    /// Items whose original is not on disk.
    pub missing: usize,
    pub failed: usize,
    pub errors: Vec<String>,
    /// The backup made of the library as it was just before.
    pub saved_as: Option<String>,
    /// Named people waiting for a face scan before their names can be put back.
    pub people_waiting: usize,
    pub cancelled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub items: i64,
    pub backups: Vec<backup::BackupInfo>,
    /// The library is empty but the folder holds originals.
    pub can_rebuild: bool,
    /// A restore that was stopped half-way and can be continued.
    pub unfinished: Option<String>,
    /// Where a damaged database was put aside at startup.
    pub damaged: Option<String>,
}

fn all_items(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM assets", [], |r| r.get(0))?)
}

pub fn unfinished(conn: &Connection) -> Option<String> {
    db::get_setting(conn, UNFINISHED).ok().flatten()
}

pub fn options(conn: &Connection, library: &Path) -> Result<Options> {
    let items = all_items(conn)?;
    let originals = library.join("originals");
    let can_rebuild = items == 0 && WalkDir::new(originals).into_iter().filter_map(|e| e.ok()).any(|e| e.file_type().is_file() && meta::kind_of(e.path()).is_some());
    Ok(Options { items, backups: backup::list(library), can_rebuild, unfinished: unfinished(conn), damaged: db::get_setting(conn, DAMAGED)? })
}

/// Restore from the named snapshot, or without one: continue what was stopped, else rebuild an empty library from its files.
pub fn run(conn: &mut Connection, library: &Path, data_dir: &Path, name: Option<&str>, cancel: &AtomicBool, progress: &mut dyn FnMut(usize, usize)) -> Result<Summary> {
    progress(0, 0);
    let mut s = Summary::default();
    match name {
        Some(n) => {
            s.saved_as = swap_in(conn, library, data_dir, n, cancel)?;
            if cancel.load(Ordering::Relaxed) && unfinished(conn).is_none() {
                s.cancelled = true; // stopped before anything was replaced
                return Ok(s);
            }
            s.mode = "snapshot".into();
        }
        None => match unfinished(conn) {
            Some(mode) => s.mode = mode,
            None if all_items(conn)? > 0 => bail!("The library is not empty. Rebuilding from files is only for a library that lost its database."),
            None => {
                db::set_setting(conn, UNFINISHED, "rebuild")?;
                s.mode = "rebuild".into();
            }
        },
    }
    let mut side = Sidecar::load(library);
    index_originals(conn, library, &mut side, cancel, progress, &mut s)?;
    if s.cancelled {
        return Ok(s);
    }
    let tx = conn.transaction()?;
    s.dropped = drop_removed(&tx, library, &side)?;
    if s.mode == "rebuild" {
        s.people_waiting = curate(&tx, library, &mut side)?;
    }
    tx.execute("DELETE FROM settings WHERE key IN (?1, ?2)", [UNFINISHED, DAMAGED])?;
    tx.commit()?;
    let paths: Vec<String> = conn.prepare("SELECT path FROM assets")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    s.missing = paths.par_iter().filter(|p| !library.join("originals").join(p).is_file()).count();
    Ok(s)
}

// ---------- replacing the database ----------

/// Replace the live database with a snapshot. The snapshot is checked and brought up to date in a copy first, the current state is
/// saved, and the replacement itself is one transaction: whatever goes wrong, the library is either as before or restored.
fn swap_in(conn: &mut Connection, library: &Path, data_dir: &Path, name: &str, cancel: &AtomicBool) -> Result<Option<String>> {
    if !backup::list(library).iter().any(|b| b.name == name) {
        bail!("That backup is not there any more.");
    }
    let tmp = tempfile::Builder::new().prefix("restore-").tempdir_in(data_dir).context("cannot prepare the restore")?;
    let copy = tmp.path().join("library.db");
    fs::copy(library.join("backups").join(name), &copy).context("the backup could not be read")?;
    check(&copy).with_context(|| format!("{name} cannot be used"))?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let was_unfinished = unfinished(conn).is_some();
    let live_path: PathBuf = conn.path().map(PathBuf::from).context("no database")?;
    let saved = match all_items(conn) {
        Ok(0) => None,
        state => match state.and_then(|_| backup::snapshot_keeping(conn, library, Some(name))) {
            Ok(b) => {
                // Also refresh the plain-text export: it tells what happened to files after the snapshot was made.
                if !was_unfinished { backup::export_sidecar(conn, library)?; }
                Some(b.name)
            }
            // A damaged database cannot be saved cleanly, and is the very reason to restore: keep its raw files instead.
            Err(e) if db::is_damaged(&e) => Some(db::copy_aside(&live_path)?),
            Err(e) => return Err(e.context("The current library could not be saved first, so nothing was changed")),
        },
    };

    let ready = db::open(&copy).with_context(|| format!("{name} could not be brought up to date"))?;
    // These belong to this computer and this moment, not to the backup.
    let carry = |sql: &str| ready.execute_batch(sql);
    if ready.execute("ATTACH DATABASE ?1 AS live", [live_path.to_string_lossy().as_ref()]).is_ok() {
        // Failures only mean the live database is unreadable; the restore is still right without them.
        let _ = carry("BEGIN; DELETE FROM main.jobs; INSERT INTO main.jobs SELECT * FROM live.jobs; COMMIT;").or_else(|_| carry("ROLLBACK"));
        let _ = carry("INSERT OR REPLACE INTO main.settings SELECT * FROM live.settings WHERE key IN ('web_enabled','web_port')");
        ready.execute_batch("DETACH DATABASE live")?;
    }
    db::set_setting(&ready, "library_path", &library.to_string_lossy())?;
    db::set_setting(&ready, UNFINISHED, "snapshot")?;
    // The 30 days in the trash start again. Otherwise an old backup's trash would be deleted for good at the next start.
    ready.execute("UPDATE assets SET trashed_at = strftime('%s','now') WHERE trashed_at IS NOT NULL", [])?;

    if cancel.load(Ordering::Relaxed) {
        return Ok(saved);
    }
    replace(&ready, conn)?;
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    Ok(saved)
}

/// Is this a complete database of this app that this version can read?
fn check(path: &Path) -> Result<()> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let ok: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).context("it is damaged")?;
    if ok != "ok" {
        bail!("it is damaged");
    }
    let version: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > db::latest_version() {
        bail!("it was made by a newer version of the app");
    }
    let known: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('assets','occurrences','settings')", [], |r| r.get(0))?;
    if version < 1 || known < 3 {
        bail!("it is not a photo library");
    }
    Ok(())
}

/// Copy a whole database over another one that is in use. Other connections see either the old or the new content.
fn replace(from: &Connection, to: &mut Connection) -> Result<()> {
    use rusqlite::backup::{Backup, StepResult};
    let b = Backup::new(from, to)?;
    for _ in 0..300 {
        match b.step(-1)? {
            StepResult::Done => return Ok(()),
            _ => std::thread::sleep(Duration::from_millis(100)), // someone is writing: wait for them
        }
    }
    bail!("The library is busy, so nothing was changed. Try again in a moment.")
}

// ---------- the plain-text export ----------

fn lines(library: &Path, file: &str) -> Vec<Value> {
    // A damaged line costs that line, not the rest.
    fs::read_to_string(library.join("sidecar").join(file)).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().filter(|s| !s.is_empty())
}
fn flag(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}
fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() { return None; }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}
fn id_of(conn: &Connection, hash: &str) -> Result<Option<i64>> {
    let Some(h) = unhex(hash) else { return Ok(None) };
    Ok(conn.query_row("SELECT id FROM assets WHERE content_hash = ?1", [h], |r| r.get(0)).optional()?)
}
fn ids_of(conn: &Connection, hashes: &Value) -> Result<Vec<i64>> {
    let mut out = vec![];
    for h in hashes.as_array().into_iter().flatten().filter_map(|h| h.as_str()) {
        out.extend(id_of(conn, h)?);
    }
    Ok(out)
}

#[derive(Default)]
struct Sidecar {
    items: HashMap<String, Value>,
    occurrences: HashMap<String, Vec<Value>>,
    chats: HashMap<String, Value>,
    sources: HashMap<(String, String), Value>,
    removed: Vec<Value>,
    // rows already looked up or made
    chat_ids: HashMap<String, i64>,
    source_ids: HashMap<(String, String), i64>,
}

impl Sidecar {
    fn load(library: &Path) -> Self {
        let mut s = Sidecar { removed: lines(library, "removed.jsonl"), ..Default::default() };
        for v in lines(library, "items.jsonl") {
            if let Some(h) = text(&v, "hash").map(String::from) { s.items.insert(h, v); }
        }
        let mut occ = lines(library, "occurrences.jsonl");
        if occ.is_empty() {
            // Exports from before `occurrences.jsonl` only list what was in a chat.
            occ = lines(library, "chat_items.jsonl");
            for v in &mut occ {
                v["wa"] = true.into();
                if v["chatKey"].is_null() { v["chatKey"] = v["chat"].clone(); }
            }
        }
        for v in occ {
            if let Some(h) = text(&v, "hash").map(String::from) { s.occurrences.entry(h).or_default().push(v); }
        }
        for v in lines(library, "chats.jsonl") {
            if let Some(k) = text(&v, "key").or(text(&v, "jid")).map(String::from) { s.chats.insert(k, v); }
        }
        for v in lines(library, "sources.jsonl") {
            if let (Some(k), Some(n)) = (text(&v, "kind"), text(&v, "name")) { s.sources.insert((k.into(), n.into()), v.clone()); }
        }
        s
    }

    fn source(&mut self, conn: &Connection, kind: &str, name: &str) -> Result<i64> {
        let key = (kind.to_string(), name.to_string());
        if let Some(id) = self.source_ids.get(&key) {
            return Ok(*id);
        }
        let v = self.sources.get(&key).cloned().unwrap_or_default();
        // A phone is recognised by its serial number: it may have been renamed since.
        let mut id: Option<i64> = match text(&v, "serial") {
            Some(sn) => conn.query_row("SELECT id FROM sources WHERE kind = ?1 AND device_serial = ?2", [kind, sn], |r| r.get(0)).optional()?,
            None => None,
        };
        if id.is_none() {
            id = conn.query_row("SELECT id FROM sources WHERE kind = ?1 AND name = ?2", [kind, name], |r| r.get(0)).optional()?;
        }
        let id = match id {
            Some(id) => id,
            None => {
                conn.execute(
                    "INSERT INTO sources (kind, name, owner, device_serial, device_model, config_json, last_sync_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                    params![kind, name, text(&v, "owner"), text(&v, "serial"), text(&v, "model"), text(&v, "config"), v["lastSyncAt"].as_i64()],
                )?;
                conn.last_insert_rowid()
            }
        };
        self.source_ids.insert(key, id);
        Ok(id)
    }

    fn chat(&mut self, conn: &Connection, key: &str) -> Result<Option<i64>> {
        if let Some(id) = self.chat_ids.get(key) {
            return Ok(Some(*id));
        }
        let Some(v) = self.chats.get(key).cloned() else { return Ok(None) };
        let name = text(&v, "name").unwrap_or("Chat");
        let found: Option<i64> = match text(&v, "jid") {
            Some(jid) => conn
                .query_row("SELECT id FROM chats WHERE jid = ?1 UNION ALL SELECT chat_id FROM chat_jid_alias WHERE jid = ?1 LIMIT 1", [jid], |r| r.get(0))
                .optional()?,
            None => conn.query_row("SELECT id FROM chats WHERE jid IS NULL AND display_name = ?1 LIMIT 1", [name], |r| r.get(0)).optional()?,
        };
        let id = match found {
            Some(id) => id,
            None => {
                conn.execute(
                    "INSERT INTO chats (jid, display_name, alias, is_group, hidden) VALUES (?1,?2,?3,?4,?5)",
                    params![text(&v, "jid"), name, text(&v, "alias"), flag(&v, "isGroup"), flag(&v, "hidden")],
                )?;
                let id = conn.last_insert_rowid();
                for a in v["aliases"].as_array().into_iter().flatten().filter_map(|a| a.as_str()) {
                    conn.execute("INSERT OR IGNORE INTO chat_jid_alias (jid, chat_id) VALUES (?1, ?2)", params![a, id])?;
                }
                id
            }
        };
        self.chat_ids.insert(key.to_string(), id);
        Ok(Some(id))
    }
}

// ---------- files the database does not know ----------

enum Read {
    Known { rel: String, hash: [u8; 32] },
    New { rel: String, path: PathBuf, kind: Kind, size: u64, mtime: i64, hash: [u8; 32], meta: Box<Meta>, has_thumb: bool },
    Failed(String),
    Skipped,
}

/// Add everything in `originals/` the database has no row for. Files stay exactly where they are.
fn index_originals(conn: &mut Connection, library: &Path, side: &mut Sidecar, cancel: &AtomicBool, progress: &mut dyn FnMut(usize, usize), s: &mut Summary) -> Result<()> {
    let root = library.join("originals");
    let known_paths: HashSet<String> = conn.prepare("SELECT path FROM assets")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let known: HashSet<Vec<u8>> = conn.prepare("SELECT content_hash FROM assets")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let todo: Vec<(String, PathBuf, Kind)> = WalkDir::new(&root)
        .sort_by_file_name()
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let kind = meta::kind_of(e.path())?;
            let rel = e.path().strip_prefix(&root).ok()?.to_str()?.to_string();
            (!known_paths.contains(&rel)).then(|| (rel, e.into_path(), kind))
        })
        .collect();
    // Deleted for good, but the file could not be removed at the time: it stays deleted.
    let gone: HashSet<String> = side.removed.iter().filter(|v| !flag(v, "allowed")).filter_map(|v| text(v, "hash").map(String::from)).collect();

    let total = todo.len();
    let mut done = 0;
    progress(0, total);
    for chunk in todo.chunks(BATCH) {
        if cancel.load(Ordering::Relaxed) {
            s.cancelled = true;
            break;
        }
        let read: Vec<Read> = chunk.par_iter().map(|(rel, path, kind)| read_file(library, rel, path, *kind, &known, &gone, cancel)).collect();
        let tx = conn.transaction()?;
        for r in read {
            match r {
                Read::Skipped => {}
                Read::Failed(e) => {
                    s.failed += 1;
                    if s.errors.len() < 50 { s.errors.push(e); }
                }
                Read::Known { rel, hash } => relink(&tx, &root, &rel, &hash, s)?,
                Read::New { rel, path, kind, size, mtime, hash, meta, has_thumb } => {
                    if tx.query_row("SELECT 1 FROM assets WHERE content_hash = ?1", [hash.as_slice()], |_| Ok(())).optional()?.is_some() {
                        relink(&tx, &root, &rel, &hash, s)?; // a second copy within this batch or an earlier one
                        continue;
                    }
                    let date = guess_date(&meta, &rel, mtime);
                    let geo = meta.lat.zip(meta.lon).map(|_| "exif");
                    tx.execute(
                        "INSERT INTO assets (id, kind, path, size_bytes, content_hash, width, height, duration_ms, orientation, taken_at_utc, utc_offset_min, taken_at_source,
                            lat, lon, geo_source, camera_make, camera_model, imported_at, has_thumb)
                         VALUES (1 + max(coalesce((SELECT max(id) FROM assets), 0), coalesce((SELECT max(asset_id) FROM removed_assets), 0)),
                            ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
                        params![
                            kind.as_str(), rel, size as i64, hash.as_slice(), meta.width, meta.height, meta.duration_ms, meta.orientation,
                            date.utc, date.offset_min, date.source.as_str(), meta.lat, meta.lon, geo, meta.make, meta.model, mtime, has_thumb
                        ],
                    )?;
                    let id = tx.last_insert_rowid();
                    recall(&tx, id, &ingest::hex(&hash), &path, size, mtime, library, side)?;
                    s.added += 1;
                }
            }
        }
        tx.commit()?;
        done += chunk.len();
        progress(done, total);
    }
    let _ = fs::remove_dir_all(library.join(".staging")); // video poster frames
    s.cancelled |= cancel.load(Ordering::Relaxed);
    Ok(())
}

fn read_file(library: &Path, rel: &str, path: &Path, kind: Kind, known: &HashSet<Vec<u8>>, gone: &HashSet<String>, cancel: &AtomicBool) -> Read {
    if cancel.load(Ordering::Relaxed) {
        return Read::Skipped;
    }
    let (hash, md) = match ingest::hash_file(path).and_then(|h| Ok((h, fs::metadata(path)?))) {
        Ok(x) => x,
        Err(e) => return Read::Failed(format!("{rel}: {e:#}")),
    };
    let hex = ingest::hex(&hash);
    if known.contains(hash.as_slice()) {
        return Read::Known { rel: rel.into(), hash };
    }
    if gone.contains(&hex) {
        return Read::Skipped;
    }
    let meta = std::panic::catch_unwind(|| meta::extract(path, kind)).unwrap_or_default();
    let has_thumb = thumbs::SIZES.iter().all(|s| thumbs::thumb_path(library, *s, &hex).is_file())
        || std::panic::catch_unwind(|| match kind {
            Kind::Photo => thumbs::generate_photo(path, library, &hex, meta.orientation),
            Kind::Video => thumbs::generate_video(path, library, &hex),
        }.is_ok())
        .unwrap_or(false);
    let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    Read::New { rel: rel.into(), path: path.into(), kind, size: md.len(), mtime, hash, meta: Box::new(meta), has_thumb }
}

/// These bytes are in the library already. If its own file is gone, this one takes its place; otherwise it is a spare copy.
fn relink(conn: &Connection, root: &Path, rel: &str, hash: &[u8; 32], s: &mut Summary) -> Result<()> {
    let (id, path): (i64, String) = conn.query_row("SELECT id, path FROM assets WHERE content_hash = ?1", [hash.as_slice()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if !root.join(path).is_file() {
        conn.execute("UPDATE assets SET path = ?2 WHERE id = ?1", params![id, rel])?;
        s.relinked += 1;
    }
    Ok(())
}

/// The date the file itself tells. Files in the library carry the time they were imported, not the original file time, so when
/// nothing better is known the `YYYY/MM` folder they were filed under is the better guess.
fn guess_date(meta: &Meta, rel: &str, mtime: i64) -> dates::ResolvedDate {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let d = dates::resolve(meta.exif_stamp, meta.video_stamp, name, mtime);
    if d.source != dates::DateSource::Mtime || dates::local_day(d.utc, d.offset_min).get(..7).map(|m| m.replace('-', "/")).as_deref() == rel.get(..7) {
        return d;
    }
    let mut p = rel.split('/');
    let month = p.next().and_then(|y| y.parse().ok()).zip(p.next().and_then(|m| m.parse().ok())).and_then(|(y, m)| chrono::NaiveDate::from_ymd_opt(y, m, 1)).and_then(|d| d.and_hms_opt(12, 0, 0));
    match month {
        Some(local) => {
            let off = dates::system_offset_at(local.and_utc().timestamp());
            dates::ResolvedDate { utc: local.and_utc().timestamp() - off as i64 * 60, offset_min: off, source: dates::DateSource::Mtime }
        }
        None => d,
    }
}

/// Put back what the export knows about one file: its date and place, whether it was in the trash, and where it came from.
fn recall(conn: &Connection, id: i64, hex: &str, path: &Path, size: u64, mtime: i64, library: &Path, side: &mut Sidecar) -> Result<()> {
    if let Some(v) = side.items.get(hex) {
        if let (Some(t), Some(src)) = (v["takenAtUtc"].as_i64(), text(v, "takenAtSource").filter(|s| ["exif", "video_meta", "filename", "mtime", "manual"].contains(s))) {
            conn.execute("UPDATE assets SET taken_at_utc = ?2, utc_offset_min = ?3, taken_at_source = ?4 WHERE id = ?1", params![id, t, v["utcOffsetMin"].as_i64().unwrap_or(0), src])?;
        }
        if let (Some(lat), Some(lon)) = (v["lat"].as_f64(), v["lon"].as_f64()) {
            conn.execute("UPDATE assets SET lat = ?2, lon = ?3, geo_source = ?4 WHERE id = ?1", params![id, lat, lon, text(v, "geoSource")])?;
        }
        if let Some(t) = v["importedAt"].as_i64() {
            conn.execute("UPDATE assets SET imported_at = ?2 WHERE id = ?1", [id, t])?;
        }
        if flag(v, "trashed") {
            conn.execute("UPDATE assets SET trashed_at = strftime('%s','now') WHERE id = ?1", [id])?;
        }
        if flag(v, "tripExcluded") {
            conn.execute("INSERT OR IGNORE INTO trip_excluded (asset_id) VALUES (?1)", [id])?;
        }
        if flag(v, "classLocked") {
            let class = text(v, "class").filter(|c| ["gif", "sticker", "screenshot", "meme"].contains(c));
            conn.execute("UPDATE assets SET media_class = ?2, media_class_at = strftime('%s','now'), class_locked = 1 WHERE id = ?1", params![id, class])?;
        }
    }
    let here = library.join("originals").to_string_lossy().into_owned();
    let file = path.to_string_lossy().into_owned();
    for v in side.occurrences.remove(hex).unwrap_or_default() {
        let source = match (text(&v, "kind"), text(&v, "source")) {
            (Some(k), Some(n)) if ["folder", "phone", "takeout"].contains(&k) => side.source(conn, k, n)?,
            _ => side.source(conn, "folder", &here)?,
        };
        let chat = match text(&v, "chatKey") { Some(k) => side.chat(conn, k)?, None => None };
        conn.execute(
            "INSERT OR IGNORE INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at, chat_id, wa, from_me, forwarded)
             VALUES (?1,?2,?3,?4,?5,coalesce(?6, strftime('%s','now')),?7,?8,?9,?10)",
            params![id, source, text(&v, "path").unwrap_or(&file), v["size"].as_i64().unwrap_or(size as i64), v["mtime"].as_i64().unwrap_or(mtime), v["seenAt"].as_i64(), chat, flag(&v, "wa"), v["fromMe"].as_i64(), v["forwarded"].as_i64()],
        )?;
    }
    // Everything has a place it came from; when that is forgotten, it is the library folder itself.
    let has: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM occurrences WHERE asset_id = ?1)", [id], |r| r.get(0))?;
    if !has {
        let source = side.source(conn, "folder", &here)?;
        conn.execute(
            "INSERT OR IGNORE INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at, wa) VALUES (?1,?2,?3,?4,?5,strftime('%s','now'),?6)",
            params![id, source, file, size as i64, mtime, is_wa_name(&file)],
        )?;
    }
    Ok(())
}

/// WhatsApp's own file names: `IMG-20240301-WA0001.jpg`.
fn is_wa_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let p: Vec<&str> = name.split(['-', '.']).collect();
    p.len() >= 3 && p[1].len() == 8 && p[1].bytes().all(|b| b.is_ascii_digit()) && p[2].len() >= 6 && p[2].starts_with("WA") && p[2][2..].bytes().all(|b| b.is_ascii_digit())
}

// ---------- decisions ----------

/// Apply deletions the database has not heard of. Only ever drops rows whose file is really gone.
fn drop_removed(conn: &Connection, library: &Path, side: &Sidecar) -> Result<usize> {
    let mut n = 0;
    for v in &side.removed {
        let Some((hex, hash)) = text(v, "hash").and_then(|h| Some((h, unhex(h)?))) else { continue };
        let kept = match text(v, "mergedInto") { Some(k) => id_of(conn, k)?, None => None };
        let row: Option<(i64, String)> = conn.query_row("SELECT id, path FROM assets WHERE content_hash = ?1", [&hash], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let id = match row {
            Some((_, path)) if library.join("originals").join(&path).is_file() => continue, // it is here after all
            Some((id, _)) => {
                if let Some(k) = kept.filter(|k| *k != id) {
                    // It was merged into another copy: what it had goes there.
                    conn.execute("UPDATE OR IGNORE occurrences SET asset_id = ?2 WHERE asset_id = ?1", [id, k])?;
                    conn.execute("UPDATE OR IGNORE album_assets SET asset_id = ?2 WHERE asset_id = ?1", [id, k])?;
                    conn.execute("UPDATE OR IGNORE trip_assets SET asset_id = ?2 WHERE asset_id = ?1", [id, k])?;
                    conn.execute("UPDATE assets SET favorited_at = coalesce(favorited_at, (SELECT favorited_at FROM assets WHERE id = ?1)), is_favorite = max(is_favorite, (SELECT is_favorite FROM assets WHERE id = ?1)) WHERE id = ?2", [id, k])?;
                }
                conn.execute("DELETE FROM assets WHERE id = ?1", [id])?;
                n += 1;
                id
            }
            None => conn.query_row("SELECT 1 + max(coalesce((SELECT max(id) FROM assets), 0), coalesce((SELECT max(asset_id) FROM removed_assets), 0))", [], |r| r.get(0))?,
        };
        debug_assert_eq!(hex.len(), hash.len() * 2);
        conn.execute(
            "INSERT INTO removed_assets (asset_id, content_hash, merged_into, removed_at, allowed) VALUES (?1,?2,?3,coalesce(?4, strftime('%s','now')),?5)
             ON CONFLICT(content_hash) DO UPDATE SET merged_into = excluded.merged_into, allowed = excluded.allowed",
            params![id, hash, kept, v["removedAt"].as_i64(), flag(v, "allowed")],
        )?;
    }
    Ok(n)
}

/// Settings that describe the library rather than this computer. Anything else in the export is ignored.
pub const PORTABLE: [&str; 7] = ["trip_params", "trip_homes", "trip_homes_auto", "dup_sensitivity", "faces_consent", "faces_auto", "feature_calendar"];

/// Favorites, albums, trips, dates, chats, calendar and names, from the export. Returns how many people wait for a face scan.
fn curate(conn: &Connection, library: &Path, side: &mut Sidecar) -> Result<usize> {
    for v in lines(library, "favorites.jsonl") {
        if let Some(id) = id_of(conn, text(&v, "hash").unwrap_or(""))? {
            conn.execute("UPDATE assets SET is_favorite = 1, favorited_at = coalesce(?2, strftime('%s','now')) WHERE id = ?1", params![id, v["favoritedAt"].as_i64()])?;
        }
    }
    for v in lines(library, "dates.jsonl") {
        if let (Some(id), Some(t)) = (id_of(conn, text(&v, "hash").unwrap_or(""))?, v["takenAtUtc"].as_i64()) {
            conn.execute("UPDATE assets SET taken_at_utc = ?2, utc_offset_min = ?3, taken_at_source = 'manual' WHERE id = ?1", params![id, t, v["utcOffsetMin"].as_i64().unwrap_or(0)])?;
        }
    }
    let mut keys: Vec<(String, String)> = side.sources.keys().cloned().collect();
    keys.sort();
    for (kind, name) in keys.into_iter().filter(|(k, _)| k == "phone") {
        side.source(conn, &kind, &name)?; // so phones keep their owner and folders even if nothing of theirs is left
    }
    let mut keys: Vec<String> = side.chats.keys().cloned().collect();
    keys.sort();
    for k in keys {
        side.chat(conn, &k)?;
    }
    for v in lines(library, "albums.jsonl") {
        let Some(name) = text(&v, "name") else { continue };
        let ids = ids_of(conn, &v["assets"])?;
        let cover = id_of(conn, text(&v, "cover").unwrap_or(""))?;
        conn.execute("INSERT INTO albums (name, cover_asset_id, created_at) VALUES (?1, ?2, strftime('%s','now'))", params![name, cover])?;
        let album = conn.last_insert_rowid();
        for (i, id) in ids.iter().enumerate() {
            conn.execute("INSERT OR IGNORE INTO album_assets (album_id, asset_id, added_at) VALUES (?1, ?2, ?3)", [album, *id, i as i64])?;
        }
    }
    for v in lines(library, "settings.jsonl") {
        if let (Some(k), Some(val)) = (text(&v, "key").filter(|k| PORTABLE.contains(k)), v["value"].as_str()) {
            db::set_setting(conn, k, val)?;
        }
    }
    for v in lines(library, "trips.jsonl") {
        let ids = ids_of(conn, &v["assets"])?;
        let (Some(name), Some(a), Some(b), false) = (text(&v, "name"), v["startUtc"].as_i64(), v["endUtc"].as_i64(), ids.is_empty()) else { continue };
        let cover = id_of(conn, text(&v, "cover").unwrap_or(""))?;
        conn.execute(
            "INSERT INTO trips (name, start_utc, end_utc, auto, locked, reviewed, cover_id, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,strftime('%s','now'))",
            params![name, a, b, v["auto"].as_bool().unwrap_or(true), flag(&v, "locked"), v["reviewed"].as_bool().unwrap_or(true), cover],
        )?;
        let trip = conn.last_insert_rowid();
        for id in ids {
            conn.execute("INSERT OR IGNORE INTO trip_assets (trip_id, asset_id, inferred) VALUES (?1, ?2, 0)", [trip, id])?;
        }
        crate::geo::refresh_trip(conn, trip, false)?;
    }
    let mut picks: BTreeMap<i64, BTreeMap<u32, i64>> = BTreeMap::new();
    for v in lines(library, "calendar.jsonl") {
        if let (Some(y), Some(slot), Some(id)) = (v["year"].as_i64(), v["slot"].as_u64().filter(|s| *s <= 12), id_of(conn, text(&v, "hash").unwrap_or(""))?) {
            picks.entry(y).or_default().insert(slot as u32, id);
        }
    }
    for (y, m) in picks {
        db::set_setting(conn, &format!("calendar.{y}"), &serde_json::to_string(&m)?)?;
    }
    // Names need faces to attach to, and those are only found by a scan. Keep the list out of the way of the next export.
    let people = lines(library, "people.jsonl");
    if !people.is_empty() {
        fs::create_dir_all(library.join("backups"))?;
        fs::copy(library.join("sidecar/people.jsonl"), waiting(library))?;
    }
    Ok(people.iter().filter_map(person_key).collect::<HashSet<_>>().len())
}

// ---------- names ----------

fn waiting(library: &Path) -> PathBuf {
    library.join("backups/people-to-name.jsonl")
}

/// The user deleted all face data: the names waiting to be put back go too.
pub fn forget_people(library: &Path) {
    let _ = fs::remove_file(waiting(library));
}

/// Two people can share a name, so newer exports also number them.
fn person_key(v: &Value) -> Option<String> {
    let name = text(v, "person")?;
    Some(match v["personId"].as_i64() { Some(i) => format!("{i}:{name}"), None => name.into() })
}

/// After a face scan of a rebuilt library: give people their names back by where their faces were in the pictures.
/// Groups the user has named in the meantime are left alone. Returns how many people got their name.
pub fn name_people(conn: &mut Connection, library: &Path) -> Result<usize> {
    let Ok(list) = fs::read_to_string(waiting(library)) else { return Ok(0) };
    let mut votes: HashMap<i64, HashMap<String, usize>> = HashMap::new();
    let mut who: HashMap<String, (String, bool)> = HashMap::new();
    for v in list.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let (Some(key), Some(name), Some(id)) = (person_key(&v), text(&v, "person"), id_of(conn, text(&v, "hash").unwrap_or(""))?) else { continue };
        let b: Vec<f64> = v["box"].as_array().into_iter().flatten().filter_map(|x| x.as_f64()).collect();
        let [x, y, w, h] = b[..] else { continue };
        who.entry(key.clone()).or_insert((name.to_string(), flag(&v, "hidden")));
        let faces: Vec<(i64, [f64; 4])> = conn
            .prepare("SELECT person_id, x, y, w, h FROM faces WHERE asset_id = ?1 AND person_id IS NOT NULL")?
            .query_map([id], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])))?
            .collect::<rusqlite::Result<_>>()?;
        let best = faces.iter().map(|(p, f)| (*p, overlap([x, y, w, h], *f))).max_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, o)| *o > 0.4);
        if let Some((p, _)) = best {
            *votes.entry(p).or_default().entry(key).or_default() += 1;
        }
    }
    let mut groups: BTreeMap<String, Vec<(usize, i64)>> = BTreeMap::new();
    for (person, v) in votes {
        let Some((key, n)) = v.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))) else { continue };
        let now: Option<String> = conn.query_row("SELECT name FROM people WHERE id = ?1", [person], |r| r.get(0))?;
        if now.is_none_or(|x| x.is_empty() || x == who[&key].0) {
            groups.entry(key).or_default().push((n, person));
        }
    }
    let named = groups.len();
    for (key, mut g) in groups {
        g.sort_by(|a, b| b.cmp(a));
        let (into, ids) = (g[0].1, g.iter().map(|x| x.1).collect::<Vec<_>>());
        crate::faces::merge(conn, &ids, into)?;
        let (name, hidden) = &who[&key];
        conn.execute("UPDATE people SET name = ?2, hidden = max(hidden, ?3) WHERE id = ?1", params![into, name, hidden])?;
    }
    let left: i64 = conn.query_row("SELECT count(*) FROM assets WHERE has_thumb = 1 AND trashed_at IS NULL AND id NOT IN (SELECT asset_id FROM face_scans)", [], |r| r.get(0))?;
    if left == 0 {
        forget_people(library);
    }
    Ok(named)
}

/// Intersection over union of two boxes given as x, y, width, height.
fn overlap(a: [f64; 4], b: [f64; 4]) -> f64 {
    let side = |i: usize| ((a[i] + a[i + 2]).min(b[i] + b[i + 2]) - a[i].max(b[i])).max(0.0);
    let both = side(0) * side(1);
    let union = a[2] * a[3] + b[2] * b[3] - both;
    if union > 0.0 { both / union } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    struct Lib { lib: TempDir, data: TempDir, src: TempDir, conn: Connection }

    fn photo(dir: &Path, name: &str, seed: u8) {
        let img = image::ImageBuffer::from_fn(64, 48, |x, y| image::Rgb([(x as u8).wrapping_mul(seed), (y as u8).wrapping_mul(3), seed]));
        fs::create_dir_all(dir).unwrap();
        img.save(dir.join(name)).unwrap();
    }
    fn import(l: &mut Lib) {
        ingest::import_folder(&mut l.conn, l.lib.path(), l.src.path(), &AtomicBool::new(false), &mut |_| {}).unwrap();
    }
    /// Three photos: a, b, c (ids by name through `id`).
    fn library() -> Lib {
        let (lib, data, src) = (TempDir::new().unwrap(), TempDir::new().unwrap(), TempDir::new().unwrap());
        let conn = db::open(&data.path().join("library.db")).unwrap();
        let mut l = Lib { lib, data, src, conn };
        for (i, n) in ["IMG_20240301_100000.jpg", "IMG_20240302_100000.jpg", "c.jpg"].iter().enumerate() { photo(l.src.path(), n, 11 * (i as u8 + 1)); }
        import(&mut l);
        l
    }
    fn id(c: &Connection, name: &str) -> i64 {
        c.query_row("SELECT id FROM assets WHERE path LIKE ?1", [format!("%{name}")], |r| r.get(0)).unwrap()
    }
    fn n(c: &Connection, sql: &str) -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() }
    fn go(l: &mut Lib, name: Option<&str>) -> Result<Summary> {
        run(&mut l.conn, l.lib.path(), l.data.path(), name, &AtomicBool::new(false), &mut |_, _| {})
    }
    fn lose_database(l: &mut Lib) {
        l.data = TempDir::new().unwrap();
        l.conn = db::open(&l.data.path().join("library.db")).unwrap();
    }
    fn files(l: &Lib) -> Vec<(PathBuf, Vec<u8>)> {
        WalkDir::new(l.lib.path().join("originals")).sort_by_file_name().into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).map(|e| (e.path().into(), fs::read(e.path()).unwrap())).collect()
    }

    #[test]
    fn going_back_undoes_later_choices_and_keeps_later_photos() {
        let mut l = library();
        let a = id(&l.conn, "0301_100000.jpg");
        l.conn.execute("UPDATE assets SET is_favorite = 1 WHERE id = ?1", [a]).unwrap();
        let b = backup::snapshot(&l.conn, l.lib.path()).unwrap().name;
        // afterwards: the favorite is lost, a photo is imported and dated by hand
        l.conn.execute("UPDATE assets SET is_favorite = 0", []).unwrap();
        photo(l.src.path(), "later.jpg", 77);
        import(&mut l);
        l.conn.execute("UPDATE assets SET taken_at_utc = 1000, taken_at_source = 'manual' WHERE id = ?1", [id(&l.conn, "later.jpg")]).unwrap();
        db::set_setting(&l.conn, "web_port", "9999").unwrap();
        l.conn.execute("INSERT INTO jobs (id, kind, state, created_at) VALUES (50,'restore','running',0)", []).unwrap();
        let other = db::open_reader(&l.data.path().join("library.db")).unwrap(); // the UI's connection stays open throughout
        assert_eq!(n(&other, "SELECT count(*) FROM assets"), 4);
        let before = files(&l);
        std::thread::sleep(Duration::from_millis(1100)); // backups are named by the second

        let s = go(&mut l, Some(&b)).unwrap();
        assert_eq!((s.added, s.dropped, s.missing, s.failed), (1, 0, 0, 0), "{s:?}");
        for c in [&l.conn, &other] {
            assert_eq!(n(c, "SELECT count(*) FROM assets"), 4);
            assert_eq!(n(c, "SELECT count(*) FROM assets WHERE is_favorite = 1"), 1, "as in the backup");
            assert_eq!(n(c, "SELECT taken_at_utc FROM assets WHERE path LIKE '%later.jpg'"), 1000, "facts about the later photo survive");
            assert_eq!(n(c, "SELECT count(*) FROM jobs WHERE id = 50"), 1);
        }
        assert_eq!(db::get_setting(&l.conn, "web_port").unwrap().as_deref(), Some("9999"), "settings of this computer stay");
        assert!(unfinished(&l.conn).is_none());
        assert_eq!(files(&l), before, "originals are never touched");
        // the folder is recognised: nothing is copied again
        let i = ingest::import_folder(&mut l.conn, l.lib.path(), l.src.path(), &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!((i.new_assets, i.skipped_unchanged), (0, 4));
        // and going back can itself be undone
        std::thread::sleep(Duration::from_millis(1100));
        go(&mut l, s.saved_as.as_deref()).unwrap();
        assert_eq!(n(&l.conn, "SELECT count(*) FROM assets WHERE is_favorite = 1"), 0);
    }

    #[test]
    fn deleted_and_merged_items_do_not_come_back() {
        let mut l = library();
        let (a, b, c) = (id(&l.conn, "0301_100000.jpg"), id(&l.conn, "0302_100000.jpg"), id(&l.conn, "c.jpg"));
        l.conn.execute("INSERT INTO albums (id, name, created_at) VALUES (1,'Best',0)", []).unwrap();
        l.conn.execute("INSERT INTO album_assets (album_id, asset_id, added_at) VALUES (1,?1,0)", [b]).unwrap();
        l.conn.execute("UPDATE assets SET is_favorite = 1 WHERE id = ?1", [b]).unwrap();
        l.conn.execute("INSERT INTO dup_groups (id, tier, status, created_at) VALUES (1,'very','open',0)", []).unwrap();
        l.conn.execute("INSERT INTO dup_members (group_id, asset_id, is_primary) VALUES (1,?1,1),(1,?2,0)", [a, b]).unwrap();
        let old = backup::snapshot(&l.conn, l.lib.path()).unwrap().name;
        crate::dedupe::merge_group(&mut l.conn, 1, a).unwrap();
        l.conn.execute("UPDATE assets SET trashed_at = 1 WHERE id = ?1", [c]).unwrap();
        crate::query::delete_permanently(&mut l.conn, l.lib.path(), &[b, c]).unwrap();
        std::thread::sleep(Duration::from_millis(1100));

        let s = go(&mut l, Some(&old)).unwrap();
        assert_eq!((s.dropped, s.missing), (2, 0), "{s:?}");
        assert_eq!(n(&l.conn, "SELECT count(*) FROM assets"), 1);
        assert_eq!(n(&l.conn, "SELECT is_favorite FROM assets"), 1, "what the merged copy had is on the kept one");
        assert_eq!(n(&l.conn, "SELECT asset_id FROM album_assets"), a);
        assert_eq!(n(&l.conn, "SELECT count(*) FROM occurrences"), 2);
        import(&mut l);
        assert_eq!(n(&l.conn, "SELECT count(*) FROM assets"), 1, "still deleted for the next import");
    }

    #[test]
    fn a_bad_backup_changes_nothing() {
        let mut l = library();
        let good = backup::snapshot(&l.conn, l.lib.path()).unwrap().name;
        let dir = l.lib.path().join("backups");
        fs::write(dir.join("library-20200101-000000.db"), b"not a database at all, just some text").unwrap();
        let mut cut = fs::read(dir.join(&good)).unwrap();
        let half = cut.len() / 2;
        cut[half..].fill(0xAB);
        fs::write(dir.join("library-20200102-000000.db"), cut).unwrap();
        fs::copy(dir.join(&good), dir.join("library-20200103-000000.db")).unwrap();
        Connection::open(dir.join("library-20200103-000000.db")).unwrap().pragma_update(None, "user_version", 9999).unwrap();
        for bad in ["library-20200101-000000.db", "library-20200102-000000.db", "library-20200103-000000.db", "../../etc/passwd", "library-gone.db"] {
            assert!(go(&mut l, Some(bad)).is_err(), "{bad}");
            assert_eq!(n(&l.conn, "SELECT count(*) FROM assets"), 3);
            assert!(unfinished(&l.conn).is_none());
        }
        assert!(format!("{:#}", go(&mut l, Some("library-20200103-000000.db")).unwrap_err()).contains("newer version"));
        // cancelled before the swap: nothing changed either
        let s = run(&mut l.conn, l.lib.path(), l.data.path(), Some(&good), &AtomicBool::new(true), &mut |_, _| {}).unwrap();
        assert!(s.cancelled && unfinished(&l.conn).is_none());
    }

    #[test]
    fn a_database_that_broke_while_in_use_can_be_replaced() {
        use std::os::unix::fs::FileExt;
        let mut l = library();
        let b = backup::snapshot(&l.conn, l.lib.path()).unwrap().name;
        let path = l.data.path().join("library.db");
        l.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
        let root: u64 = n(&l.conn, "SELECT rootpage FROM sqlite_master WHERE name = 'assets'") as u64;
        let f = fs::File::options().write(true).open(&path).unwrap();
        f.write_all_at(&[0xEE; 4096], (root - 1) * 4096).unwrap();
        l.conn = db::open(&path).unwrap(); // opens fine: the damage is further in
        assert!(all_items(&l.conn).is_err() || backup::snapshot(&l.conn, l.lib.path()).is_err());
        let s = go(&mut l, Some(&b)).unwrap();
        assert!(l.data.path().join(s.saved_as.unwrap()).is_file(), "the damaged one is kept");
        assert_eq!(n(&l.conn, "SELECT count(*) FROM assets"), 3);
        assert_eq!(l.conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    }

    #[test]
    fn trash_from_an_old_backup_gets_its_30_days_again() {
        let mut l = library();
        l.conn.execute("UPDATE assets SET trashed_at = 1000 WHERE path LIKE '%c.jpg'", []).unwrap();
        let b = backup::snapshot(&l.conn, l.lib.path()).unwrap().name;
        l.conn.execute("UPDATE assets SET trashed_at = NULL", []).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        go(&mut l, Some(&b)).unwrap();
        assert_eq!(crate::query::purge_expired(&mut l.conn, l.lib.path(), 30).unwrap().count, 0);
        assert_eq!((n(&l.conn, "SELECT count(*) FROM assets WHERE trashed_at IS NOT NULL"), files(&l).len()), (1, 3));
    }

    #[test]
    fn an_old_schema_is_brought_up_to_date() {
        let mut l = library();
        let b = backup::snapshot(&l.conn, l.lib.path()).unwrap().name;
        let c = Connection::open(l.lib.path().join("backups").join(&b)).unwrap();
        c.execute_batch("DROP TABLE removed_files; DROP TABLE removed_assets;
            DROP INDEX idx_occ_asset_wa; DROP INDEX idx_assets_live; DROP INDEX idx_assets_trashed;
            CREATE INDEX idx_occ_asset ON occurrences(asset_id); CREATE INDEX idx_assets_trashed ON assets(trashed_at);
            PRAGMA user_version = 19;").unwrap(); // before 0020
        drop(c);
        lose_database(&mut l);
        let s = go(&mut l, Some(&b)).unwrap();
        assert_eq!((s.saved_as, s.added, n(&l.conn, "SELECT count(*) FROM assets")), (None, 0, 3), "an empty library is not worth a backup");
        assert_eq!(n(&l.conn, "SELECT count(*) FROM removed_assets"), 0);
        assert_eq!(l.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), db::latest_version());
    }

    fn decorate(l: &Lib) -> (i64, i64, i64) {
        let c = &l.conn;
        let (a, b, d) = (id(c, "0301_100000.jpg"), id(c, "0302_100000.jpg"), id(c, "c.jpg"));
        c.execute("UPDATE assets SET is_favorite = 1, favorited_at = 7 WHERE id = ?1", [a]).unwrap();
        c.execute("UPDATE assets SET lat = 47.8, lon = 13.0, geo_source = 'takeout' WHERE id = ?1", [b]).unwrap();
        c.execute("UPDATE assets SET trashed_at = 5, taken_at_utc = 4242, taken_at_source = 'manual' WHERE id = ?1", [d]).unwrap();
        c.execute_batch("INSERT INTO sources (id, kind, name, device_serial, owner, last_sync_at) VALUES (9,'phone','Pixel','S1','Alex',77);
            INSERT INTO chats (id, jid, display_name, hidden) VALUES (3,'1@s','Maya',1),(4,NULL,'Family',0);
            INSERT INTO chat_jid_alias (jid, chat_id) VALUES ('2@s',3);").unwrap();
        c.execute("UPDATE occurrences SET source_id = 9, source_path = '/sdcard/WhatsApp/x.jpg', wa = 1, chat_id = 3, from_me = 1 WHERE asset_id = ?1", [b]).unwrap();
        c.execute("INSERT INTO albums (id, name, cover_asset_id, created_at) VALUES (1,'Best',?1,0)", [b]).unwrap();
        c.execute("INSERT INTO album_assets (album_id, asset_id, added_at) VALUES (1,?1,1),(1,?2,2)", [b, a]).unwrap();
        c.execute("INSERT INTO trips (id, name, start_utc, end_utc, auto, locked, created_at, cover_id) VALUES (1,'Salzburg',1,2,0,1,0,?1)", [b]).unwrap();
        c.execute("INSERT INTO trip_assets (trip_id, asset_id) VALUES (1,?1)", [b]).unwrap();
        db::set_setting(c, "calendar.2027", &format!(r#"{{"3":{a}}}"#)).unwrap();
        db::set_setting(c, "trip_params", r#"{"minKm":80.0,"gapHours":36.0}"#).unwrap();
        db::set_setting(c, "wa_key_ref", "op://secret").unwrap();
        c.execute("INSERT INTO people (id, name, created_at) VALUES (1,'Anna',0)", []).unwrap();
        c.execute("INSERT INTO faces (asset_id, x, y, w, h, img_w, img_h, score, embedding, person_id) VALUES (?1,0.1,0.1,0.2,0.2,1,1,1,x'00',1)", [a]).unwrap();
        (a, b, d)
    }

    #[test]
    fn rebuilding_from_files_puts_everything_back() {
        let mut l = library();
        decorate(&l);
        backup::export_sidecar(&l.conn, l.lib.path()).unwrap();
        assert!(!fs::read_to_string(l.lib.path().join("sidecar/settings.jsonl")).unwrap().contains("secret"));
        let before = files(&l);
        lose_database(&mut l);
        assert!(options(&l.conn, l.lib.path()).unwrap().can_rebuild);

        let s = go(&mut l, None).unwrap();
        assert_eq!((s.added, s.failed, s.missing, s.people_waiting), (3, 0, 0, 1), "{s:?}");
        assert_eq!(files(&l), before);
        let c = &l.conn;
        let (a, b, d) = (id(c, "0301_100000.jpg"), id(c, "0302_100000.jpg"), id(c, "c.jpg"));
        assert_eq!(n(c, "SELECT id FROM assets WHERE is_favorite = 1 AND favorited_at = 7"), a);
        assert_eq!(n(c, "SELECT id FROM assets WHERE geo_source = 'takeout' AND lat = 47.8"), b);
        assert_eq!(n(c, "SELECT id FROM assets WHERE trashed_at > 5 AND taken_at_utc = 4242 AND taken_at_source = 'manual'"), d);
        assert_eq!(n(c, "SELECT o.asset_id FROM occurrences o JOIN sources s ON s.id = o.source_id JOIN chats c ON c.id = o.chat_id WHERE s.device_serial = 'S1' AND s.owner = 'Alex' AND s.last_sync_at = 77 AND c.jid = '1@s' AND c.hidden = 1 AND o.wa = 1 AND o.from_me = 1"), b);
        assert_eq!(n(c, "SELECT count(*) FROM chat_jid_alias WHERE jid = '2@s'"), 1);
        assert_eq!(n(c, "SELECT count(*) FROM chats"), 2);
        let order: Vec<i64> = c.prepare("SELECT asset_id FROM album_assets ORDER BY added_at").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!((order, n(c, "SELECT cover_asset_id FROM albums WHERE name = 'Best'")), (vec![b, a], b));
        assert_eq!(n(c, "SELECT ta.asset_id FROM trip_assets ta JOIN trips t ON t.id = ta.trip_id WHERE t.name = 'Salzburg' AND t.locked = 1 AND t.cover_id = ta.asset_id"), b);
        assert_eq!(db::get_setting(c, "calendar.2027").unwrap(), Some(format!(r#"{{"3":{a}}}"#)));
        assert!(db::get_setting(c, "trip_params").unwrap().unwrap().contains("80"));
        assert!(go(&mut l, None).is_err(), "only for an empty library");

        // the face scan finds the same face again, in two groups that belong together, plus someone else
        l.conn.execute_batch("INSERT INTO people (id, name, created_at) VALUES (5,NULL,0),(6,NULL,0);").unwrap();
        l.conn.execute("INSERT INTO faces (asset_id, x, y, w, h, img_w, img_h, score, embedding, person_id) VALUES (?1,0.11,0.1,0.2,0.2,1,1,1,x'00',5),(?1,0.7,0.7,0.2,0.2,1,1,1,x'00',6)", [a]).unwrap();
        l.conn.execute("INSERT INTO face_scans (asset_id, scanned_at) SELECT id, 0 FROM assets", []).unwrap();
        assert_eq!(name_people(&mut l.conn, l.lib.path()).unwrap(), 1);
        assert_eq!(n(&l.conn, "SELECT id FROM people WHERE name = 'Anna'"), 5);
        assert_eq!(n(&l.conn, "SELECT count(*) FROM people WHERE name IS NULL"), 1);
        assert_eq!(name_people(&mut l.conn, l.lib.path()).unwrap(), 0, "done once");
    }

    #[test]
    fn a_stopped_rebuild_can_be_continued() {
        let mut l = library();
        for i in 0..70u8 { photo(l.src.path(), &format!("m{i}.jpg"), 100 + i); }
        import(&mut l);
        decorate(&l);
        let total = n(&l.conn, "SELECT count(*) FROM assets");
        backup::export_sidecar(&l.conn, l.lib.path()).unwrap();
        lose_database(&mut l);
        let stop = AtomicBool::new(false);
        let s = run(&mut l.conn, l.lib.path(), l.data.path(), None, &stop, &mut |done, _| if done > 0 { stop.store(true, Ordering::Relaxed) }).unwrap();
        assert!(s.cancelled && s.added == 64, "{s:?}");
        assert_eq!(options(&l.conn, l.lib.path()).unwrap().unfinished.as_deref(), Some("rebuild"));
        // the half-built library must not overwrite what the export knows
        backup::export_sidecar(&l.conn, l.lib.path()).unwrap();
        assert!(backup::maybe_snapshot(&l.data.path().join("library.db"), l.lib.path()).unwrap().is_none());
        let s = go(&mut l, None).unwrap();
        assert_eq!(s.added as i64, total - 64);
        assert_eq!((n(&l.conn, "SELECT count(*) FROM albums"), n(&l.conn, "SELECT count(*) FROM assets WHERE is_favorite = 1")), (1, 1));
        assert!(unfinished(&l.conn).is_none());
    }

    #[test]
    fn without_an_export_the_files_tell_what_they_can() {
        let mut l = library();
        lose_database(&mut l);
        // filed under a month long ago, but the file time is today's import
        fs::create_dir_all(l.lib.path().join("originals/2015/07")).unwrap();
        photo(&l.lib.path().join("originals/2015/07"), "beach.jpg", 200);
        fs::copy(l.lib.path().join("originals/2015/07/beach.jpg"), l.lib.path().join("originals/2015/07/beach copy.jpg")).unwrap();
        photo(&l.lib.path().join("originals/2015/07"), "IMG-20150704-WA0003.jpg", 201);
        // a recognised chat from an export made by an earlier version
        let h = ingest::hex(&ingest::hash_file(&l.lib.path().join("originals/2015/07/beach.jpg")).unwrap());
        fs::create_dir_all(l.lib.path().join("sidecar")).unwrap();
        fs::write(l.lib.path().join("sidecar/chats.jsonl"), "{\"jid\":\"1@s\",\"name\":\"Maya\",\"alias\":null,\"isGroup\":false}\nnot json\n").unwrap();
        fs::write(l.lib.path().join("sidecar/chat_items.jsonl"), format!("{{\"hash\":\"{h}\",\"chat\":\"1@s\",\"fromMe\":null}}\n")).unwrap();
        let s = go(&mut l, None).unwrap();
        assert_eq!((s.added, s.failed), (5, 0), "{s:?}: the spare copy is not a second photo");
        let month: String = l.conn.query_row("SELECT strftime('%Y-%m', taken_at_utc + utc_offset_min * 60, 'unixepoch') || taken_at_source FROM assets WHERE path LIKE '%beach%'", [], |r| r.get(0)).unwrap();
        assert_eq!(month, "2015-07mtime");
        assert_eq!(n(&l.conn, "SELECT count(*) FROM occurrences o JOIN chats c ON c.id = o.chat_id WHERE c.display_name = 'Maya' AND o.wa = 1"), 1);
        assert_eq!(n(&l.conn, "SELECT count(*) FROM occurrences WHERE wa = 1"), 2);
        assert_eq!(n(&l.conn, "SELECT count(*) FROM assets WHERE id NOT IN (SELECT asset_id FROM occurrences)"), 0);
    }

    #[test]
    fn backups_of_a_full_library_outlive_a_fresh_start() {
        let l = library();
        let dir = l.lib.path().join("backups");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("library-20200101-000000.db"), vec![0u8; 20_000_000]).unwrap();
        for i in 1..=9 { fs::write(dir.join(format!("library-2020020{i}-000000.db")), b"x").unwrap(); }
        backup::snapshot_keeping(&l.conn, l.lib.path(), Some("library-20200201-000000.db")).unwrap();
        let names: Vec<String> = backup::list(l.lib.path()).into_iter().map(|b| b.name).collect();
        assert_eq!(names.len(), 9);
        assert!(names.contains(&"library-20200101-000000.db".to_string()) && names.contains(&"library-20200201-000000.db".to_string()));
    }
}
