//! Chats: the overview, and the edits that fix what automatic matching could not (plan 4.2.2 and 6.5).
//! A chat is one person or group across all phones. Files with no known chat are "Unsorted".

use anyhow::{bail, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection};
use serde::Serialize;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatCard {
    pub id: i64,
    /// What to show: the user's alias if set, else the name from WhatsApp or the phone number.
    pub name: String,
    pub alias: Option<String>,
    pub is_group: bool,
    pub items: i64,
    pub latest_utc: Option<i64>,
    pub cover_id: Option<i64>,
    /// Its items are kept out of the library, search and calendar.
    pub hidden: bool,
    /// Phones this chat was seen on.
    pub phones: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Unsorted {
    pub items: i64,
    pub covers: Vec<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsOverview {
    pub chats: Vec<ChatCard>,
    pub unsorted: Unsorted,
    /// All WhatsApp items, sorted or not.
    pub whatsapp_items: i64,
}

/// Assets that came from WhatsApp and have no chat on any of their occurrences.
const UNSORTED: &str = "EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.wa = 1 AND o.chat_id IS NULL)
     AND NOT EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.chat_id IS NOT NULL)";
pub const UNSORTED_FILTER: &str = UNSORTED;

pub fn overview(conn: &Connection) -> Result<ChatsOverview> {
    let mut stmt = conn.prepare(
        "SELECT c.id, coalesce(c.alias, c.display_name), c.alias, c.is_group, count(DISTINCT a.id), max(a.taken_at_utc),
                (SELECT a2.id FROM occurrences o2 JOIN assets a2 ON a2.id = o2.asset_id
                  WHERE o2.chat_id = c.id AND a2.trashed_at IS NULL AND a2.kind = 'photo' ORDER BY a2.taken_at_utc DESC LIMIT 1),
                (SELECT group_concat(DISTINCT replace(s.name, ',', char(31))) FROM occurrences o3 JOIN sources s ON s.id = o3.source_id WHERE o3.chat_id = c.id), c.hidden
         FROM chats c
         LEFT JOIN occurrences o ON o.chat_id = c.id
         LEFT JOIN assets a ON a.id = o.asset_id AND a.trashed_at IS NULL
         GROUP BY c.id
         ORDER BY max(a.taken_at_utc) IS NULL, max(a.taken_at_utc) DESC, c.id",
    )?;
    let chats = stmt
        .query_map([], |r| {
            let phones: Option<String> = r.get(7)?;
            Ok(ChatCard {
                id: r.get(0)?, name: r.get(1)?, alias: r.get(2)?, is_group: r.get::<_, i64>(3)? != 0, items: r.get(4)?, latest_utc: r.get(5)?, cover_id: r.get(6)?, hidden: r.get::<_, i64>(8)? != 0,
                phones: phones.map(|p| p.split(',').map(|n| n.replace('\u{1f}', ",")).collect()).unwrap_or_default(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let items: i64 = conn.query_row(&format!("SELECT count(*) FROM assets WHERE trashed_at IS NULL AND {UNSORTED}"), [], |r| r.get(0))?;
    let covers = {
        let mut s = conn.prepare(&format!("SELECT id FROM assets WHERE trashed_at IS NULL AND kind = 'photo' AND {UNSORTED} ORDER BY taken_at_utc DESC LIMIT 4"))?;
        let rows = s.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<i64>>>()?
    };
    let whatsapp_items = conn.query_row("SELECT count(DISTINCT o.asset_id) FROM occurrences o JOIN assets a ON a.id = o.asset_id WHERE o.wa = 1 AND a.trashed_at IS NULL", [], |r| r.get(0))?;
    Ok(ChatsOverview { chats, unsorted: Unsorted { items, covers }, whatsapp_items })
}

pub fn get_chat(conn: &Connection, id: i64) -> Result<ChatCard> {
    overview(conn)?.chats.into_iter().find(|c| c.id == id).ok_or_else(|| anyhow::anyhow!("Chat not found."))
}

/// SQL condition: the asset (by table alias or name) is in no hidden chat.
pub fn not_hidden(asset: &str) -> String {
    format!("NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = {asset}.id AND hc.hidden = 1)")
}

/// Hide a chat's items from the library, search and calendar (or show them again). They stay in the chat itself.
pub fn set_hidden(conn: &Connection, id: i64, hidden: bool) -> Result<()> {
    exists(conn, id)?;
    conn.execute("UPDATE chats SET hidden = ?2 WHERE id = ?1", params![id, hidden as i64])?;
    Ok(())
}

fn in_list(ids: &[i64]) -> (String, Vec<Value>) {
    // Written out rather than bound: SQLite limits the number of parameters, and a selection can be larger than that.
    (ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","), vec![])
}

fn exists(conn: &Connection, id: i64) -> Result<()> {
    let ok: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM chats WHERE id = ?1)", [id], |r| r.get(0))?;
    if ok { Ok(()) } else { bail!("Chat not found.") }
}

/// A chat made by hand, for files WhatsApp's database could not place.
pub fn create(conn: &Connection, name: &str, is_group: bool) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        bail!("Give the chat a short name.");
    }
    conn.execute("INSERT INTO chats (display_name, is_group) VALUES (?1, ?2)", params![name, is_group as i64])?;
    Ok(conn.last_insert_rowid())
}

/// Set (or with an empty name, clear) the user's own name for a chat.
pub fn set_alias(conn: &Connection, id: i64, alias: &str) -> Result<()> {
    exists(conn, id)?;
    let a = alias.trim();
    if a.chars().count() > 80 {
        bail!("That name is too long.");
    }
    conn.execute("UPDATE chats SET alias = ?2 WHERE id = ?1", params![id, if a.is_empty() { None } else { Some(a) }])?;
    Ok(())
}

/// Put items into a chat. Applies to the item's WhatsApp occurrences, replacing any chat they had.
/// Returns how many items were affected; items with no WhatsApp origin are left alone.
pub fn assign(conn: &mut Connection, asset_ids: &[i64], chat_id: i64) -> Result<usize> {
    exists(conn, chat_id)?;
    if asset_ids.is_empty() {
        return Ok(0);
    }
    let (marks, mut args) = in_list(asset_ids);
    let affected: i64 = conn.query_row(&format!("SELECT count(DISTINCT asset_id) FROM occurrences WHERE wa = 1 AND asset_id IN ({marks})"), params_from_iter(args.iter()), |r| r.get(0))?;
    args.insert(0, Value::Integer(chat_id));
    conn.execute(&format!("UPDATE occurrences SET chat_id = ? WHERE wa = 1 AND asset_id IN ({marks})"), params_from_iter(args))?;
    Ok(affected as usize)
}

/// Back to Unsorted.
pub fn unassign(conn: &Connection, asset_ids: &[i64]) -> Result<usize> {
    if asset_ids.is_empty() {
        return Ok(0);
    }
    let (marks, args) = in_list(asset_ids);
    Ok(conn.execute(&format!("UPDATE occurrences SET chat_id = NULL WHERE wa = 1 AND chat_id IS NOT NULL AND asset_id IN ({marks})"), params_from_iter(args))?)
}

/// Merge chats into the first one (e.g. the same person saved under two numbers). The others' WhatsApp ids are remembered,
/// so a later match goes to the merged chat instead of recreating them.
pub fn merge(conn: &mut Connection, ids: &[i64]) -> Result<i64> {
    let Some((&target, rest)) = ids.split_first() else { bail!("Pick at least two chats to merge.") };
    if rest.is_empty() {
        bail!("Pick at least two chats to merge.");
    }
    let tx = conn.transaction()?;
    exists(&tx, target)?;
    for &c in rest.iter().filter(|c| **c != target) {
        exists(&tx, c)?;
        tx.execute("UPDATE occurrences SET chat_id = ?1 WHERE chat_id = ?2", params![target, c])?;
        tx.execute("INSERT OR REPLACE INTO chat_jid_alias (jid, chat_id) SELECT jid, ?1 FROM chats WHERE id = ?2 AND jid IS NOT NULL", params![target, c])?;
        tx.execute("UPDATE chat_jid_alias SET chat_id = ?1 WHERE chat_id = ?2", params![target, c])?;
        // Merging must not quietly bring a hidden chat's items back into the library.
        tx.execute("UPDATE chats SET hidden = 1 WHERE id = ?1 AND (SELECT hidden FROM chats WHERE id = ?2) = 1", params![target, c])?;
        tx.execute("DELETE FROM chats WHERE id = ?1", [c])?;
    }
    tx.commit()?;
    Ok(target)
}

/// Delete a chat. Its files stay in the library and go back to Unsorted.
pub fn delete(conn: &mut Connection, id: i64) -> Result<()> {
    let tx = conn.transaction()?;
    exists(&tx, id)?;
    tx.execute("UPDATE occurrences SET chat_id = NULL WHERE chat_id = ?1", [id])?;
    tx.execute("DELETE FROM chats WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{get_items, Filter};
    use crate::whatsapp::{self, resolve_from_db};
    use crate::db;
    use std::collections::HashMap;
    use tempfile::TempDir;

    const WA: &str = "/sdcard/Android/media/com.whatsapp/WhatsApp/Media";

    fn asset(conn: &Connection, i: i64, day: i64) -> i64 {
        conn.execute(
            "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, taken_at_source, imported_at, has_thumb) VALUES ('photo','p',?3,?1,?2,'filename',0,0)",
            params![vec![i as u8; 4], 1_700_000_000 + day * 86_400, 1000 + i],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn occ(conn: &Connection, asset: i64, source: i64, path: &str, size: i64) {
        conn.execute(
            "INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at, wa) VALUES (?1,?2,?3,?4,0,0,?5)",
            params![asset, source, path, size, whatsapp::is_whatsapp_path(path) as i64],
        )
        .unwrap();
    }

    fn source(conn: &Connection, name: &str) -> i64 {
        conn.execute("INSERT INTO sources (kind, name, device_serial) VALUES ('phone', ?1, ?1)", [name]).unwrap();
        conn.last_insert_rowid()
    }

    /// A msgstore.db with the tables the resolver reads. `msgs`: (message id, chat jid, subject, file_path, size)
    fn msgstore(dir: &TempDir, msgs: &[(i64, &str, Option<&str>, &str, i64)]) -> std::path::PathBuf {
        let p = dir.path().join("msgstore.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch(
            "CREATE TABLE jid (_id INTEGER PRIMARY KEY, raw_string TEXT);
             CREATE TABLE chat (_id INTEGER PRIMARY KEY, jid_row_id INTEGER, subject TEXT);
             CREATE TABLE message (_id INTEGER PRIMARY KEY, chat_row_id INTEGER, from_me INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE message_media (message_row_id INTEGER, file_path TEXT, file_size INTEGER);",
        )
        .unwrap();
        for (mid, jid, subject, path, size) in msgs {
            c.execute("INSERT OR IGNORE INTO jid (raw_string) VALUES (?1)", [jid]).unwrap();
            let jid_row: i64 = c.query_row("SELECT _id FROM jid WHERE raw_string = ?1", [jid], |r| r.get(0)).unwrap();
            c.execute("INSERT OR IGNORE INTO chat (_id, jid_row_id, subject) VALUES (?1, ?1, ?2)", params![jid_row, subject]).unwrap();
            c.execute("INSERT INTO message (_id, chat_row_id, from_me) VALUES (?1, ?2, ?3)", params![mid, jid_row, path.contains("/Sent/") as i64]).unwrap();
            c.execute("INSERT INTO message_media VALUES (?1, ?2, ?3)", params![mid, path, size]).unwrap();
        }
        p
    }

    fn no_contacts() -> HashMap<String, String> {
        HashMap::new()
    }

    #[test]
    fn matches_files_to_chats_merging_phones_and_naming_groups() {
        let dir = TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let (pixel, galaxy) = (source(&conn, "Pixel"), source(&conn, "Galaxy"));
        let (a, b, c, d) = (asset(&conn, 1, 1), asset(&conn, 2, 2), asset(&conn, 3, 3), asset(&conn, 4, 4));
        occ(&conn, a, pixel, &format!("{WA}/WhatsApp Images/IMG-20240101-WA0001.jpg"), 1001);
        occ(&conn, a, galaxy, &format!("/sdcard/WhatsApp/Media/WhatsApp Images/IMG-20240101-WA0001.jpg"), 1001); // legacy path, same photo
        occ(&conn, b, pixel, &format!("{WA}/WhatsApp Images/Sent/IMG-20240102-WA0002.jpg"), 1002);
        occ(&conn, c, pixel, &format!("{WA}/WhatsApp Images/IMG-20240103-WA0003.jpg"), 1003); // not in the backup yet
        occ(&conn, d, pixel, "/sdcard/DCIM/Camera/IMG_1.jpg", 1004); // not WhatsApp: never touched
        let db_file = msgstore(&dir, &[
            (1, "41791234567@s.whatsapp.net", None, "Media/WhatsApp Images/IMG-20240101-WA0001.jpg", 1001),
            (2, "120363041@g.us", Some("Hiking Tirol"), "Media/WhatsApp Images/Sent/IMG-20240102-WA0002.jpg", 1002),
        ]);
        let s = resolve_from_db(&mut conn, None, &db_file, &no_contacts()).unwrap();
        assert_eq!((s.matched, s.chats_created, s.still_unsorted), (3, 2, 1), "{s:?}");
        assert!(s.backup_modified.is_some());

        let o = overview(&conn).unwrap();
        let names: Vec<_> = o.chats.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"+41791234567") && names.contains(&"Hiking Tirol"), "{names:?}");
        let person = o.chats.iter().find(|c| c.name == "+41791234567").unwrap();
        assert_eq!((person.items, person.is_group), (1, false), "one photo on two phones counts once");
        assert_eq!(person.phones.len(), 2, "seen on both phones");
        assert_eq!((o.unsorted.items, o.whatsapp_items), (1, 3));
        // the Unsorted view is exactly the file the backup did not know
        let f = Filter { unsorted: true, ..Default::default() };
        let items = get_items(&conn, 0, 10, &f).unwrap();
        assert_eq!(items.iter().map(|i| i.id).collect::<Vec<_>>(), [c]);
        assert!(items[0].whatsapp && items[0].chat.is_none());
        let in_chat = get_items(&conn, 0, 10, &Filter { chat_id: Some(person.id), ..Default::default() }).unwrap();
        assert_eq!((in_chat.len(), in_chat[0].chat.as_deref()), (1, Some("+41791234567")));
    }

    #[test]
    fn forwarded_messages_are_recorded_when_the_backup_says_so_and_unknown_when_it_does_not() {
        let dir = TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let p = source(&conn, "Pixel");
        let (a, b) = (asset(&conn, 1, 1), asset(&conn, 2, 2));
        occ(&conn, a, p, &format!("{WA}/WhatsApp Images/a.jpg"), 1001);
        occ(&conn, b, p, &format!("{WA}/WhatsApp Images/b.jpg"), 1002);
        let db_file = msgstore(&dir, &[
            (1, "41791234567@s.whatsapp.net", None, "Media/WhatsApp Images/a.jpg", 1001),
            (2, "41791234567@s.whatsapp.net", None, "Media/WhatsApp Images/b.jpg", 1002),
        ]);
        let src = Connection::open(&db_file).unwrap();
        // no such column: unknown, not "not forwarded"
        let none: Option<i64> = conn.query_row("SELECT forwarded FROM occurrences LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(none, None);
        src.execute_batch("ALTER TABLE message ADD COLUMN forward_score INTEGER; UPDATE message SET forward_score = 4 WHERE _id = 1; UPDATE message SET forward_score = 0 WHERE _id = 2;").unwrap();
        drop(src);
        let s = resolve_from_db(&mut conn, None, &db_file, &no_contacts()).unwrap();
        assert_eq!((s.forward_column.as_deref(), s.forwarded), (Some("forward_score"), 1), "{s:?}");
        let f = |id: i64| -> Option<i64> { conn.query_row("SELECT forwarded FROM occurrences WHERE asset_id = ?1", [id], |r| r.get(0)).unwrap() };
        assert_eq!((f(a), f(b)), (Some(1), Some(0)));
    }

    #[test]
    fn contact_names_arrive_later_and_aliases_are_never_overwritten() {
        let dir = TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let p = source(&conn, "Pixel");
        let (a, b) = (asset(&conn, 1, 1), asset(&conn, 2, 2));
        occ(&conn, a, p, &format!("{WA}/WhatsApp Images/a.jpg"), 1001);
        let db_file = msgstore(&dir, &[(1, "41791234567@s.whatsapp.net", None, "Media/WhatsApp Images/a.jpg", 1001)]);
        resolve_from_db(&mut conn, None, &db_file, &no_contacts()).unwrap();
        let id = overview(&conn).unwrap().chats[0].id;
        // a contact name shows up on a later run
        let mut contacts = HashMap::new();
        contacts.insert("41791234567".to_string(), "Maya".to_string());
        resolve_from_db(&mut conn, None, &db_file, &contacts).unwrap();
        assert_eq!(overview(&conn).unwrap().chats[0].name, "Maya");
        set_alias(&conn, id, "Maya (sister)").unwrap();
        contacts.insert("41791234567".to_string(), "Maya K".to_string());
        resolve_from_db(&mut conn, None, &db_file, &contacts).unwrap();
        let c = &overview(&conn).unwrap().chats[0];
        assert_eq!((c.name.as_str(), c.alias.as_deref()), ("Maya (sister)", Some("Maya (sister)")));
        set_alias(&conn, id, "  ").unwrap();
        assert_eq!(overview(&conn).unwrap().chats[0].name, "Maya K", "clearing the alias falls back to the contact name");
        let _ = b;
    }

    #[test]
    fn fallback_by_name_and_size_and_ambiguity() {
        let dir = TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let p = source(&conn, "Pixel");
        let (a, b, c) = (asset(&conn, 1, 1), asset(&conn, 2, 2), asset(&conn, 3, 3));
        // folder layout differs from what the database says: found by file name and size
        occ(&conn, a, p, &format!("{WA}/Images/IMG-1.jpg"), 1001);
        // same name and size in two chats (forwarded): earliest message wins, and it is counted
        occ(&conn, b, p, &format!("{WA}/Images/IMG-2.jpg"), 1002);
        // same path in two chats (forwarded): earliest message wins, and it is counted
        occ(&conn, c, p, &format!("{WA}/WhatsApp Images/IMG-3.jpg"), 1003);
        let db_file = msgstore(&dir, &[
            (1, "1111@s.whatsapp.net", None, "Media/WhatsApp Images/IMG-1.jpg", 1001),
            (2, "2222@s.whatsapp.net", None, "Media/WhatsApp Images/A/IMG-2.jpg", 1002),
            (3, "3333@s.whatsapp.net", None, "Media/WhatsApp Images/B/IMG-2.jpg", 1002),
            (4, "4444@s.whatsapp.net", None, "Media/WhatsApp Images/IMG-3.jpg", 1003),
            (5, "5555@s.whatsapp.net", None, "Media/WhatsApp Images/IMG-3.jpg", 1003),
        ]);
        let s = resolve_from_db(&mut conn, None, &db_file, &no_contacts()).unwrap();
        assert_eq!((s.matched, s.matched_by_name, s.ambiguous, s.still_unsorted), (1, 2, 2, 0), "{s:?}");
        let chat_of = |asset: i64| -> Option<String> { conn.query_row("SELECT c.display_name FROM occurrences o JOIN chats c ON c.id = o.chat_id WHERE o.asset_id = ?1", [asset], |r| r.get(0)).ok() };
        assert_eq!(chat_of(a).as_deref(), Some("+1111"));
        assert_eq!(chat_of(b).as_deref(), Some("+2222"));
        assert_eq!(chat_of(c).as_deref(), Some("+4444"));
    }

    #[test]
    fn bad_databases_are_refused_clearly() {
        let dir = TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let junk = dir.path().join("x.db");
        std::fs::write(&junk, b"not sqlite").unwrap();
        assert!(resolve_from_db(&mut conn, None, &junk, &no_contacts()).is_err());
        let empty = dir.path().join("e.db");
        Connection::open(&empty).unwrap().execute_batch("CREATE TABLE other (x)").unwrap();
        let e = resolve_from_db(&mut conn, None, &empty, &no_contacts()).unwrap_err();
        assert!(e.to_string().contains("WhatsApp message database"), "{e}");
        assert!(resolve_from_db(&mut conn, None, &dir.path().join("missing.db"), &no_contacts()).is_err());
    }

    #[test]
    fn manual_assignment_survives_a_rerun_and_edits_behave() {
        let dir = TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let p = source(&conn, "Pixel");
        let (a, b, cam) = (asset(&conn, 1, 1), asset(&conn, 2, 2), asset(&conn, 3, 3));
        occ(&conn, a, p, &format!("{WA}/WhatsApp Images/a.jpg"), 1001);
        occ(&conn, b, p, &format!("{WA}/WhatsApp Images/b.jpg"), 1002);
        occ(&conn, cam, p, "/sdcard/DCIM/c.jpg", 1003);
        let family = create(&conn, "Family", true).unwrap();
        assert!(create(&conn, "  ", false).is_err());
        assert_eq!(assign(&mut conn, &[a, cam], family).unwrap(), 1, "a camera photo has no WhatsApp side to assign");
        // the backup puts a elsewhere; the user's choice stays
        let db_file = msgstore(&dir, &[(1, "1111@s.whatsapp.net", None, "Media/WhatsApp Images/a.jpg", 1001), (2, "1111@s.whatsapp.net", None, "Media/WhatsApp Images/b.jpg", 1002)]);
        let s = resolve_from_db(&mut conn, None, &db_file, &no_contacts()).unwrap();
        assert_eq!(s.matched, 1);
        let chat_of = |asset: i64| -> String { conn.query_row("SELECT c.display_name FROM occurrences o JOIN chats c ON c.id = o.chat_id WHERE o.asset_id = ?1", [asset], |r| r.get(0)).unwrap() };
        assert_eq!((chat_of(a).as_str(), chat_of(b).as_str()), ("Family", "+1111"));
        // unassign, merge, delete
        assert_eq!(unassign(&conn, &[a]).unwrap(), 1);
        assert_eq!(overview(&conn).unwrap().unsorted.items, 1);
        let person = overview(&conn).unwrap().chats.into_iter().find(|c| c.name == "+1111").unwrap().id;
        assign(&mut conn, &[a], family).unwrap();
        assert_eq!(merge(&mut conn, &[family, person]).unwrap(), family);
        assert_eq!(overview(&conn).unwrap().chats.len(), 1);
        assert_eq!(get_chat(&conn, family).unwrap().items, 2);
        // the merged-away number must not come back on the next match
        occ(&conn, asset(&conn, 9, 9), p, &format!("{WA}/WhatsApp Images/c.jpg"), 1009);
        let dir2 = TempDir::new().unwrap();
        let db2 = msgstore(&dir2, &[(1, "1111@s.whatsapp.net", None, "Media/WhatsApp Images/c.jpg", 1009)]);
        resolve_from_db(&mut conn, None, &db2, &no_contacts()).unwrap();
        assert_eq!(overview(&conn).unwrap().chats.len(), 1, "the old number maps to the merged chat");
        assert_eq!(get_chat(&conn, family).unwrap().items, 3);
        assert!(merge(&mut conn, &[family]).is_err());
        delete(&mut conn, family).unwrap();
        assert!(overview(&conn).unwrap().chats.is_empty());
        assert_eq!(overview(&conn).unwrap().unsorted.items, 3, "deleting a chat never deletes media");
        assert!(delete(&mut conn, family).is_err());
    }

    #[test]
    fn hide_whatsapp_keeps_originals_that_also_exist_elsewhere() {
        let conn = db::open_in_memory().unwrap();
        let p = source(&conn, "Pixel");
        let (only_wa, both, camera) = (asset(&conn, 1, 1), asset(&conn, 2, 2), asset(&conn, 3, 3));
        occ(&conn, only_wa, p, &format!("{WA}/WhatsApp Images/a.jpg"), 1);
        occ(&conn, both, p, &format!("{WA}/WhatsApp Images/b.jpg"), 2);
        occ(&conn, both, p, "/sdcard/DCIM/b.jpg", 2);
        occ(&conn, camera, p, "/sdcard/DCIM/c.jpg", 3);
        let shown: Vec<i64> = get_items(&conn, 0, 10, &Filter { hide_whatsapp: true, ..Default::default() }).unwrap().iter().map(|i| i.id).collect();
        assert!(!shown.contains(&only_wa) && shown.contains(&both) && shown.contains(&camera));
        let all = get_items(&conn, 0, 10, &Filter::default()).unwrap();
        assert_eq!(all.iter().filter(|i| i.whatsapp).count(), 2, "the badge shows on anything that has a WhatsApp copy");
    }

    #[test]
    fn direction_comes_from_the_message_and_falls_back_to_the_folder() {
        let dir = TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let src = source(&conn, "Pixel");
        let (sent, got, unknown) = (asset(&conn, 1, 1), asset(&conn, 2, 2), asset(&conn, 3, 3));
        occ(&conn, sent, src, &format!("{WA}/WhatsApp Images/Sent/IMG-20240101-WA0001.jpg"), 1001);
        occ(&conn, got, src, &format!("{WA}/WhatsApp Images/IMG-20240102-WA0002.jpg"), 1002);
        occ(&conn, unknown, src, &format!("{WA}/WhatsApp Images/IMG-20240103-WA0003.jpg"), 1003); // not in the backup
        let db_file = msgstore(&dir, &[
            (1, "41791234567@s.whatsapp.net", None, "Media/WhatsApp Images/Sent/IMG-20240101-WA0001.jpg", 1001),
            (2, "41791234567@s.whatsapp.net", None, "Media/WhatsApp Images/IMG-20240102-WA0002.jpg", 1002),
        ]);
        let dir_of = |conn: &Connection, id: i64| -> Option<i64> { conn.query_row("SELECT from_me FROM occurrences WHERE asset_id = ?1", [id], |r| r.get(0)).unwrap() };
        resolve_from_db(&mut conn, None, &db_file, &no_contacts()).unwrap();
        assert_eq!((dir_of(&conn, sent), dir_of(&conn, got)), (Some(1), Some(0)));
        // The backup wins over the folder: it says this one in the plain folder was sent.
        conn.execute("UPDATE occurrences SET from_me = 0, chat_id = NULL WHERE asset_id = ?1", [sent]).unwrap();
        resolve_from_db(&mut conn, None, &db_file, &no_contacts()).unwrap();
        assert_eq!(dir_of(&conn, sent), Some(1));
        assert!(dir_of(&conn, unknown).is_none() || dir_of(&conn, unknown) == Some(0));
    }

    #[test]
    fn direction_is_detected_at_import_and_filterable_per_phone() {
        use crate::query::{get_items, Filter, WaDir};
        assert_eq!(crate::whatsapp::sent_by_path("/p/WhatsApp Images/Sent/a.jpg"), Some(true));
        assert_eq!(crate::whatsapp::sent_by_path("/p/WhatsApp Images/Private/a.jpg"), Some(false));
        assert_eq!(crate::whatsapp::sent_by_path("/p/DCIM/Sent/a.jpg"), None);
        assert_eq!(crate::devices::guess_owner("Alex's Pixel 8").as_deref(), Some("Alex"));
        assert_eq!(crate::devices::guess_owner("Nora’s Galaxy").as_deref(), Some("Nora"));
        assert_eq!(crate::devices::guess_owner("Old phone"), None);

        let conn = db::open_in_memory().unwrap();
        let (pixel, galaxy) = (source(&conn, "Alex's Pixel"), source(&conn, "Family Galaxy"));
        crate::devices::set_owner(&conn, pixel, "Alex").unwrap();
        crate::devices::set_owner(&conn, galaxy, " Nora ").unwrap();
        // a: Alex sent it. b: Alex received it. c: Alex sent it, Nora received the same photo.
        let (a, b, c) = (asset(&conn, 1, 1), asset(&conn, 2, 2), asset(&conn, 3, 3));
        occ(&conn, a, pixel, "/p/WhatsApp Images/Sent/a.jpg", 1);
        occ(&conn, b, pixel, "/p/WhatsApp Images/b.jpg", 2);
        occ(&conn, c, pixel, "/p/WhatsApp Images/Sent/c.jpg", 3);
        occ(&conn, c, galaxy, "/q/WhatsApp Images/c.jpg", 3);
        conn.execute("UPDATE occurrences SET from_me = CASE WHEN source_path LIKE '%/Sent/%' THEN 1 ELSE 0 END", []).unwrap();
        let ids = |d: Option<&str>, p: Option<i64>| -> Vec<i64> {
            let mut v: Vec<i64> = get_items(&conn, 0, 100, &Filter { direction: d.map(Into::into), phone_id: p, ..Default::default() }).unwrap().into_iter().map(|i| i.id).collect();
            v.sort();
            v
        };
        assert_eq!(ids(Some("sent"), None), vec![a, c]);
        assert_eq!(ids(Some("received"), None), vec![b, c]);
        assert_eq!(ids(Some("received"), Some(galaxy)), vec![c], "received on Nora's phone");
        assert_eq!(ids(Some("sent"), Some(galaxy)), Vec::<i64>::new(), "Nora sent nothing, even though Alex sent c");
        assert_eq!(ids(None, Some(pixel)), vec![a, b, c]);
        let item = get_items(&conn, 0, 100, &Filter::default()).unwrap().into_iter().find(|i| i.id == c).unwrap();
        let mut got = item.wa_dirs.clone();
        got.sort_by(|x, y| x.direction.cmp(&y.direction));
        assert_eq!(got, vec![WaDir { direction: "received".into(), owner: Some("Nora".into()) }, WaDir { direction: "sent".into(), owner: Some("Alex".into()) }]);
    }

    #[test]
    fn hidden_chat_items_stay_out_of_lists_but_show_in_the_chat() {
        let conn = db::open_in_memory().unwrap();
        let src = source(&conn, "P");
        let (a, b) = (asset(&conn, 1, 1), asset(&conn, 2, 2));
        occ(&conn, a, src, "/x/a.jpg", 1);
        occ(&conn, b, src, "/x/b.jpg", 1);
        let chat = create(&conn, "Family", false).unwrap();
        conn.execute("UPDATE occurrences SET chat_id = ?1 WHERE asset_id = ?2", params![chat, b]).unwrap();
        set_hidden(&conn, chat, true).unwrap();
        let ids = |f: Filter| get_items(&conn, 0, 100, &f).unwrap().into_iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(Filter::default()), vec![a], "not in the library");
        assert_eq!(ids(Filter { chat_id: Some(chat), ..Default::default() }), vec![b], "still in the chat");
        assert!(ids(Filter { only_ids: vec![b], ..Default::default() }).is_empty(), "not in search results");
        assert!(overview(&conn).unwrap().chats[0].hidden);
        // other surfaces leave it out too
        conn.execute("UPDATE assets SET lat = 47.0, lon = 11.0, has_thumb = 1", []).unwrap();
        assert_eq!(crate::query::map_clusters(&conn, 0.1).unwrap().iter().map(|c| c.count).sum::<i64>(), 1);
        assert_eq!(crate::query::count_items(&conn).unwrap(), 1);
        set_hidden(&conn, chat, false).unwrap();
        assert_eq!(ids(Filter::default()).len(), 2);
    }
}
