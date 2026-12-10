//! Albums: hand-made collections of photos and videos.

use anyhow::{bail, Result};
use rusqlite::Connection;

#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: i64,
    pub name: String,
    pub items: i64,
    /// Cover chosen by the user, else the newest item with a thumbnail.
    pub cover_id: Option<i64>,
}

fn now() -> i64 { chrono::Utc::now().timestamp() }

pub fn list(conn: &Connection) -> Result<Vec<Album>> {
    let mut st = conn.prepare(
        "SELECT a.id, a.name,
                (SELECT count(*) FROM album_assets x JOIN assets s ON s.id = x.asset_id WHERE x.album_id = a.id AND s.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = s.id AND hc.hidden = 1)),
                coalesce((SELECT s.id FROM assets s WHERE s.id = a.cover_asset_id AND s.has_thumb = 1 AND s.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = s.id AND hc.hidden = 1)),
                         (SELECT s.id FROM album_assets x JOIN assets s ON s.id = x.asset_id WHERE x.album_id = a.id AND s.has_thumb = 1 AND s.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = s.id AND hc.hidden = 1) ORDER BY s.taken_at_utc DESC LIMIT 1))
         FROM albums a ORDER BY a.name COLLATE NOCASE")?;
    let rows = st.query_map([], |r| Ok(Album { id: r.get(0)?, name: r.get(1)?, items: r.get(2)?, cover_id: r.get(3)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get(conn: &Connection, id: i64) -> Result<Album> {
    list(conn)?.into_iter().find(|a| a.id == id).ok_or_else(|| anyhow::anyhow!("That album no longer exists."))
}

pub fn create(conn: &Connection, name: &str) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() { bail!("Give the album a name."); }
    conn.execute("INSERT INTO albums (name, created_at) VALUES (?1, ?2)", rusqlite::params![name, now()])?;
    Ok(conn.last_insert_rowid())
}

pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() { bail!("Give the album a name."); }
    conn.execute("UPDATE albums SET name = ?1 WHERE id = ?2", rusqlite::params![name, id])?;
    Ok(())
}

pub fn delete(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM albums WHERE id = ?1", [id])?;
    Ok(())
}

pub fn add(conn: &mut Connection, id: i64, ids: &[i64]) -> Result<usize> {
    let tx = conn.transaction()?;
    let mut n = 0;
    {
        let mut st = tx.prepare("INSERT OR IGNORE INTO album_assets (album_id, asset_id, added_at) SELECT ?1, id, ?3 FROM assets WHERE id = ?2")?;
        for a in ids { n += st.execute(rusqlite::params![id, a, now()])?; }
    }
    tx.commit()?;
    Ok(n)
}

pub fn remove(conn: &mut Connection, id: i64, ids: &[i64]) -> Result<usize> {
    let tx = conn.transaction()?;
    let mut n = 0;
    {
        let mut st = tx.prepare("DELETE FROM album_assets WHERE album_id = ?1 AND asset_id = ?2")?;
        for a in ids { n += st.execute(rusqlite::params![id, a])?; }
    }
    tx.commit()?;
    Ok(n)
}

pub fn set_cover(conn: &Connection, id: i64, asset: i64) -> Result<()> {
    conn.execute("UPDATE albums SET cover_asset_id = ?1 WHERE id = ?2", rusqlite::params![asset, id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn albums_hold_items_and_survive_their_removal() {
        let mut conn = db::open_in_memory().unwrap();
        for i in 0..3u8 {
            conn.execute("INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, is_favorite, imported_at, has_thumb) VALUES ('photo', 'p', 1, ?1, ?2, 0, 'exif', 0, 0, 1)", rusqlite::params![vec![i; 32], 100 + i as i64]).unwrap();
        }
        let a = create(&conn, "  Summer ").unwrap();
        assert!(create(&conn, " ").is_err());
        assert_eq!(add(&mut conn, a, &[1, 2, 2, 99]).unwrap(), 2);
        let al = get(&conn, a).unwrap();
        assert_eq!((al.name.as_str(), al.items, al.cover_id), ("Summer", 2, Some(2)));
        set_cover(&conn, a, 1).unwrap();
        assert_eq!(get(&conn, a).unwrap().cover_id, Some(1));
        let f = crate::query::Filter { album_id: Some(a), ..Default::default() };
        assert_eq!(crate::query::get_items(&conn, 0, 10, &f).unwrap().len(), 2);
        assert_eq!(remove(&mut conn, a, &[1]).unwrap(), 1);
        delete(&conn, a).unwrap();
        assert_eq!(crate::query::count_items(&conn).unwrap(), 3);
        assert!(list(&conn).unwrap().is_empty());
    }
}
