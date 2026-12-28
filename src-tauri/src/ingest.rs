//! Folder import: discover → stat-skip → hash → exact-dup check → metadata → date → thumbnails → copy → index.
//! CPU work runs on rayon in batches; one thread owns the DB and commits a transaction per batch, so an
//! interrupted import resumes by simply running again (already-committed files are stat-skipped).

use crate::dates::{self, ResolvedDate};
use crate::meta::{self, Kind, Meta};
use crate::thumbs;
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const BATCH: usize = 64;
static PULL_POOL: std::sync::LazyLock<rayon::ThreadPool> = std::sync::LazyLock::new(|| rayon::ThreadPoolBuilder::new().num_threads(4).build().expect("pull pool"));

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub discovered: usize,
    pub skipped_unchanged: usize,
    pub new_assets: usize,
    /// Exact copies of something already in the library: recorded as an extra occurrence, no second file.
    pub already_in_library: usize,
    /// Left out because the user deleted these files permanently before.
    pub skipped_removed: usize,
    pub thumb_failures: usize,
    pub failed: usize,
    pub errors: Vec<String>,
    /// Source paths of the failed files (complete, unlike `errors`), so a phone sync can try them again.
    #[serde(skip)]
    pub failed_paths: Vec<String>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// What an export knows about a file beyond its bytes (Google Takeout's JSON sidecar).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sidecar {
    /// When it was taken, UTC seconds.
    pub taken_utc: Option<i64>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub favorite: bool,
}

struct Entry {
    /// A readable local file.
    path: PathBuf,
    /// Where it lives on its source (a phone path for synced files); this is what the occurrence records.
    source_path: String,
    kind: Kind,
    size: u64,
    mtime: i64,
    sidecar: Option<Sidecar>,
}

enum Prepared {
    Dup { entry: Entry, hash: [u8; 32] },
    New { entry: Entry, hash: [u8; 32], meta: Meta, date: ResolvedDate, has_thumb: bool },
    Failed { source_path: String, error: String },
    /// Cancelled before this file was touched; it is simply picked up again next time.
    Skipped,
}

pub fn import_folder(
    conn: &mut Connection,
    library: &Path,
    folder: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Summary> {
    let mut summary = Summary::default();
    let folder = folder.canonicalize().with_context(|| format!("cannot open {}", folder.display()))?;
    let library = library.canonicalize().unwrap_or_else(|_| library.to_path_buf());
    fs::create_dir_all(library.join("originals"))?;
    let staging = library.join(".staging");
    let _ = fs::remove_dir_all(&staging); // leftovers from an interrupted run
    fs::create_dir_all(&staging)?;

    let source_id = upsert_source(conn, "folder", &folder.to_string_lossy())?;
    let all = discover(&folder, &library);
    summary.discovered = all.len();

    let seen = known_occurrences(conn, source_id)?;
    let todo: Vec<Entry> = all
        .into_iter()
        .filter(|e| !seen.contains(&(e.source_path.clone(), e.size as i64, e.mtime)))
        .collect();
    summary.skipped_unchanged = summary.discovered - todo.len();

    let known_hashes = known_hashes(conn)?;

    let total = todo.len();
    on_progress(Progress { done: 0, total });
    let mut done = 0;
    let mut todo = todo.into_iter().peekable();
    while todo.peek().is_some() {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        let batch: Vec<Entry> = todo.by_ref().take(BATCH).collect();
        let n = batch.len();
        let prepared: Vec<Prepared> = batch.into_par_iter().map(|e| prepare(e, &library, &known_hashes, cancel)).collect();
        commit_batch(conn, &library, source_id, prepared, &mut summary)?;
        done += n;
        on_progress(Progress { done, total });
    }
    let _ = fs::remove_dir_all(&staging);
    if !summary.cancelled {
        conn.execute("UPDATE sources SET last_sync_at = ?1 WHERE id = ?2", params![now(), source_id])?;
    }
    Ok(summary)
}

/// A file seen on a device, not yet copied.
#[derive(Debug, Clone)]
pub struct RemoteFile {
    pub path: String,
    pub size: u64,
    pub mtime: i64,
    pub sidecar: Option<Sidecar>,
}

/// Import files from a device. Like `import_folder`, but each batch is first pulled into staging (a few dozen files at a
/// time, so a phone never needs its whole library's worth of free disk) and removed again once committed. Interrupting
/// at any point loses nothing: committed files are skipped on the next run by (path, size, mtime).
pub fn import_remote(
    conn: &mut Connection,
    library: &Path,
    source_id: i64,
    files: Vec<RemoteFile>,
    pull: &(dyn Fn(&str, &Path) -> Result<()> + Sync),
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Summary> {
    let mut summary = Summary { discovered: files.len(), ..Default::default() };
    let library = library.canonicalize().unwrap_or_else(|_| library.to_path_buf());
    fs::create_dir_all(library.join("originals"))?;
    let staging = library.join(".staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;

    let seen = known_occurrences(conn, source_id)?;
    let todo: Vec<RemoteFile> = files.into_iter().filter(|f| !seen.contains(&(f.path.clone(), f.size as i64, f.mtime))).collect();
    summary.skipped_unchanged = summary.discovered - todo.len();
    let known_hashes = known_hashes(conn)?;

    let total = todo.len();
    on_progress(Progress { done: 0, total });
    let mut done = 0;
    let mut todo = todo.into_iter().peekable();
    while todo.peek().is_some() {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        let chunk: Vec<RemoteFile> = todo.by_ref().take(BATCH / 2).collect();
        let n = chunk.len();
        let pulls = staging.join("pull");
        let mut entries = vec![];
        let mut prepared: Vec<Prepared> = vec![];
        // Pull several files at once: each `adb pull` is a process with a round trip, so one at a time leaves the
        // cable idle. A small dedicated pool keeps a phone from being overwhelmed.
        let pulled: Vec<(RemoteFile, std::path::PathBuf, Result<()>)> = PULL_POOL.install(|| {
            chunk
                .into_par_iter()
                .enumerate()
                .map(|(i, f)| {
                    let name = f.path.rsplit('/').next().unwrap_or("file").to_string();
                    let dest = pulls.join(i.to_string()).join(name);
                    if cancel.load(Ordering::Relaxed) {
                        return (f, dest, Err(anyhow::anyhow!("cancelled")));
                    }
                    let ok = fs::create_dir_all(dest.parent().unwrap()).map_err(anyhow::Error::from).and_then(|_| pull(&f.path, &dest)).and_then(|_| {
                        let got = fs::metadata(&dest)?.len();
                        if got != f.size { anyhow::bail!("size changed while copying ({got} of {} bytes)", f.size) } else { Ok(()) }
                    });
                    (f, dest, ok)
                })
                .collect()
        });
        for (f, dest, ok) in pulled {
            if cancel.load(Ordering::Relaxed) && ok.is_err() && !dest.exists() {
                continue; // never pulled because of Cancel; picked up again next time
            }
            match (ok, meta::kind_of(&dest)) {
                (Ok(()), Some(kind)) => entries.push(Entry { path: dest, source_path: f.path, kind, size: f.size, mtime: f.mtime, sidecar: f.sidecar }),
                (Err(e), _) => prepared.push(Prepared::Failed { error: format!("{}: {e:#}", f.path), source_path: f.path }),
                (Ok(()), None) => {}
            }
        }
        prepared.extend(entries.into_par_iter().map(|e| prepare(e, &library, &known_hashes, cancel)).collect::<Vec<_>>());
        let committed = commit_batch(conn, &library, source_id, prepared, &mut summary);
        let _ = fs::remove_dir_all(&pulls);
        committed?;
        done += n;
        on_progress(Progress { done, total });
    }
    let _ = fs::remove_dir_all(&staging);
    if !summary.cancelled {
        conn.execute("UPDATE sources SET last_sync_at = ?1 WHERE id = ?2", params![now(), source_id])?;
    }
    Ok(summary)
}

fn known_hashes(conn: &Connection) -> Result<HashSet<[u8; 32]>> {
    let mut stmt = conn.prepare("SELECT content_hash FROM assets UNION ALL SELECT content_hash FROM removed_assets WHERE allowed = 0 OR merged_into IS NOT NULL")?;
    let rows = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
    Ok(rows.filter_map(|r| r.ok()).filter_map(|v| <[u8; 32]>::try_from(v.as_slice()).ok()).collect())
}

fn discover(folder: &Path, library: &Path) -> Vec<Entry> {
    WalkDir::new(folder)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            // never re-import our own library, and skip hidden directories (.thumbs, .git, …)
            let hidden = e.depth() > 0 && e.file_type().is_dir() && e.file_name().to_string_lossy().starts_with('.');
            !hidden && !e.path().starts_with(library)
        })
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let kind = meta::kind_of(e.path())?;
            let md = e.metadata().ok()?;
            let mtime = md.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
            Some(Entry { source_path: e.path().to_string_lossy().into_owned(), path: e.into_path(), kind, size: md.len(), mtime, sidecar: None })
        })
        .collect()
}

fn prepare(entry: Entry, library: &Path, known: &HashSet<[u8; 32]>, cancel: &AtomicBool) -> Prepared {
    // Checked per file, so Cancel takes effect within a file or two rather than after the whole batch.
    if cancel.load(Ordering::Relaxed) {
        return Prepared::Skipped;
    }
    let hash = match hash_file(&entry.path) {
        Ok(h) => h,
        Err(e) => return Prepared::Failed { error: format!("{}: {e:#}", entry.path.display()), source_path: entry.source_path },
    };
    if known.contains(&hash) {
        return Prepared::Dup { entry, hash };
    }
    // A damaged file can make a decoder panic. That must cost this file its details or preview, not end the import.
    let guarded = |f: &dyn Fn() -> bool| std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(false);
    let meta = std::panic::catch_unwind(|| meta::extract(&entry.path, entry.kind)).unwrap_or_default();
    let name = entry.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut date = dates::resolve(meta.exif_stamp, meta.video_stamp, &name, entry.mtime);
    if meta.exif_stamp.is_none() {
        // The export's own capture time beats a file name or video tag. Its zone is unknown, so use this computer's.
        // Recorded as "from photo data": Google derives it from the capture itself.
        if let Some(t) = entry.sidecar.as_ref().and_then(|s| s.taken_utc) {
            date = ResolvedDate { utc: t, offset_min: dates::system_offset_at(t), source: dates::DateSource::Exif };
        }
    }
    let hex = hex(&hash);
    let has_thumb = guarded(&|| {
        match entry.kind {
            Kind::Photo => thumbs::generate_photo(&entry.path, library, &hex, meta.orientation),
            Kind::Video => thumbs::generate_video(&entry.path, library, &hex),
        }
        .is_ok()
    });
    // Stage a copy named by hash; the writer renames it into place (or deletes it if it turns out to be a dup).
    let staged = library.join(".staging").join(&hex);
    if let Err(e) = fs::copy(&entry.path, &staged).and_then(|_| File::open(&staged)?.sync_all()) {
        let _ = fs::remove_file(&staged);
        return Prepared::Failed { error: format!("{}: copy failed: {e}", entry.path.display()), source_path: entry.source_path };
    }
    Prepared::New { entry, hash, meta, date, has_thumb }
}

fn commit_batch(conn: &mut Connection, library: &Path, source_id: i64, batch: Vec<Prepared>, s: &mut Summary) -> Result<()> {
    let tx = conn.transaction()?;
    for p in batch {
        match p {
            Prepared::Skipped => {}
            Prepared::Failed { source_path, error } => {
                s.failed += 1;
                s.failed_paths.push(source_path);
                if s.errors.len() < 50 {
                    s.errors.push(error);
                }
            }
            Prepared::Dup { entry, hash } => {
                match link_existing(&tx, source_id, &entry, &hash)? {
                    Link::Removed => s.skipped_removed += 1,
                    _ => s.already_in_library += 1,
                }
            }
            Prepared::New { entry, hash, meta, date, has_thumb } => {
                let hex = hex(&hash);
                let staged = library.join(".staging").join(&hex);
                // A twin earlier in this same batch may have been inserted already.
                match link_existing(&tx, source_id, &entry, &hash)? {
                    Link::New => {}
                    found => {
                        let _ = fs::remove_file(&staged);
                        if found == Link::Removed { s.skipped_removed += 1 } else { s.already_in_library += 1 }
                        continue;
                    }
                }
                let rel = place_file(library, &staged, &entry.path, &hex, date)?;
                let sc = entry.sidecar.clone().unwrap_or_default();
                let (lat, lon, geo) = match (meta.lat, meta.lon, sc.lat, sc.lon) {
                    (Some(a), Some(b), _, _) => (Some(a), Some(b), Some("exif")),
                    (_, _, Some(a), Some(b)) => (Some(a), Some(b), Some("takeout")),
                    _ => (None, None, None),
                };
                tx.execute(
                    // Ids are never reused: thumbnails are cached by id, and dismissed duplicate pairs are remembered by id.
                    "INSERT INTO assets (id, kind, path, size_bytes, content_hash, width, height, duration_ms, orientation,
                        taken_at_utc, utc_offset_min, taken_at_source, lat, lon, geo_source, camera_make, camera_model,
                        imported_at, has_thumb)
                     VALUES (1 + max(coalesce((SELECT max(id) FROM assets), 0), coalesce((SELECT max(asset_id) FROM removed_assets), 0)),
                        ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
                    params![
                        entry.kind.as_str(), rel, entry.size as i64, hash.as_slice(),
                        meta.width, meta.height, meta.duration_ms, meta.orientation,
                        date.utc, date.offset_min, date.source.as_str(),
                        lat, lon, geo, meta.make, meta.model,
                        now(), has_thumb as i64
                    ],
                )?;
                let asset_id = tx.last_insert_rowid();
                if sc.favorite {
                    tx.execute("UPDATE assets SET is_favorite = 1, favorited_at = ?2 WHERE id = ?1", params![asset_id, now()])?;
                }
                insert_occurrence(&tx, asset_id, source_id, &entry)?;
                s.new_assets += 1;
                if !has_thumb {
                    s.thumb_failures += 1;
                }
            }
        }
    }
    tx.commit()?;
    Ok(())
}

#[derive(Debug, PartialEq)]
enum Link {
    New,
    /// Recorded as another occurrence of something in the library.
    Linked,
    /// Deleted permanently before: left out.
    Removed,
}

/// If these bytes are known already, record where they were seen. A copy that was merged into another one counts as that one.
fn link_existing(tx: &rusqlite::Transaction, source_id: i64, entry: &Entry, hash: &[u8; 32]) -> Result<Link> {
    let mut id: Option<i64> = tx.query_row("SELECT id FROM assets WHERE content_hash = ?1", [hash.as_slice()], |r| r.get(0)).optional()?;
    if id.is_none() {
        let gone: Option<(Option<i64>, bool)> =
            tx.query_row("SELECT merged_into, allowed FROM removed_assets WHERE content_hash = ?1", [hash.as_slice()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        match gone {
            Some((Some(kept), _)) => id = Some(kept),
            Some((None, false)) => {
                tx.execute(
                    "INSERT OR IGNORE INTO removed_files (source_id, source_path, source_size, source_mtime) VALUES (?1,?2,?3,?4)",
                    params![source_id, entry.source_path, entry.size as i64, entry.mtime],
                )?;
                return Ok(Link::Removed);
            }
            Some((None, true)) | None => {}
        }
    }
    let id = match id { Some(i) => Some(crate::dedupe::kept_copy(tx, i)?), None => None };
    match id {
        Some(id) => {
            insert_occurrence(tx, id, source_id, entry)?;
            // What the export adds to something we already have: a favorite is never lost, a missing location is filled in.
            if let Some(sc) = &entry.sidecar {
                if sc.favorite {
                    tx.execute("UPDATE assets SET is_favorite = 1, favorited_at = coalesce(favorited_at, ?2) WHERE id = ?1", params![id, now()])?;
                }
                if let (Some(lat), Some(lon)) = (sc.lat, sc.lon) {
                    tx.execute("UPDATE assets SET lat = ?2, lon = ?3, geo_source = 'takeout' WHERE id = ?1 AND lat IS NULL", params![id, lat, lon])?;
                }
                // The same photo often sits in several Takeout folders (its year folder and an album), and only some copies
                // have a sidecar. Whichever copy is read first creates the asset, so a later copy's sidecar must still be able
                // to replace a guessed date (file time, file name, video tag). A date from the photo itself is never replaced.
                if let Some(t) = sc.taken_utc {
                    tx.execute(
                        "UPDATE assets SET taken_at_utc = ?2, utc_offset_min = ?3, taken_at_source = 'exif'
                         WHERE id = ?1 AND taken_at_source IN ('mtime','filename','video_meta')",
                        params![id, t, dates::system_offset_at(t)],
                    )?;
                }
            }
            Ok(Link::Linked)
        }
        None => Ok(Link::New),
    }
}

fn insert_occurrence(tx: &rusqlite::Transaction, asset_id: i64, source_id: i64, e: &Entry) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at, wa, from_me)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![asset_id, source_id, e.source_path, e.size as i64, e.mtime, now(), crate::whatsapp::is_whatsapp_path(&e.source_path) as i64, crate::whatsapp::sent_by_path(&e.source_path).map(|s| s as i64)],
    )?;
    Ok(())
}

/// Move the staged file to `originals/YYYY/MM/<name>`, appending a short hash on name collisions.
/// Folder layout carries no grouping meaning (plan §4.4). Returns the path relative to `originals/`.
fn place_file(library: &Path, staged: &Path, src: &Path, hex: &str, date: ResolvedDate) -> Result<String> {
    let day = dates::local_day(date.utc, date.offset_min); // YYYY-MM-DD
    let (year, month) = (&day[0..4], &day[5..7]);
    let dir = library.join("originals").join(year).join(month);
    fs::create_dir_all(&dir)?;
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let ext = src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut name = format!("{stem}{ext}");
    if dir.join(&name).exists() {
        name = format!("{stem}-{}{ext}", &hex[..8]);
    }
    let dest = dir.join(&name);
    fs::rename(staged, &dest).with_context(|| format!("moving into {}", dest.display()))?;
    Ok(format!("{year}/{month}/{name}"))
}

pub fn hash_file(path: &Path) -> Result<[u8; 32]> {
    let mut h = blake3::Hasher::new();
    h.update_reader(BufReader::with_capacity(1 << 20, File::open(path)?))?;
    Ok(*h.finalize().as_bytes())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn upsert_source(conn: &Connection, kind: &str, name: &str) -> Result<i64> {
    conn.execute("INSERT OR IGNORE INTO sources (kind, name) VALUES (?1, ?2)", [kind, name])?;
    Ok(conn.query_row("SELECT id FROM sources WHERE kind = ?1 AND name = ?2", [kind, name], |r| r.get(0))?)
}

fn known_occurrences(conn: &Connection, source_id: i64) -> Result<HashSet<(String, i64, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT source_path, source_size, source_mtime FROM occurrences WHERE source_id = ?1
         UNION ALL SELECT source_path, source_size, source_mtime FROM removed_files WHERE source_id = ?1",
    )?;
    let rows = stmt.query_map([source_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use image::{ImageBuffer, Rgb};
    use tempfile::TempDir;

    fn write_jpeg(path: &Path, seed: u8) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_fn(64, 48, |x, y| Rgb([seed, (x * 3) as u8, (y * 5) as u8]));
        img.save(path).unwrap();
    }

    fn run(conn: &mut Connection, lib: &Path, folder: &Path) -> Summary {
        import_folder(conn, lib, folder, &AtomicBool::new(false), &mut |_| {}).unwrap()
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn imports_copies_thumbs_and_dates() {
        let (src, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        write_jpeg(&src.path().join("a/IMG_20240131_101500.jpg"), 10);
        write_jpeg(&src.path().join("b/IMG-20230704-WA0001.jpg"), 99);
        fs::write(src.path().join("notes.txt"), "ignored").unwrap();
        let mut conn = db::open_in_memory().unwrap();

        let s = run(&mut conn, lib.path(), src.path());
        assert_eq!((s.discovered, s.new_assets, s.failed), (2, 2, 0));
        assert!(lib.path().join("originals/2024/01/IMG_20240131_101500.jpg").exists());
        assert!(lib.path().join("originals/2023/07/IMG-20230704-WA0001.jpg").exists());
        let (src_kind, has_thumb): (String, i64) = conn
            .query_row("SELECT taken_at_source, has_thumb FROM assets WHERE path LIKE '2024/01/%'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((src_kind.as_str(), has_thumb), ("filename", 1));
        let hash: Vec<u8> = conn.query_row("SELECT content_hash FROM assets LIMIT 1", [], |r| r.get(0)).unwrap();
        assert!(thumbs::thumb_path(lib.path(), 256, &hex(&hash)).exists());
        assert!(thumbs::thumb_path(lib.path(), 1024, &hex(&hash)).exists());
    }

    #[test]
    fn rescan_is_idempotent_and_skips_unchanged() {
        let (src, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        for i in 0..5 {
            write_jpeg(&src.path().join(format!("p{i}.jpg")), i * 20);
        }
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, lib.path(), src.path());
        let before = (count(&conn, "assets"), count(&conn, "occurrences"));

        let s = run(&mut conn, lib.path(), src.path());
        assert_eq!((s.skipped_unchanged, s.new_assets, s.already_in_library), (5, 0, 0));
        assert_eq!((count(&conn, "assets"), count(&conn, "occurrences")), before);
        // adding one file imports only that one
        write_jpeg(&src.path().join("p5.jpg"), 200);
        let s = run(&mut conn, lib.path(), src.path());
        assert_eq!((s.skipped_unchanged, s.new_assets), (5, 1));
    }

    #[test]
    fn exact_duplicates_share_one_asset_but_keep_both_occurrences() {
        let (src, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        write_jpeg(&src.path().join("one.jpg"), 7);
        fs::copy(src.path().join("one.jpg"), src.path().join("copy-of-one.jpg")).unwrap();
        let mut conn = db::open_in_memory().unwrap();

        let s = run(&mut conn, lib.path(), src.path());
        assert_eq!((s.new_assets, s.already_in_library), (1, 1));
        assert_eq!((count(&conn, "assets"), count(&conn, "occurrences")), (1, 2));
        let files = WalkDir::new(lib.path().join("originals")).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).count();
        assert_eq!(files, 1, "no second file stored");
        assert_eq!(fs::read_dir(lib.path().join(".staging")).map(|d| d.count()).unwrap_or(0), 0, "staging cleaned up");
    }

    #[test]
    fn same_name_different_content_does_not_overwrite() {
        let (a, b, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap(), TempDir::new().unwrap());
        write_jpeg(&a.path().join("IMG_20240101_000000.jpg"), 1);
        write_jpeg(&b.path().join("IMG_20240101_000000.jpg"), 2);
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, lib.path(), a.path());
        run(&mut conn, lib.path(), b.path());
        assert_eq!(count(&conn, "assets"), 2);
        let n = fs::read_dir(lib.path().join("originals/2024/01")).unwrap().count();
        assert_eq!(n, 2);
    }

    #[test]
    fn library_inside_source_is_not_reimported() {
        let src = TempDir::new().unwrap();
        let lib = src.path().join("library");
        write_jpeg(&src.path().join("x.jpg"), 3);
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, &lib, src.path());
        let s = run(&mut conn, &lib, src.path());
        assert_eq!((s.discovered, s.new_assets), (1, 0));
        assert_eq!(count(&conn, "assets"), 1);
    }

    #[test]
    fn undecodable_image_is_imported_without_thumbnail() {
        let (src, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        fs::write(src.path().join("broken.jpg"), b"not really a jpeg").unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let s = run(&mut conn, lib.path(), src.path());
        assert_eq!((s.new_assets, s.thumb_failures, s.failed), (1, 1, 0));
    }

    #[test]
    fn summary_is_camel_case_for_the_ui() {
        let v = serde_json::to_value(Summary::default()).unwrap();
        for k in ["newAssets", "alreadyInLibrary", "skippedUnchanged", "thumbFailures"] {
            assert!(v.get(k).is_some(), "{k}");
        }
    }

    #[test]
    fn cancel_is_noticed_per_file_not_per_batch() {
        let (src, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        write_jpeg(&src.path().join("a.jpg"), 1);
        let entry = Entry { path: src.path().join("a.jpg"), source_path: "a.jpg".into(), kind: Kind::Photo, size: 1, mtime: 0, sidecar: None };
        let cancel = AtomicBool::new(true);
        assert!(matches!(prepare(entry, lib.path(), &HashSet::new(), &cancel), Prepared::Skipped));
        // and a skipped file leaves nothing behind: the next run imports it normally
        let mut conn = db::open_in_memory().unwrap();
        assert_eq!(run(&mut conn, lib.path(), src.path()).new_assets, 1);
    }

    #[test]
    fn cancel_stops_between_batches_and_resume_finishes() {
        let (src, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        for i in 0..(BATCH * 2 + 3) {
            write_jpeg(&src.path().join(format!("f{i:03}.jpg")), (i % 250) as u8);
            // make content unique
            let p = src.path().join(format!("f{i:03}.jpg"));
            let mut b = fs::read(&p).unwrap();
            b.extend_from_slice(&(i as u32).to_le_bytes());
            fs::write(&p, b).unwrap();
        }
        let mut conn = db::open_in_memory().unwrap();
        let cancel = AtomicBool::new(false);
        let s = import_folder(&mut conn, lib.path(), src.path(), &cancel, &mut |p| {
            if p.done >= BATCH {
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .unwrap();
        assert!(s.cancelled);
        let partial = count(&conn, "assets");
        assert!(partial >= BATCH as i64 && partial < (BATCH * 2 + 3) as i64);
        let s2 = run(&mut conn, lib.path(), src.path());
        assert_eq!(count(&conn, "assets"), (BATCH * 2 + 3) as i64);
        assert_eq!(s2.skipped_unchanged as i64, partial);
    }

    fn trash(conn: &Connection, id: i64) {
        conn.execute("UPDATE assets SET trashed_at = 1 WHERE id = ?1", [id]).unwrap();
    }

    #[test]
    fn permanently_deleted_files_stay_deleted_until_allowed_again() {
        let (src, other, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap(), TempDir::new().unwrap());
        write_jpeg(&src.path().join("a.jpg"), 10);
        write_jpeg(&src.path().join("b.jpg"), 99);
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, lib.path(), src.path());
        let id: i64 = conn.query_row("SELECT max(id) FROM assets", [], |r| r.get(0)).unwrap();
        let name: String = conn.query_row("SELECT source_path FROM occurrences WHERE asset_id = ?1", [id], |r| r.get(0)).unwrap();
        trash(&conn, id);
        crate::query::delete_permanently(&mut conn, lib.path(), &[id]).unwrap();

        // the same folder: not even read again; the same bytes elsewhere: recognised and left out
        let s = run(&mut conn, lib.path(), src.path());
        assert_eq!((s.new_assets, s.skipped_unchanged, count(&conn, "assets")), (0, 2, 1));
        fs::copy(&name, other.path().join("copy.jpg")).unwrap();
        let s = run(&mut conn, lib.path(), other.path());
        assert_eq!((s.new_assets, s.already_in_library, s.skipped_removed), (0, 0, 1));
        assert_eq!(run(&mut conn, lib.path(), other.path()).skipped_unchanged, 1, "and remembered by its path from then on");

        assert_eq!(crate::query::removed_count(&conn).unwrap(), 1);
        assert_eq!(crate::query::removed_allow(&mut conn).unwrap(), 1);
        assert_eq!(run(&mut conn, lib.path(), src.path()).new_assets, 1, "allowed again");
        let new_id: i64 = conn.query_row("SELECT max(id) FROM assets", [], |r| r.get(0)).unwrap();
        assert!(new_id > id, "an id is never reused");
        // and it can be deleted for good once more
        trash(&conn, new_id);
        crate::query::delete_permanently(&mut conn, lib.path(), &[new_id]).unwrap();
        assert_eq!(run(&mut conn, lib.path(), src.path()).new_assets, 0);
    }

    #[test]
    fn a_merged_away_copy_seen_again_belongs_to_the_kept_one() {
        let (src, again, third, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap(), TempDir::new().unwrap(), TempDir::new().unwrap());
        write_jpeg(&src.path().join("a.jpg"), 10);
        write_jpeg(&src.path().join("b.jpg"), 99);
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, lib.path(), src.path());
        conn.execute("INSERT INTO dup_groups (id, tier, status, created_at) VALUES (1,'very','open',0)", []).unwrap();
        conn.execute("INSERT INTO dup_members (group_id, asset_id, is_primary) VALUES (1,1,1),(1,2,0)", []).unwrap();
        let loser: String = conn.query_row("SELECT source_path FROM occurrences WHERE asset_id = 2", [], |r| r.get(0)).unwrap();
        crate::dedupe::merge_group(&mut conn, 1, 1).unwrap();

        let owner = |conn: &Connection, like: &str| -> i64 { conn.query_row("SELECT asset_id FROM occurrences WHERE source_path LIKE ?1", [format!("%{like}")], |r| r.get(0)).unwrap() };
        fs::copy(&loser, again.path().join("again.jpg")).unwrap();
        assert_eq!(run(&mut conn, lib.path(), again.path()).already_in_library, 1);
        assert_eq!(owner(&conn, "again.jpg"), 1, "while the copy is in the trash");
        crate::query::delete_permanently(&mut conn, lib.path(), &[2]).unwrap();
        fs::copy(&loser, third.path().join("third.jpg")).unwrap();
        let s = run(&mut conn, lib.path(), third.path());
        assert_eq!((s.already_in_library, s.skipped_removed, s.new_assets), (1, 0, 0));
        assert_eq!(owner(&conn, "third.jpg"), 1, "and after it was purged");
        // once the kept copy is deleted for good too, nothing comes back
        trash(&conn, 1);
        crate::query::delete_permanently(&mut conn, lib.path(), &[1]).unwrap();
        for d in [&src, &again, &third] { assert_eq!(run(&mut conn, lib.path(), d.path()).new_assets, 0); }
        assert_eq!(count(&conn, "assets"), 0);
    }
}
