//! Crash-safe safety nets for the database (plan 4.4, risks): dated snapshots, and a plain-text export of everything the user
//! curated (favorites, trips, chats, owners) so a lost database does not lose that work. Photos and videos are never touched.
use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::Serialize;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const KEEP: usize = 7;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub name: String,
    pub size: u64,
    pub created_at: i64,
}

fn dir(library: &Path) -> PathBuf {
    library.join("backups")
}

pub fn list(library: &Path) -> Vec<BackupInfo> {
    let mut out: Vec<BackupInfo> = fs::read_dir(dir(library))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("library-") && e.file_name().to_string_lossy().ends_with(".db"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
            Some(BackupInfo { name: e.file_name().to_string_lossy().into_owned(), size: m.len(), created_at: t })
        })
        .collect();
    out.sort_by(|a, b| b.name.cmp(&a.name)); // names carry the timestamp: newest first
    out
}

/// A consistent copy of the database (`VACUUM INTO` is safe while the app is using it), then the oldest copies beyond `KEEP` go.
pub fn snapshot(conn: &Connection, library: &Path) -> Result<BackupInfo> {
    let d = dir(library);
    fs::create_dir_all(&d).context("cannot create the backups folder")?;
    let name = format!("library-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let dest = d.join(&name);
    let tmp = d.join(format!("{name}.partial"));
    let _ = fs::remove_file(&tmp);
    conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy().as_ref()]).context("the snapshot could not be written")?;
    fs::File::open(&tmp)?.sync_all()?;
    fs::rename(&tmp, &dest)?; // never a half-written file under the final name
    for old in list(library).into_iter().skip(KEEP) {
        let _ = fs::remove_file(d.join(old.name));
    }
    let size = fs::metadata(&dest)?.len();
    Ok(BackupInfo { name, size, created_at: chrono::Local::now().timestamp() })
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SidecarSummary {
    pub favorites: usize,
    pub trips: usize,
    pub chats: usize,
    pub sources: usize,
    pub albums: usize,
}

fn write_lines(path: &Path, rows: Vec<serde_json::Value>) -> Result<usize> {
    let tmp = path.with_extension("jsonl.partial");
    let mut f = fs::File::create(&tmp)?;
    for r in &rows {
        writeln!(f, "{}", serde_json::to_string(r)?)?;
    }
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(rows.len())
}

fn hex(b: Vec<u8>) -> String {
    crate::ingest::hex(&b)
}

/// Everything a person decided, keyed by file content hash so it can be re-applied to a rebuilt library.
pub fn export_sidecar(conn: &Connection, library: &Path) -> Result<SidecarSummary> {
    let d = library.join("sidecar");
    fs::create_dir_all(&d)?;
    let mut s = SidecarSummary::default();

    let mut st = conn.prepare("SELECT content_hash, favorited_at FROM assets WHERE is_favorite = 1 ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "favoritedAt": r.get::<_, Option<i64>>(1)? })))?;
    s.favorites = write_lines(&d.join("favorites.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare(
        "SELECT t.id, t.name, t.start_utc, t.end_utc, t.auto, t.locked, (SELECT content_hash FROM assets WHERE id = t.cover_id) FROM trips t ORDER BY t.start_utc",
    )?;
    let trips: Vec<(i64, serde_json::Value)> = st
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, serde_json::json!({ "name": r.get::<_, String>(1)?, "startUtc": r.get::<_, i64>(2)?, "endUtc": r.get::<_, i64>(3)?, "auto": r.get::<_, i64>(4)? != 0, "locked": r.get::<_, i64>(5)? != 0, "cover": r.get::<_, Option<Vec<u8>>>(6)?.map(hex) })))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut members = conn.prepare("SELECT a.content_hash FROM trip_assets ta JOIN assets a ON a.id = ta.asset_id WHERE ta.trip_id = ?1 AND ta.inferred = 0")?;
    let mut lines = vec![];
    for (id, mut v) in trips {
        let hs: Vec<String> = members.query_map([id], |r| Ok(hex(r.get(0)?)))?.collect::<rusqlite::Result<_>>()?;
        v["assets"] = serde_json::json!(hs);
        lines.push(v);
    }
    s.trips = write_lines(&d.join("trips.jsonl"), lines)?;

    let mut st = conn.prepare("SELECT jid, display_name, alias, is_group, hidden, coalesce(jid, 'manual:' || id) FROM chats ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "jid": r.get::<_, Option<String>>(0)?, "name": r.get::<_, String>(1)?, "alias": r.get::<_, Option<String>>(2)?, "isGroup": r.get::<_, i64>(3)? != 0, "hidden": r.get::<_, i64>(4)? != 0, "key": r.get::<_, String>(5)? })))?;
    s.chats = write_lines(&d.join("chats.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;
    let mut st = conn.prepare("SELECT a.content_hash, c.jid, o.from_me, coalesce(c.jid, 'manual:' || c.id) FROM occurrences o JOIN assets a ON a.id = o.asset_id JOIN chats c ON c.id = o.chat_id ORDER BY o.id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "chat": r.get::<_, Option<String>>(1)?, "fromMe": r.get::<_, Option<i64>>(2)?, "chatKey": r.get::<_, String>(3)? })))?;
    write_lines(&d.join("chat_items.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare("SELECT kind, name, owner FROM sources ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "kind": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "owner": r.get::<_, Option<String>>(2)? })))?;
    s.sources = write_lines(&d.join("sources.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare("SELECT al.id, al.name, (SELECT content_hash FROM assets WHERE id = al.cover_asset_id) FROM albums al ORDER BY al.id")?;
    let albums: Vec<(i64, String, Option<Vec<u8>>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut members = conn.prepare("SELECT a.content_hash FROM album_assets x JOIN assets a ON a.id = x.asset_id WHERE x.album_id = ?1 ORDER BY x.added_at, a.id")?;
    let mut lines = vec![];
    for (id, name, cover) in albums {
        let hs: Vec<String> = members.query_map([id], |r| Ok(hex(r.get(0)?)))?.collect::<rusqlite::Result<_>>()?;
        lines.push(serde_json::json!({ "name": name, "cover": cover.map(hex), "assets": hs }));
    }
    s.albums = write_lines(&d.join("albums.jsonl"), lines)?;

    let mut st = conn.prepare("SELECT content_hash, taken_at_utc, utc_offset_min FROM assets WHERE taken_at_source = 'manual' ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "takenAtUtc": r.get::<_, i64>(1)?, "utcOffsetMin": r.get::<_, i64>(2)? })))?;
    write_lines(&d.join("dates.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    // Named people, one line per face: where it is in the picture, never the recognition data itself.
    let mut st = conn.prepare("SELECT p.name, a.content_hash, f.x, f.y, f.w, f.h FROM faces f JOIN people p ON p.id = f.person_id JOIN assets a ON a.id = f.asset_id WHERE p.name IS NOT NULL AND p.name <> '' ORDER BY p.id, f.id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "person": r.get::<_, String>(0)?, "hash": hex(r.get(1)?), "box": [r.get::<_, f64>(2)?, r.get::<_, f64>(3)?, r.get::<_, f64>(4)?, r.get::<_, f64>(5)?] })))?;
    write_lines(&d.join("people.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare("SELECT content_hash, removed_at FROM removed_assets WHERE allowed = 0 AND merged_into IS NULL ORDER BY asset_id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "removedAt": r.get::<_, i64>(1)? })))?;
    write_lines(&d.join("removed.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;
    Ok(s)
}

/// At startup: if the newest snapshot is over a day old (or there is none) and the library has content, take one in the background.
pub fn maybe_snapshot(db_path: &Path, library: &Path) -> Result<Option<BackupInfo>> {
    let conn = Connection::open(db_path)?;
    let items: i64 = conn.query_row("SELECT count(*) FROM assets", [], |r| r.get(0))?;
    let fresh = list(library).first().is_some_and(|b| chrono::Local::now().timestamp() - b.created_at < 24 * 3600);
    if items == 0 || fresh {
        return Ok(None);
    }
    let b = snapshot(&conn, library)?;
    export_sidecar(&conn, library)?;
    Ok(Some(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use tempfile::TempDir;

    #[test]
    fn snapshots_are_consistent_pruned_and_atomic() {
        let (lib, data) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let conn = db::open(&data.path().join("library.db")).unwrap();
        conn.execute("INSERT INTO sources (kind, name) VALUES ('folder','x')", []).unwrap();
        let first = snapshot(&conn, lib.path()).unwrap();
        let copy = Connection::open(lib.path().join("backups").join(&first.name)).unwrap();
        assert_eq!(copy.query_row("SELECT count(*) FROM sources", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        // pretend there are many old ones: only the newest KEEP stay
        for i in 0..10 {
            fs::write(lib.path().join("backups").join(format!("library-2020010{i}-000000.db")), b"x").unwrap();
        }
        snapshot(&conn, lib.path()).unwrap();
        let names = list(lib.path());
        assert_eq!(names.len(), KEEP);
        assert!(names[0].name > "library-2021".to_string(), "the new ones survive");
        assert!(fs::read_dir(lib.path().join("backups")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".partial")));
    }

    #[test]
    fn sidecar_export_holds_what_the_user_decided() {
        let (lib, data) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let conn = db::open(&data.path().join("library.db")).unwrap();
        conn.execute("INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, taken_at_source, imported_at, is_favorite, favorited_at) VALUES ('photo','a.jpg',1,x'0a0b',1,'exif',1,1,99)", []).unwrap();
        conn.execute("INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, taken_at_source, imported_at) VALUES ('photo','b.jpg',1,x'0c0d',2,'exif',1)", []).unwrap();
        conn.execute("INSERT INTO trips (name, start_utc, end_utc, created_at, cover_id) VALUES ('Lisbon', 1, 2, 0, 1)", []).unwrap();
        conn.execute("INSERT INTO trip_assets (trip_id, asset_id) VALUES (1, 1)", []).unwrap();
        conn.execute("INSERT INTO sources (kind, name, owner) VALUES ('phone','Alex''s Pixel','Alex')", []).unwrap();
        let s = export_sidecar(&conn, lib.path()).unwrap();
        assert_eq!((s.favorites, s.trips, s.sources), (1, 1, 1));
        let fav = fs::read_to_string(lib.path().join("sidecar/favorites.jsonl")).unwrap();
        assert!(fav.contains("\"hash\":\"0a0b\"") && !fav.contains("0c0d"));
        let trips = fs::read_to_string(lib.path().join("sidecar/trips.jsonl")).unwrap();
        assert!(trips.contains("Lisbon") && trips.contains("\"cover\":\"0a0b\"") && trips.contains("[\"0a0b\"]"));
        assert!(fs::read_to_string(lib.path().join("sidecar/sources.jsonl")).unwrap().contains("\"owner\":\"Alex\""));
    }
}
