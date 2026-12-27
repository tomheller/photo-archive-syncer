//! WhatsApp chat attribution (plan 4.2). Media files do not say which chat they belong to; WhatsApp's message
//! database does. This module reads a *decrypted* `msgstore.db` and attaches each synced file to its chat.
//!
//! Decrypting the phone's encrypted backup (`msgstore.db.crypt15`) with the key from 1Password is not built yet, see
//! docs/FOLLOW_UP_PLAN.md. Until then the database can be decrypted with the open-source `wa-crypt-tools` and picked by hand.

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Same rule as migration 0004, applied to files as they are imported.
pub fn is_whatsapp_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    // Also folders copied off a phone by hand: "WhatsApp Images", "WhatsApp Video Alex", ...
    p.contains("/whatsapp/media/") || p.contains("/whatsapp business/media/") || p.contains("com.whatsapp") || p.split('/').any(|c| c.starts_with("whatsapp images") || c.starts_with("whatsapp video") || c.starts_with("whatsapp animated gifs"))
}

/// WhatsApp keeps files you sent in a `Sent` subfolder. `None` when the file is not a WhatsApp one.
pub fn sent_by_path(path: &str) -> Option<bool> {
    is_whatsapp_path(path).then(|| path.split('/').any(|c| c.eq_ignore_ascii_case("sent")))
}

/// The part WhatsApp's database uses: the path below the `Media/` folder, e.g. `WhatsApp Images/Sent/IMG-1.jpg`.
pub fn media_key(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let i = lower.rfind("/media/")?;
    Some(path[i + "/media/".len()..].to_string())
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Digits only, international form: "+41 79 123 45 67", "0041791234567" and "41791234567" are the same number.
pub fn normalize_number(s: &str) -> String {
    let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    d.strip_prefix("00").map(String::from).unwrap_or(d)
}

pub struct JidKey {
    /// What identifies the chat across phones.
    pub key: String,
    pub is_group: bool,
    /// For individuals: the phone number's digits.
    pub number: Option<String>,
}

/// `41791234567@s.whatsapp.net`, `41791234567:12@s.whatsapp.net` (a linked device), `1203630@g.us`. Status and broadcast are not chats.
pub fn jid_key(raw: &str) -> Option<JidKey> {
    let (user, server) = raw.split_once('@')?;
    match server {
        "g.us" => Some(JidKey { key: raw.to_string(), is_group: true, number: None }),
        "s.whatsapp.net" | "c.us" => {
            let digits = normalize_number(user.split(':').next()?);
            (!digits.is_empty()).then(|| JidKey { key: format!("{digits}@s.whatsapp.net"), is_group: false, number: Some(digits) })
        }
        "lid" => Some(JidKey { key: raw.split(':').next().map(|u| format!("{u}@lid")).unwrap_or_else(|| raw.to_string()), is_group: false, number: None }),
        _ => None,
    }
}

/// Contacts from `adb shell content query --uri content://com.android.contacts/data/phones --projection display_name:data1`.
/// Rows look like `Row: 0 display_name=Maya, data1=+41 79 123 45 67`. Returns normalised number → name.
pub fn parse_contacts(output: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in output.lines() {
        let Some(rest) = line.split_once("display_name=").map(|x| x.1) else { continue };
        let Some((name, number)) = rest.rsplit_once(", data1=") else { continue };
        let n = normalize_number(number);
        if !n.is_empty() && !name.trim().is_empty() && name != "NULL" {
            out.entry(n).or_insert_with(|| name.trim().to_string());
        }
    }
    out
}

fn unquote_printable(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'=').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(c) => { out.push(c); i += 3; }
            None => { out.push(b[i]); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// vCard text escapes: `\,` `\;` `\\` stand for the character itself, `\n` for a line break.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() { Some('n' | 'N') => out.push(' '), Some(x) => out.push(x), None => {} },
            c => out.push(c),
        }
    }
    out
}

/// Contacts from a `.vcf` export. The name is FN, else the structured name, else the organisation.
pub fn parse_vcf(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let (mut fn_, mut n, mut org, mut tels): (String, String, String, Vec<String>) = Default::default();
    // Lines can be folded: a line starting with a space continues the previous one.
    let unfolded = text.replace("\r\n", "\n").replace("\n ", "");
    let mut lines = unfolded.lines();
    while let Some(line) = lines.next() {
        let (key, raw) = match line.split_once(':') { Some(x) => x, None => continue };
        // "item1.TEL" (Google and Apple exports) is a TEL that belongs to a group.
        let name = key.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").to_ascii_uppercase();
        let mut val = raw.to_string();
        if key.to_ascii_uppercase().contains("QUOTED-PRINTABLE") {
            // vCard 2.1 from Android phones: "=C3=BC" is ü, and a line ending in "=" goes on in the next one.
            while val.ends_with('=') {
                val.pop();
                match lines.next() { Some(l) => val.push_str(l), None => break }
            }
            val = unquote_printable(&val);
        }
        match name.as_str() {
            "BEGIN" => { fn_.clear(); n.clear(); org.clear(); tels.clear(); }
            "FN" => fn_ = unescape(val.trim()),
            "N" => n = val.split(';').map(|p| unescape(p.trim())).filter(|p| !p.is_empty()).rev().collect::<Vec<_>>().join(" "),
            "ORG" => org = unescape(val.split(';').next().unwrap_or("").trim()),
            "TEL" => tels.push(val.clone()),
            "END" => {
                let label = [&fn_, &n, &org].into_iter().find(|s| !s.is_empty()).cloned();
                if let Some(label) = label {
                    for t in tels.drain(..) {
                        let d = normalize_number(&t);
                        if d.len() >= 6 { out.entry(d).or_insert_with(|| label.clone()); }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn display_number(digits: &str) -> String {
    format!("+{digits}")
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResolveSummary {
    /// Files attached to a chat by their path, and by file name plus size when the path did not match.
    pub matched: usize,
    pub matched_by_name: usize,
    /// Files found in more than one chat (forwarded copies share a path); the earliest message won.
    pub ambiguous: usize,
    /// WhatsApp files still without a chat after this run: newer than the backup, or not in it.
    pub still_unsorted: usize,
    pub chats_created: usize,
    /// Which message column told us about forwarding (none: this backup does not say), and how many matched files were forwarded.
    pub forward_column: Option<String>,
    pub forwarded: usize,
    /// Tables or indexes in the backup with "forward" in their name, listed only when no known column was found.
    pub forward_hint: Vec<String>,
    /// When the database file was last written, i.e. how old the backup is.
    pub backup_modified: Option<i64>,
}

struct Row {
    file_path: String,
    size: Option<i64>,
    jid: String,
    subject: Option<String>,
    from_me: bool,
    forwarded: Option<bool>,
}

/// WhatsApp has called this column different things over the years; use the first one the backup has.
const FORWARD_COLUMNS: [&str; 3] = ["forwarded", "forward_score", "is_forwarded"];

/// The messages with media, and the name of the column that said which were forwarded (none if the backup has none).
fn read_messages(db: &Path) -> Result<(Vec<Row>, Option<&'static str>, Vec<String>)> {
    let src = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).with_context(|| format!("cannot open {}", db.display()))?;
    let cols: Vec<String> = src.prepare("PRAGMA table_info(message)").and_then(|mut s| s.query_map([], |r| r.get::<_, String>(1))?.collect()).unwrap_or_default();
    let fwd = FORWARD_COLUMNS.iter().copied().find(|c| cols.iter().any(|x| x == c));
    // Anything else in the backup that mentions forwarding, so an unknown layout can be told apart from "none".
    let hint: Vec<String> = if fwd.is_some() { vec![] } else {
        src.prepare("SELECT name FROM sqlite_master WHERE name LIKE '%forward%'").and_then(|mut s| s.query_map([], |r| r.get::<_, String>(0))?.collect()).unwrap_or_default()
    };
    let fwd_sql = fwd.map(|c| format!("COALESCE(m.{c}, 0) > 0")).unwrap_or_else(|| "NULL".into());
    let mut stmt = src
        .prepare(&format!(
            "SELECT mm.file_path, mm.file_size, j.raw_string, c.subject, m.from_me, {fwd_sql}
             FROM message_media mm
             JOIN message m ON m._id = mm.message_row_id
             JOIN chat c ON c._id = m.chat_row_id
             JOIN jid j ON j._id = c.jid_row_id
             WHERE mm.file_path IS NOT NULL AND mm.file_path <> ''
             ORDER BY m._id"
        ))
        .map_err(|_| anyhow::anyhow!("This does not look like a WhatsApp message database, or it is in an older format that is not supported yet."))?;
    let rows = stmt.query_map([], |r| Ok(Row { file_path: r.get(0)?, size: r.get(1).ok(), jid: r.get(2)?, subject: r.get(3)?, from_me: r.get::<_, i64>(4)? != 0, forwarded: r.get::<_, Option<i64>>(5)?.map(|v| v != 0) }))?;
    Ok((rows.collect::<rusqlite::Result<_>>()?, fwd, hint))
}

/// Find or create the chat for a WhatsApp id, keeping names current: a group's subject, a contact's name once known.
/// A name the user set themselves (the alias) is never touched.
pub fn chat_for(conn: &Connection, raw_jid: &str, subject: Option<&str>, contacts: &HashMap<String, String>, created: &mut usize) -> Result<Option<i64>> {
    let Some(k) = jid_key(raw_jid) else { return Ok(None) };
    let existing: Option<(i64, String)> = conn.query_row("SELECT id, display_name FROM chats WHERE jid = ?1", [&k.key], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    if existing.is_none() {
        // A chat that was merged into another one: use that one, but it keeps its own name.
        let merged: Option<i64> = conn.query_row("SELECT chat_id FROM chat_jid_alias WHERE jid = ?1", [&k.key], |r| r.get(0)).optional()?;
        if merged.is_some() {
            return Ok(merged);
        }
    }
    let wanted = if k.is_group {
        subject.filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string())
    } else {
        k.number.as_ref().and_then(|n| contacts.get(n)).cloned()
    };
    match existing {
        Some((id, name)) => {
            if let Some(w) = wanted.filter(|w| *w != name) {
                conn.execute("UPDATE chats SET display_name = ?2 WHERE id = ?1", params![id, w])?;
            }
            Ok(Some(id))
        }
        None => {
            let name = wanted.unwrap_or_else(|| k.number.as_deref().map(display_number).unwrap_or_else(|| if k.is_group { "Group".into() } else { "Unknown contact".into() }));
            conn.execute("INSERT INTO chats (jid, display_name, is_group) VALUES (?1, ?2, ?3)", params![k.key, name, k.is_group as i64])?;
            *created += 1;
            Ok(Some(conn.last_insert_rowid()))
        }
    }
}

/// Attach WhatsApp files to their chats using a decrypted `msgstore.db`. `source_id` limits it to one phone (the database
/// belongs to one WhatsApp account). Only files with no chat yet are touched, so manual assignments survive a re-run.
pub fn resolve_from_db(conn: &mut Connection, source_id: Option<i64>, msgstore: &Path, contacts: &HashMap<String, String>) -> Result<ResolveSummary> {
    let (rows, fwd_column, fwd_hint) = read_messages(msgstore)?;
    if rows.is_empty() {
        bail!("That database has no media messages in it.");
    }
    let mut sum = ResolveSummary { backup_modified: std::fs::metadata(msgstore).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64), ..Default::default() };
    sum.forward_column = fwd_column.map(String::from);
    sum.forward_hint = fwd_hint;

    // path (lower-cased) → chats that sent or received it, earliest message first; file name → the same with sizes
    let mut by_path: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        let rel = r.file_path.strip_prefix("Media/").unwrap_or(&r.file_path);
        by_path.entry(rel.to_ascii_lowercase()).or_default().push(i);
        by_name.entry(file_name(rel).to_ascii_lowercase()).or_default().push(i);
    }

    let tx = conn.transaction()?;
    let todo: Vec<(i64, String, i64)> = {
        let mut stmt = tx.prepare("SELECT id, source_path, source_size FROM occurrences WHERE wa = 1 AND chat_id IS NULL AND (?1 IS NULL OR source_id = ?1)")?;
        let r = stmt.query_map([source_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        r.collect::<rusqlite::Result<_>>()?
    };
    let mut chat_ids: HashMap<String, Option<i64>> = HashMap::new();
    for (occ, path, size) in todo {
        let key = media_key(&path);
        let mut hit: Option<Vec<usize>> = key.as_ref().and_then(|k| by_path.get(&k.to_ascii_lowercase()).cloned());
        let mut by_filename = false;
        if hit.is_none() {
            // The folder layout differs between WhatsApp versions (and hand-copied folders have none): fall back to file name + size.
            // A file forwarded to several chats shares both, so more than one chat can match; the earliest message wins, as for paths.
            let cands: Vec<usize> = by_name.get(&file_name(&path).to_ascii_lowercase()).map(|v| v.iter().copied().filter(|&i| rows[i].size == Some(size)).collect()).unwrap_or_default();
            if !cands.is_empty() {
                hit = Some(cands);
                by_filename = true;
            }
        }
        let Some(hit) = hit else { continue };
        let first = &rows[hit[0]];
        if hit.iter().any(|&i| jid_key(&rows[i].jid).map(|k| k.key) != jid_key(&first.jid).map(|k| k.key)) {
            sum.ambiguous += 1;
        }
        let chat = match chat_ids.get(&first.jid) {
            Some(c) => *c,
            None => {
                let c = chat_for(&tx, &first.jid, first.subject.as_deref(), contacts, &mut sum.chats_created)?;
                chat_ids.insert(first.jid.clone(), c);
                c
            }
        };
        if let Some(c) = chat {
            // The message knows better than the folder who sent it.
            // Forwarded if any message that carried this file was.
            let fwd = hit.iter().filter_map(|&i| rows[i].forwarded).reduce(|a, b| a || b);
            tx.execute("UPDATE occurrences SET chat_id = ?2, from_me = ?3, forwarded = ?4 WHERE id = ?1", params![occ, c, first.from_me as i64, fwd.map(|f| f as i64)])?;
            if fwd == Some(true) { sum.forwarded += 1; }
            if by_filename { sum.matched_by_name += 1 } else { sum.matched += 1 }
        }
    }
    // Names can improve without any new file: refresh every chat this database mentions.
    // Only chats the library already has: one with no files here (or that the user deleted) is not created for its name alone.
    let have: std::collections::HashSet<String> = tx.prepare("SELECT jid FROM chats WHERE jid IS NOT NULL")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut done = std::collections::HashSet::new();
    for r in &rows {
        if jid_key(&r.jid).is_some_and(|k| have.contains(&k.key) && done.insert(k.key)) {
            let _ = chat_for(&tx, &r.jid, r.subject.as_deref(), contacts, &mut 0)?;
        }
    }
    sum.still_unsorted = tx.query_row("SELECT count(*) FROM occurrences WHERE wa = 1 AND chat_id IS NULL AND (?1 IS NULL OR source_id = ?1)", [source_id], |r| r.get::<_, i64>(0))? as usize;
    // Kept so a backup layout we do not know yet can be diagnosed afterwards without the key.
    let info = format!("column={:?} forwarded={} hint={:?}", sum.forward_column, sum.forwarded, sum.forward_hint);
    tx.execute("INSERT INTO settings (key, value) VALUES ('wa_forward_info', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [info])?;
    tx.commit()?;
    Ok(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_and_number_helpers() {
        assert!(is_whatsapp_path("/sdcard/Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/IMG-1.jpg"));
        assert!(is_whatsapp_path("/sdcard/WhatsApp/Media/WhatsApp Video/VID-1.mp4"));
        assert!(!is_whatsapp_path("/sdcard/DCIM/Camera/IMG_1.jpg") && !is_whatsapp_path("/home/me/Pictures/whatsapp-export/a.jpg"));
        assert_eq!(media_key("/sdcard/Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/Sent/IMG-1.jpg").as_deref(), Some("WhatsApp Images/Sent/IMG-1.jpg"));
        assert_eq!(media_key("/x/y.jpg"), None);
        assert_eq!(normalize_number("+41 79 123 45 67"), "41791234567");
        assert_eq!(normalize_number("0041791234567"), "41791234567");
        let k = jid_key("41791234567:12@s.whatsapp.net").unwrap();
        assert_eq!((k.key.as_str(), k.is_group, k.number.as_deref()), ("41791234567@s.whatsapp.net", false, Some("41791234567")));
        assert!(jid_key("120363041@g.us").unwrap().is_group);
        assert!(jid_key("status@broadcast").is_none() && jid_key("nonsense").is_none());
    }

    #[test]
    fn contacts_output_is_parsed() {
        let out = "Row: 0 display_name=Maya, data1=+41 79 123 45 67\nRow: 1 display_name=Smith, John, data1=0041 79 555 00 11\nRow: 2 display_name=NULL, data1=123\nRow: 3 display_name=Mum, data1=\nnoise";
        let c = parse_contacts(out);
        assert_eq!(c.get("41791234567").map(String::as_str), Some("Maya"));
        assert_eq!(c.get("41795550011").map(String::as_str), Some("Smith, John"), "commas in a name survive");
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn vcf_names_fall_back_to_organisation() {
        let v = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Maya Keller\r\nTEL;TYPE=CELL:+41 79 555 00 11\r\nEND:VCARD\r\nBEGIN:VCARD\r\nTEL;TYPE=MAIN:01 4064343\r\nORG:Poison Centre;\r\nEND:VCARD\r\nBEGIN:VCARD\r\nN:Keller;Anna;;;\r\nTEL:0041795550022\r\nEND:VCARD\r\n";
        let m = parse_vcf(v);
        assert_eq!(m.get("41795550011").map(String::as_str), Some("Maya Keller"));
        assert_eq!(m.get("014064343").map(String::as_str), Some("Poison Centre"));
        assert_eq!(m.get("41795550022").map(String::as_str), Some("Anna Keller"));
    }

    #[test]
    fn hand_copied_whatsapp_folders_count() {
        assert!(is_whatsapp_path("/home/x/WhatsApp Images Alex/Sent/a.jpg"));
        assert!(is_whatsapp_path("/home/x/WhatsApp Video/b.mp4"));
        assert!(!is_whatsapp_path("/home/x/Pictures/holiday/a.jpg"));
    }

    /// Real data: PAS_TEST_DIR = a folder holding `src/WhatsApp Images Alex`, `src/WhatsApp Video Alex` and `whatsapp/{msgstore.db.crypt15|mgstore.db,contacts.vcf}`.
    /// With PAS_TEST_KEY set the encrypted backup is used, otherwise the plain database. Prints how many files found a chat.
    #[test]
    #[ignore]
    fn real_library_attribution() {
        use std::sync::atomic::AtomicBool;
        let Ok(dir) = std::env::var("PAS_TEST_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let (lib, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut conn = crate::db::open(&lib.path().join("library.db")).unwrap();
        for f in ["src/WhatsApp Images Alex", "src/WhatsApp Video Alex"] {
            crate::ingest::import_folder(&mut conn, lib.path(), &dir.join(f), &AtomicBool::new(false), &mut |_| {}).unwrap();
        }
        let total: i64 = conn.query_row("SELECT count(*) FROM occurrences WHERE wa = 1", [], |r| r.get(0)).unwrap();
        let db = match std::env::var("PAS_TEST_KEY") {
            Ok(k) => { let o = work.path().join("m.db"); crate::crypt15::decrypt_file(&dir.join("whatsapp/msgstore.db.crypt15"), &k, &o).unwrap(); o }
            Err(_) => dir.join("whatsapp/mgstore.db"),
        };
        let contacts = parse_vcf(&std::fs::read_to_string(dir.join("whatsapp/contacts.vcf")).unwrap_or_default());
        let sum = resolve_from_db(&mut conn, None, &db, &contacts).unwrap();
        println!("WhatsApp occurrences: {total}\nsummary: {sum:?}");
        let named: i64 = conn.query_row("SELECT count(*) FROM chats WHERE display_name NOT LIKE '+%'", [], |r| r.get(0)).unwrap();
        let chats: i64 = conn.query_row("SELECT count(*) FROM chats", [], |r| r.get(0)).unwrap();
        let dir_count = |v: &str| -> i64 { conn.query_row(&format!("SELECT count(*) FROM occurrences WHERE wa = 1 AND from_me {v}"), [], |r| r.get(0)).unwrap() };
        println!("direction: sent {} / received {} / unknown {}", dir_count("= 1"), dir_count("= 0"), dir_count("IS NULL"));
        println!("WhatsApp occurrences: {total}\nsummary: {sum:?}\nchats: {chats} ({named} with a contact name)\nattributed: {:.1}%", 100.0 * (sum.matched + sum.matched_by_name) as f64 / total.max(1) as f64);
    }

    /// The whole pipeline on real data, without the UI. PAS_TEST_DIR as above; PAS_TEST_ZIPS = how many Takeout zips to import (default 2);
    /// PAS_TEST_KEY = decrypt the backup instead of reading the plain database. Run with `--release`; prints a report.
    #[test]
    #[ignore]
    fn full_pipeline_on_real_data() {
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;
        let Ok(dir) = std::env::var("PAS_TEST_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let zips: usize = std::env::var("PAS_TEST_ZIPS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        let (lib, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut conn = crate::db::open(&lib.path().join("library.db")).unwrap();
        let cancel = AtomicBool::new(false);
        let t = Instant::now();
        let mut lap = |what: &str, t: &mut Instant| { println!("[{:>7.1}s] {what}", t.elapsed().as_secs_f64()); *t = Instant::now(); };
        let mut t = t;

        for f in ["src/WhatsApp Images Alex", "src/WhatsApp Video Alex"] {
            let s = crate::ingest::import_folder(&mut conn, lib.path(), &dir.join(f), &cancel, &mut |_| {}).unwrap();
            println!("import {f}: {s:?}");
        }
        lap("WhatsApp folders imported", &mut t);

        // Takeout: the first N zips, sorted by name, one export at a time as the app's inbox would.
        let mut all: Vec<_> = std::fs::read_dir(dir.join("src")).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "zip")).collect();
        all.sort();
        let mut chosen: Vec<std::path::PathBuf> = vec![];
        for prefix in all.iter().filter_map(|p| p.file_name()?.to_str().map(|n| n[..n.len().min(24)].to_string())).collect::<std::collections::BTreeSet<_>>() {
            chosen.extend(all.iter().filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(&prefix)).take(zips.div_ceil(2)).cloned());
        }
        chosen.truncate(zips);
        let archives: Vec<Box<dyn crate::takeout::Archive>> = chosen.iter().map(|p| Box::new(crate::takeout::ZipSource::open(p).unwrap()) as Box<dyn crate::takeout::Archive>).collect();
        println!("takeout zips: {:?}", chosen.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>());
        let ts = crate::takeout::import(&mut conn, lib.path(), &archives, &cancel, &mut |_| {}).unwrap();
        println!("takeout: {ts:?}");
        lap("Takeout imported", &mut t);

        let count = |conn: &Connection, sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        println!("assets {} | with thumbs {} | favorites {} | with GPS {} | undated(no taken_at) {}",
            count(&conn, "SELECT count(*) FROM assets"), count(&conn, "SELECT count(*) FROM assets WHERE has_thumb = 1"), count(&conn, "SELECT count(*) FROM assets WHERE is_favorite = 1"),
            count(&conn, "SELECT count(*) FROM assets WHERE lat IS NOT NULL"), count(&conn, "SELECT count(*) FROM assets WHERE taken_at_utc IS NULL OR taken_at_utc = 0"));

        let d = crate::dedupe::scan(&mut conn, lib.path(), "normal", &cancel, &mut |_, _| {}).unwrap();
        println!("dedupe: {d:?}");
        lap("duplicates scanned", &mut t);
        let tr = crate::geo::detect(&mut conn).unwrap();
        println!("trips: {tr:?}");
        lap("trips detected", &mut t);

        let db = match std::env::var("PAS_TEST_KEY") {
            Ok(k) => { let o = work.path().join("m.db"); crate::crypt15::decrypt_file(&dir.join("whatsapp/msgstore.db.crypt15"), &k, &o).unwrap(); println!("(used the encrypted backup)"); o }
            Err(_) => dir.join("whatsapp/mgstore.db"),
        };
        let contacts = parse_vcf(&std::fs::read_to_string(dir.join("whatsapp/contacts.vcf")).unwrap_or_default());
        let r = resolve_from_db(&mut conn, None, &db, &contacts).unwrap();
        println!("chats: {r:?}");
        lap("chats matched", &mut t);

        // The library on disk: originals filed by month, nothing left half-copied.
        let size = |p: &std::path::Path| -> u64 { walkdir::WalkDir::new(p).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).map(|e| e.metadata().map(|m| m.len()).unwrap_or(0)).sum() };
        let n_orig = walkdir::WalkDir::new(lib.path().join("originals")).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()).count();
        println!("library: originals {} files, {:.2} GB; thumbs {:.2} GB; leftover staging files: {}", n_orig, size(&lib.path().join("originals")) as f64 / 1e9, size(&lib.path().join("thumbs")) as f64 / 1e9,
            std::fs::read_dir(lib.path().join(".staging")).map(|d| d.count()).unwrap_or(0));
        assert_eq!(n_orig as i64, count(&conn, "SELECT count(*) FROM assets"), "every asset has exactly one file in originals");
    }

    #[test]
    fn vcf_from_google_apple_and_old_android() {
        let c = parse_vcf("BEGIN:VCARD\r\nFN:Meier\\, Anna\r\nitem1.TEL;TYPE=CELL:+41 79 111 11 11\r\nitem1.X-ABLabel:Mobil\r\nEND:VCARD\r\n\
            BEGIN:VCARD\r\nVERSION:2.1\r\nFN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:J=C3=BCrgen=20=\r\nM=C3=BCller\r\nTEL;CELL:0041792222222\r\nEND:VCARD\r\n");
        assert_eq!(c.get("41791111111").map(String::as_str), Some("Meier, Anna"));
        assert_eq!(c.get("41792222222").map(String::as_str), Some("Jürgen Müller"));
    }

    #[test]
    fn a_merged_chat_keeps_its_name() {
        let mut conn = crate::db::open_in_memory().unwrap();
        let contacts = HashMap::from([("41791111111".to_string(), "Maya".to_string()), ("41792222222".to_string(), "Maya (work)".to_string())]);
        let mut n = 0;
        let a = chat_for(&conn, "41791111111@s.whatsapp.net", None, &contacts, &mut n).unwrap().unwrap();
        let b = chat_for(&conn, "41792222222@s.whatsapp.net", None, &contacts, &mut n).unwrap().unwrap();
        crate::chats::merge(&mut conn, &[a, b]).unwrap();
        assert_eq!(chat_for(&conn, "41792222222@s.whatsapp.net", None, &contacts, &mut n).unwrap(), Some(a));
        assert_eq!((conn.query_row("SELECT display_name FROM chats", [], |r| r.get::<_, String>(0)).unwrap().as_str(), n), ("Maya", 2));
    }
}
