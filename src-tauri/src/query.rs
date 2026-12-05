//! Read-side queries for the UI. Grouping is a query, not stored data (plan §5):
//! section key = strftime(fmt, taken_at_utc + utc_offset_min*60), i.e. local time at capture.

use anyhow::{bail, Result};
use rusqlite::{params_from_iter, types::Value, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    pub favorites_only: bool,
    /// "photo" | "video"
    pub kind: Option<String>,
    pub has_location: bool,
}

impl Filter {
    fn where_clause(&self) -> (String, Vec<Value>) {
        let mut sql = String::from("trashed_at IS NULL");
        let mut args = vec![];
        if self.favorites_only {
            sql.push_str(" AND is_favorite = 1");
        }
        if let Some(k) = self.kind.as_deref().filter(|k| *k == "photo" || *k == "video") {
            sql.push_str(" AND kind = ?");
            args.push(Value::Text(k.to_string()));
        }
        if self.has_location {
            sql.push_str(" AND lat IS NOT NULL");
        }
        (sql, args)
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub key: String,
    pub photos: i64,
    pub videos: i64,
    /// Index of this section's first item in the full, newest-first list: lets the UI fetch pages by range.
    pub offset_index: i64,
}

pub fn get_sections(conn: &Connection, granularity: &str, f: &Filter) -> Result<Vec<Section>> {
    let fmt = match granularity {
        "year" => "%Y",
        "month" => "%Y-%m",
        "day" => "%Y-%m-%d",
        g => bail!("unknown granularity {g:?}"),
    };
    let (wh, args) = f.where_clause();
    let sql = format!(
        "SELECT strftime('{fmt}', taken_at_utc + utc_offset_min * 60, 'unixepoch') AS k,
                SUM(kind = 'photo'), SUM(kind = 'video')
         FROM assets WHERE {wh} GROUP BY k ORDER BY k DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut offset = 0;
    let rows = stmt.query_map(params_from_iter(args), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
    let mut out = vec![];
    for row in rows {
        let (key, photos, videos) = row?;
        out.push(Section { key, photos, videos, offset_index: offset });
        offset += photos + videos;
    }
    Ok(out)
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: i64,
    pub kind: String,
    pub favorite: bool,
    pub has_thumb: bool,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub taken_at_utc: i64,
    pub utc_offset_min: i64,
}

pub fn get_items(conn: &Connection, offset: i64, limit: i64, f: &Filter) -> Result<Vec<Item>> {
    let (wh, mut args) = f.where_clause();
    args.push(Value::Integer(limit.clamp(0, 5000)));
    args.push(Value::Integer(offset.max(0)));
    let sql = format!(
        "SELECT id, kind, is_favorite, has_thumb, width, height, duration_ms, taken_at_utc, utc_offset_min
         FROM assets WHERE {wh} ORDER BY taken_at_utc DESC, id DESC LIMIT ? OFFSET ?"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), |r| {
        Ok(Item {
            id: r.get(0)?,
            kind: r.get(1)?,
            favorite: r.get::<_, i64>(2)? != 0,
            has_thumb: r.get::<_, i64>(3)? != 0,
            width: r.get(4)?,
            height: r.get(5)?,
            duration_ms: r.get(6)?,
            taken_at_utc: r.get(7)?,
            utc_offset_min: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn count_items(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM assets WHERE trashed_at IS NULL", [], |r| r.get(0))?)
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence {
    pub source_kind: String,
    pub source_name: String,
    pub source_path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub id: i64,
    pub kind: String,
    /// Path relative to `<library>/originals`.
    pub path: String,
    pub size_bytes: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub taken_at_utc: i64,
    pub utc_offset_min: i64,
    pub taken_at_source: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub favorite: bool,
    pub occurrences: Vec<Occurrence>,
}

pub fn get_detail(conn: &Connection, id: i64) -> Result<Detail> {
    let mut d = conn.query_row(
        "SELECT id, kind, path, size_bytes, width, height, duration_ms, taken_at_utc, utc_offset_min, taken_at_source,
                lat, lon, camera_make, camera_model, is_favorite FROM assets WHERE id = ?1",
        [id],
        |r| {
            Ok(Detail {
                id: r.get(0)?, kind: r.get(1)?, path: r.get(2)?, size_bytes: r.get(3)?, width: r.get(4)?, height: r.get(5)?,
                duration_ms: r.get(6)?, taken_at_utc: r.get(7)?, utc_offset_min: r.get(8)?, taken_at_source: r.get(9)?,
                lat: r.get(10)?, lon: r.get(11)?, camera_make: r.get(12)?, camera_model: r.get(13)?,
                favorite: r.get::<_, i64>(14)? != 0, occurrences: vec![],
            })
        },
    )?;
    let mut stmt = conn.prepare(
        "SELECT s.kind, s.name, o.source_path FROM occurrences o JOIN sources s ON s.id = o.source_id
         WHERE o.asset_id = ?1 ORDER BY o.id",
    )?;
    d.occurrences = stmt
        .query_map([id], |r| Ok(Occurrence { source_kind: r.get(0)?, source_name: r.get(1)?, source_path: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(d)
}

/// Favorite is a property of the asset, so a merged duplicate keeps it if any member had it (plan 6.2).
pub fn set_favorite(conn: &Connection, ids: &[i64], favorite: bool) -> Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let marks = vec!["?"; ids.len()].join(",");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let mut args: Vec<Value> = vec![Value::Integer(favorite as i64), if favorite { Value::Integer(now) } else { Value::Null }];
    args.extend(ids.iter().map(|i| Value::Integer(*i)));
    Ok(conn.execute(&format!("UPDATE assets SET is_favorite = ?, favorited_at = ? WHERE id IN ({marks})"), params_from_iter(args))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn seed(conn: &Connection) {
        // (utc, offset, kind, fav): 23:30 UTC on 4 Mar at +02:00 is 5 Mar locally.
        let rows = [
            (1_709_595_000_i64, 120, "photo", 0), // 2024-03-05 01:30 local
            (1_709_500_000, 0, "video", 1),       // 2024-03-03
            (1_700_000_000, 0, "photo", 0),       // 2023-11-14
            (1_700_000_100, 0, "photo", 1),       // 2023-11-14
        ];
        for (i, (utc, off, kind, fav)) in rows.iter().enumerate() {
            conn.execute(
                "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, is_favorite, imported_at)
                 VALUES (?1, 'p', 1, ?2, ?3, ?4, 'exif', ?5, 0)",
                rusqlite::params![kind, vec![i as u8; 32], utc, off, fav],
            )
            .unwrap();
        }
    }

    #[test]
    fn sections_group_by_local_time_with_offsets() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        let day = get_sections(&conn, "day", &Filter::default()).unwrap();
        let keys: Vec<_> = day.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["2024-03-05", "2024-03-03", "2023-11-14"]);
        assert_eq!(day.iter().map(|s| s.offset_index).collect::<Vec<_>>(), [0, 1, 2]);
        let year = get_sections(&conn, "year", &Filter::default()).unwrap();
        assert_eq!((year[0].key.as_str(), year[0].photos, year[0].videos), ("2024", 1, 1));
        assert_eq!(year[1].offset_index, 2);
        assert!(get_sections(&conn, "decade", &Filter::default()).is_err());
    }

    #[test]
    fn items_are_newest_first_and_page_consistently_with_sections() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        let all = get_items(&conn, 0, 10, &Filter::default()).unwrap();
        assert!(all.windows(2).all(|w| w[0].taken_at_utc >= w[1].taken_at_utc));
        let page = get_items(&conn, 2, 2, &Filter::default()).unwrap();
        assert_eq!(page.iter().map(|i| i.id).collect::<Vec<_>>(), all[2..].iter().map(|i| i.id).collect::<Vec<_>>());
    }

    #[test]
    fn filters_apply_to_sections_and_items() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        let fav = Filter { favorites_only: true, ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &fav).unwrap().len(), 2);
        let vids = Filter { kind: Some("video".into()), ..Default::default() };
        assert_eq!(get_sections(&conn, "year", &vids).unwrap().len(), 1);
        conn.execute("UPDATE assets SET trashed_at = 1 WHERE id = 1", []).unwrap();
        assert_eq!(count_items(&conn).unwrap(), 3);
    }

    #[test]
    fn favorite_and_detail_roundtrip() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        conn.execute("INSERT INTO sources (kind, name) VALUES ('folder', '/photos')", []).unwrap();
        conn.execute(
            "INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at) VALUES (1, 1, '/photos/a.jpg', 1, 1, 0)",
            [],
        )
        .unwrap();
        assert_eq!(set_favorite(&conn, &[1, 3], true).unwrap(), 2);
        let d = get_detail(&conn, 1).unwrap();
        assert!(d.favorite);
        assert_eq!(d.occurrences, vec![Occurrence { source_kind: "folder".into(), source_name: "/photos".into(), source_path: "/photos/a.jpg".into() }]);
        set_favorite(&conn, &[1], false).unwrap();
        assert!(!get_detail(&conn, 1).unwrap().favorite);
        assert_eq!(set_favorite(&conn, &[], true).unwrap(), 0);
        assert!(get_detail(&conn, 999).is_err());
    }

    #[test]
    fn hundred_thousand_rows_stay_fast() {
        let conn = db::open_in_memory().unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        {
            let mut st = tx
                .prepare("INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, imported_at)
                          VALUES ('photo','p',1,?1,?2,60,'exif',0)")
                .unwrap();
            for i in 0..100_000_i64 {
                let mut h = [0u8; 32];
                h[..8].copy_from_slice(&i.to_le_bytes());
                st.execute(rusqlite::params![h.as_slice(), 1_500_000_000 + i * 900]).unwrap();
            }
        }
        tx.commit().unwrap();
        let t = std::time::Instant::now();
        let days = get_sections(&conn, "day", &Filter::default()).unwrap();
        let sec_ms = t.elapsed().as_millis();
        let t = std::time::Instant::now();
        let page = get_items(&conn, 90_000, 500, &Filter::default()).unwrap();
        let page_ms = t.elapsed().as_millis();
        assert_eq!(page.len(), 500);
        assert!(days.len() > 1000);
        // Debug build, generous bounds: this guards against accidental full-table-scan-per-row regressions.
        assert!(sec_ms < 1500, "sections took {sec_ms} ms");
        assert!(page_ms < 1500, "deep page took {page_ms} ms");
        eprintln!("100k rows: sections(day) {sec_ms} ms, deep page {page_ms} ms");
    }
}
