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
}
