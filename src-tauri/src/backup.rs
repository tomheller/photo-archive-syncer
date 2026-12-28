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
    snapshot_keeping(conn, library, None)
}

/// The same, but never clears away the named one (the backup that is about to be restored).
pub fn snapshot_keeping(conn: &Connection, library: &Path, keep: Option<&str>) -> Result<BackupInfo> {
    let d = dir(library);
    fs::create_dir_all(&d).context("cannot create the backups folder")?;
    let name = format!("library-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let dest = d.join(&name);
    let tmp = d.join(format!("{name}.partial"));
    let _ = fs::remove_file(&tmp);
    conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy().as_ref()]).context("the snapshot could not be written")?;
    {
        // Backups travel with the library folder. A key kept by an earlier version must not.
        let c = Connection::open(&tmp)?;
        c.pragma_update(None, "secure_delete", "ON")?;
        c.execute("DELETE FROM settings WHERE key LIKE 'wa_key_ref.%.key'", [])?;
    }
    fs::File::open(&tmp)?.sync_all()?;
    fs::rename(&tmp, &dest)?; // never a half-written file under the final name
    let size = fs::metadata(&dest)?.len();
    let old: Vec<BackupInfo> = list(library).into_iter().skip(KEEP).collect();
    // If the library suddenly got much smaller (a lost database, started afresh), a week of small copies must not push out the last full one.
    let full = old.iter().max_by_key(|b| b.size).filter(|b| b.size > size.saturating_mul(2)).map(|b| b.name.clone());
    for old in old.iter().filter(|b| Some(b.name.as_str()) != keep && Some(&b.name) != full.as_ref()) {
        let _ = fs::remove_file(d.join(&old.name));
    }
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
    let mut s = SidecarSummary::default();
    if crate::restore::unfinished(conn).is_some() {
        return Ok(s); // the restore still needs what is there
    }
    // Same thought as for snapshots: a library that lost most of its items must not overwrite what the export knew.
    let before = fs::read_to_string(d.join("items.jsonl")).map(|t| t.lines().count() as i64).unwrap_or(0);
    let items: i64 = conn.query_row("SELECT count(*) FROM assets", [], |r| r.get(0))?;
    if before > 20 && before > items * 2 {
        fs::rename(&d, library.join(format!("sidecar-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"))))?;
    }
    fs::create_dir_all(&d)?;

    let mut st = conn.prepare("SELECT content_hash, favorited_at FROM assets WHERE is_favorite = 1 ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "favoritedAt": r.get::<_, Option<i64>>(1)? })))?;
    s.favorites = write_lines(&d.join("favorites.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare(
        "SELECT t.id, t.name, t.start_utc, t.end_utc, t.auto, t.locked, (SELECT content_hash FROM assets WHERE id = t.cover_id), t.reviewed FROM trips t ORDER BY t.start_utc",
    )?;
    let trips: Vec<(i64, serde_json::Value)> = st
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, serde_json::json!({ "name": r.get::<_, String>(1)?, "startUtc": r.get::<_, i64>(2)?, "endUtc": r.get::<_, i64>(3)?, "auto": r.get::<_, i64>(4)? != 0, "locked": r.get::<_, i64>(5)? != 0, "cover": r.get::<_, Option<Vec<u8>>>(6)?.map(hex), "reviewed": r.get::<_, i64>(7)? != 0 })))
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

    let mut st = conn.prepare("SELECT jid, display_name, alias, is_group, hidden, coalesce(jid, 'manual:' || id), (SELECT json_group_array(jid) FROM chat_jid_alias WHERE chat_id = chats.id) FROM chats ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "jid": r.get::<_, Option<String>>(0)?, "name": r.get::<_, String>(1)?, "alias": r.get::<_, Option<String>>(2)?, "isGroup": r.get::<_, i64>(3)? != 0, "hidden": r.get::<_, i64>(4)? != 0, "key": r.get::<_, String>(5)?, "aliases": serde_json::from_str::<serde_json::Value>(&r.get::<_, String>(6)?).unwrap_or_default() })))?;
    s.chats = write_lines(&d.join("chats.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;
    let mut st = conn.prepare("SELECT a.content_hash, c.jid, o.from_me, coalesce(c.jid, 'manual:' || c.id) FROM occurrences o JOIN assets a ON a.id = o.asset_id JOIN chats c ON c.id = o.chat_id ORDER BY o.id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "chat": r.get::<_, Option<String>>(1)?, "fromMe": r.get::<_, Option<i64>>(2)?, "chatKey": r.get::<_, String>(3)? })))?;
    write_lines(&d.join("chat_items.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare("SELECT kind, name, owner, device_serial, device_model, config_json, last_sync_at FROM sources ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "kind": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "owner": r.get::<_, Option<String>>(2)?, "serial": r.get::<_, Option<String>>(3)?, "model": r.get::<_, Option<String>>(4)?, "config": r.get::<_, Option<String>>(5)?, "lastSyncAt": r.get::<_, Option<i64>>(6)? })))?;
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
    let mut st = conn.prepare("SELECT p.name, a.content_hash, f.x, f.y, f.w, f.h, p.id, p.hidden FROM faces f JOIN people p ON p.id = f.person_id JOIN assets a ON a.id = f.asset_id WHERE p.name IS NOT NULL AND p.name <> '' ORDER BY p.id, f.id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "person": r.get::<_, String>(0)?, "hash": hex(r.get(1)?), "box": [r.get::<_, f64>(2)?, r.get::<_, f64>(3)?, r.get::<_, f64>(4)?, r.get::<_, f64>(5)?], "personId": r.get::<_, i64>(6)?, "hidden": r.get::<_, i64>(7)? != 0 })))?;
    write_lines(&d.join("people.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare("SELECT content_hash, removed_at, (SELECT content_hash FROM assets WHERE id = merged_into), allowed FROM removed_assets ORDER BY asset_id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "removedAt": r.get::<_, i64>(1)?, "mergedInto": r.get::<_, Option<Vec<u8>>>(2)?.map(hex), "allowed": r.get::<_, i64>(3)? != 0 })))?;
    write_lines(&d.join("removed.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    // What cannot be read from the files again: dates and places that came from elsewhere, the trash, manual labels.
    let mut st = conn.prepare("SELECT content_hash, path, taken_at_utc, utc_offset_min, taken_at_source, lat, lon, geo_source, trashed_at IS NOT NULL, id IN (SELECT asset_id FROM trip_excluded), class_locked, media_class, imported_at FROM assets ORDER BY id")?;
    let rows = st.query_map([], |r| {
        let mut v = serde_json::json!({ "hash": hex(r.get(0)?), "path": r.get::<_, String>(1)?, "takenAtUtc": r.get::<_, i64>(2)?, "utcOffsetMin": r.get::<_, i64>(3)?, "takenAtSource": r.get::<_, String>(4)?, "importedAt": r.get::<_, i64>(12)? });
        if let (Some(lat), Some(lon)) = (r.get::<_, Option<f64>>(5)?, r.get::<_, Option<f64>>(6)?) {
            v["lat"] = lat.into();
            v["lon"] = lon.into();
            v["geoSource"] = r.get::<_, Option<String>>(7)?.into();
        }
        for (i, k) in [(8, "trashed"), (9, "tripExcluded"), (10, "classLocked")] {
            if r.get::<_, i64>(i)? != 0 { v[k] = true.into(); }
        }
        if v["classLocked"] == true { v["class"] = r.get::<_, Option<String>>(11)?.into(); }
        Ok(v)
    })?;
    write_lines(&d.join("items.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare("SELECT a.content_hash, s.kind, s.name, o.source_path, o.source_size, o.source_mtime, o.seen_at, o.wa, o.from_me, o.forwarded, coalesce(c.jid, 'manual:' || c.id)
        FROM occurrences o JOIN assets a ON a.id = o.asset_id JOIN sources s ON s.id = o.source_id LEFT JOIN chats c ON c.id = o.chat_id ORDER BY o.id")?;
    let rows = st.query_map([], |r| Ok(serde_json::json!({ "hash": hex(r.get(0)?), "kind": r.get::<_, String>(1)?, "source": r.get::<_, String>(2)?, "path": r.get::<_, String>(3)?, "size": r.get::<_, i64>(4)?, "mtime": r.get::<_, i64>(5)?, "seenAt": r.get::<_, i64>(6)?, "wa": r.get::<_, i64>(7)? != 0, "fromMe": r.get::<_, Option<i64>>(8)?, "forwarded": r.get::<_, Option<i64>>(9)?, "chatKey": r.get::<_, Option<String>>(10)? })))?;
    write_lines(&d.join("occurrences.jsonl"), rows.collect::<rusqlite::Result<_>>()?)?;

    let mut st = conn.prepare("SELECT key, value FROM settings ORDER BY key")?;
    let all: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut picks = vec![];
    for (k, v) in &all {
        let (Some(year), Ok(m)) = (k.strip_prefix("calendar.").and_then(|y| y.parse::<i64>().ok()), serde_json::from_str::<std::collections::BTreeMap<u32, i64>>(v)) else { continue };
        for (slot, id) in m {
            if let Ok(h) = conn.query_row("SELECT content_hash FROM assets WHERE id = ?1", [id], |r| r.get::<_, Vec<u8>>(0)) {
                picks.push(serde_json::json!({ "year": year, "slot": slot, "hash": hex(h) }));
            }
        }
    }
    write_lines(&d.join("calendar.jsonl"), picks)?;
    // Only named settings: others hold paths and references to secrets.
    let kept = all.iter().filter(|(k, _)| crate::restore::PORTABLE.contains(&k.as_str())).map(|(k, v)| serde_json::json!({ "key": k, "value": v })).collect();
    write_lines(&d.join("settings.jsonl"), kept)?;
    Ok(s)
}

/// At startup: if the newest snapshot is over a day old (or there is none) and the library has content, take one in the background.
pub fn maybe_snapshot(db_path: &Path, library: &Path) -> Result<Option<BackupInfo>> {
    let conn = Connection::open(db_path)?;
    let items: i64 = conn.query_row("SELECT count(*) FROM assets", [], |r| r.get(0))?;
    let fresh = list(library).first().is_some_and(|b| chrono::Local::now().timestamp() - b.created_at < 24 * 3600);
    if items == 0 || fresh || crate::restore::unfinished(&conn).is_some() {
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
        conn.execute("INSERT INTO settings VALUES ('wa_key_ref.1.key','c0ffee-secret')", []).unwrap();
        let first = snapshot(&conn, lib.path()).unwrap();
        let copy = Connection::open(lib.path().join("backups").join(&first.name)).unwrap();
        assert!(!fs::read(lib.path().join("backups").join(&first.name)).unwrap().windows(13).any(|w| w == b"c0ffee-secret"), "no key in a backup");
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
