//! Items whose capture date was guessed (file time, file name, video tag) rather than read from the photo, and the
//! two things a person can do about each: say the date is right, or give the right one. Either way it becomes "manual".

use anyhow::{Context, Result};
use chrono::NaiveDateTime;
use rusqlite::{params_from_iter, types::Value, Connection};
use serde::Serialize;

use crate::dates::{self, Stamp};

/// `taken_at_source` values that are a guess.
const GUESSED: &str = "'mtime','filename','video_meta'";

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GuessedItem {
    pub id: i64,
    pub kind: String,
    pub has_thumb: bool,
    /// File name as stored in the library.
    pub name: String,
    pub taken_at_utc: i64,
    pub utc_offset_min: i32,
    /// "mtime" | "filename" | "video_meta"
    pub source: String,
    /// Folder the first copy came from ("Photos from 2020", "WhatsApp Images"): often says more than the date does.
    pub folder: Option<String>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GuessedOverview {
    pub items: Vec<GuessedItem>,
    pub mtime: usize,
    pub filename: usize,
    pub video_meta: usize,
}

pub fn list_guessed(conn: &Connection) -> Result<GuessedOverview> {
    // File time is the weakest guess, so it comes first; within a kind, oldest date first.
    let mut stmt = conn.prepare(&format!(
        "SELECT a.id, a.kind, a.has_thumb, a.path, a.taken_at_utc, a.utc_offset_min, a.taken_at_source,
                (SELECT source_path FROM occurrences o WHERE o.asset_id = a.id ORDER BY o.id LIMIT 1)
         FROM assets a
         WHERE a.trashed_at IS NULL AND a.taken_at_source IN ({GUESSED})
         ORDER BY CASE a.taken_at_source WHEN 'mtime' THEN 0 WHEN 'video_meta' THEN 1 ELSE 2 END, a.taken_at_utc, a.id"
    ))?;
    let rows = stmt.query_map([], |r| {
        let path: String = r.get(3)?;
        let src: Option<String> = r.get(7)?;
        Ok(GuessedItem {
            id: r.get(0)?,
            kind: r.get(1)?,
            has_thumb: r.get::<_, i64>(2)? != 0,
            name: path.rsplit('/').next().unwrap_or(&path).to_string(),
            taken_at_utc: r.get(4)?,
            utc_offset_min: r.get(5)?,
            source: r.get(6)?,
            folder: src.and_then(|p| p.replace('\\', "/").rsplit('/').nth(1).map(str::to_string)),
        })
    })?;
    let mut out = GuessedOverview::default();
    for it in rows {
        let it = it?;
        match it.source.as_str() {
            "mtime" => out.mtime += 1,
            "video_meta" => out.video_meta += 1,
            _ => out.filename += 1,
        }
        out.items.push(it);
    }
    Ok(out)
}

/// `local`: a wall-clock time `YYYY-MM-DDTHH:MM[:SS]` in this computer's zone, or None to keep the date as it is.
/// Returns how many items changed.
pub fn set_taken(conn: &Connection, ids: &[i64], local: Option<&str>) -> Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let marks = vec!["?"; ids.len()].join(",");
    let idv = ids.iter().map(|i| Value::Integer(*i));
    match local {
        None => Ok(conn.execute(&format!("UPDATE assets SET taken_at_source = 'manual' WHERE id IN ({marks})"), params_from_iter(idv))?),
        Some(text) => {
            let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S")
                .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M"))
                .with_context(|| format!("not a date and time: {text}"))?;
            let d = dates::resolve(Some(Stamp { local: naive, offset_min: None }), None, "", 0);
            let mut args = vec![Value::Integer(d.utc), Value::Integer(d.offset_min as i64)];
            args.extend(idv);
            Ok(conn.execute(
                &format!("UPDATE assets SET taken_at_utc = ?, utc_offset_min = ?, taken_at_source = 'manual' WHERE id IN ({marks})"),
                params_from_iter(args),
            )?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn add(conn: &Connection, n: u8, src: &str, utc: i64, trashed: bool) {
        conn.execute(
            "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, taken_at_source, imported_at, trashed_at) VALUES ('photo', ?1, 1, ?2, ?3, ?4, 0, ?5)",
            rusqlite::params![format!("2026/12/p{n}.jpg"), vec![n; 32], utc, src, trashed.then_some(1)],
        )
        .unwrap();
    }

    #[test]
    fn lists_only_live_guesses_weakest_first() {
        let conn = db::open_in_memory().unwrap();
        add(&conn, 1, "exif", 10, false);
        add(&conn, 2, "filename", 20, false);
        add(&conn, 3, "mtime", 30, false);
        add(&conn, 4, "mtime", 40, true);
        add(&conn, 5, "manual", 50, false);
        add(&conn, 6, "video_meta", 60, false);
        let o = list_guessed(&conn).unwrap();
        assert_eq!(o.items.iter().map(|i| i.id).collect::<Vec<_>>(), [3, 6, 2]);
        assert_eq!((o.mtime, o.video_meta, o.filename), (1, 1, 1));
        assert_eq!(o.items[0].name, "p3.jpg");
    }

    #[test]
    fn confirm_and_set_both_end_up_manual_and_leave_the_review() {
        let conn = db::open_in_memory().unwrap();
        add(&conn, 1, "mtime", 100, false);
        add(&conn, 2, "filename", 200, false);
        assert_eq!(set_taken(&conn, &[1], None).unwrap(), 1);
        let (utc, src): (i64, String) = conn.query_row("SELECT taken_at_utc, taken_at_source FROM assets WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((utc, src.as_str()), (100, "manual"), "confirming keeps the date");
        assert_eq!(set_taken(&conn, &[2], Some("2020-12-22T11:25")).unwrap(), 1);
        let (utc, src): (i64, String) = conn.query_row("SELECT taken_at_utc, taken_at_source FROM assets WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(src, "manual");
        assert_eq!(dates::local_day(utc, dates::system_offset_at(utc)), "2020-12-22");
        assert!(list_guessed(&conn).unwrap().items.is_empty());
        assert!(set_taken(&conn, &[1], Some("yesterday")).is_err());
    }
}
