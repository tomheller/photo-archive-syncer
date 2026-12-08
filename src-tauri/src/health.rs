//! Library health check: are the originals still there and still the bytes that were imported?
//! Every original is read once and hashed again (blake3, in parallel) against the hash stored at import.

use anyhow::Result;
use rayon::prelude::*;
use rusqlite::Connection;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub id: i64,
    pub path: String,
    /// "missing" | "changed" | "unreadable"
    pub problem: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub checked: usize,
    pub bytes: u64,
    pub missing: usize,
    pub changed: usize,
    pub unreadable: usize,
    pub thumbs_missing: usize,
    pub at: i64,
    /// The first few hundred problems; the counts above are complete.
    pub problems: Vec<Problem>,
    pub cancelled: bool,
}

const KEEP: usize = 500;

fn verify(library: &Path, id: i64, rel: &str, want: &[u8]) -> (Option<Problem>, u64) {
    let p = |problem: &str| Some(Problem { id, path: rel.to_string(), problem: problem.into() });
    let path = library.join("originals").join(rel);
    let f = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (p("missing"), 0),
        Err(_) => return (p("unreadable"), 0),
    };
    let mut h = blake3::Hasher::new();
    if h.update_reader(BufReader::with_capacity(1 << 20, f)).is_err() {
        return (p("unreadable"), 0);
    }
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if h.finalize().as_bytes().as_slice() == want { (None, size) } else { (p("changed"), size) }
}

pub fn check(conn: &Connection, library: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(usize, usize)) -> Result<Report> {
    let rows: Vec<(i64, String, Vec<u8>, bool)> = conn
        .prepare("SELECT id, path, content_hash, has_thumb FROM assets ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut rep = Report { at: chrono::Utc::now().timestamp(), ..Default::default() };
    for (i, chunk) in rows.chunks(48).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            rep.cancelled = true;
            return Ok(rep);
        }
        progress(i * 48, rows.len());
        let out: Vec<(Option<Problem>, u64, bool)> = chunk
            .par_iter()
            .map(|(id, rel, hash, has_thumb)| {
                let (p, size) = verify(library, *id, rel, hash);
                let thumb_gone = *has_thumb && !crate::thumbs::thumb_path(library, 256, &crate::ingest::hex(hash)).exists();
                (p, size, thumb_gone)
            })
            .collect();
        for (p, size, thumb_gone) in out {
            rep.checked += 1;
            rep.bytes += size;
            rep.thumbs_missing += thumb_gone as usize;
            if let Some(p) = p {
                match p.problem.as_str() { "missing" => rep.missing += 1, "changed" => rep.changed += 1, _ => rep.unreadable += 1 }
                if rep.problems.len() < KEEP { rep.problems.push(p); }
            }
        }
    }
    progress(rows.len(), rows.len());
    Ok(rep)
}

pub fn save(conn: &Connection, r: &Report) -> Result<()> {
    crate::db::set_setting(conn, "health_report", &serde_json::to_string(r)?)
}

pub fn last(conn: &Connection) -> Option<Report> {
    crate::db::get_setting(conn, "health_report").ok().flatten().and_then(|s| serde_json::from_str(&s).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn finds_missing_and_changed_originals() {
        let dir = std::env::temp_dir().join(format!("pas-health-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("originals")).unwrap();
        std::fs::write(dir.join("originals/ok.jpg"), b"fine").unwrap();
        std::fs::write(dir.join("originals/bad.jpg"), b"tampered").unwrap();
        let conn = db::open_in_memory().unwrap();
        let rows: [(&str, &[u8]); 3] = [("ok.jpg", b"fine"), ("bad.jpg", b"original"), ("gone.jpg", b"x")];
        for (p, content) in rows {
            conn.execute(
                "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, is_favorite, imported_at) VALUES ('photo', ?1, 1, ?2, 0, 0, 'exif', 0, 0)",
                rusqlite::params![p, blake3::hash(content).as_bytes().to_vec()],
            ).unwrap();
        }
        let r = check(&conn, &dir, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!((r.checked, r.missing, r.changed), (3, 1, 1));
        assert_eq!(r.problems.iter().map(|p| p.problem.as_str()).collect::<Vec<_>>(), ["changed", "missing"]);
        save(&conn, &r).unwrap();
        assert_eq!(last(&conn).unwrap().missing, 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
