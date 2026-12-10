//! PIN-protected chats. A protected chat's items are left out of every list, search and the calendar; they only appear
//! inside that chat, and only after the PIN was entered. This is a privacy screen for a shared computer, not encryption:
//! the files and the database are not encrypted.

use anyhow::{bail, Result};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::db::{get_setting, set_setting};

const KEY: &str = "chats.pin";
/// Unlocked until the app closes or the user locks again. One flag for the whole app (web clients share it).
static UNLOCKED: AtomicBool = AtomicBool::new(false);

pub fn is_unlocked() -> bool { UNLOCKED.load(Ordering::Relaxed) }
pub fn lock() { UNLOCKED.store(false, Ordering::Relaxed) }

/// SQL condition: the asset (named by its table alias or name) is in no protected chat.
pub fn hide(asset: &str) -> String {
    format!("NOT EXISTS (SELECT 1 FROM occurrences po JOIN chats pc ON pc.id = po.chat_id WHERE po.asset_id = {asset}.id AND pc.protected = 1)")
}

/// SQL condition for a listing of one chat: a protected chat shows nothing while locked.
pub fn chat_visible(chat_id: i64) -> String {
    if is_unlocked() { "1".into() } else { format!("NOT EXISTS (SELECT 1 FROM chats WHERE id = {chat_id} AND protected = 1)") }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinStatus {
    pub set: bool,
    pub unlocked: bool,
    pub protected_chats: i64,
}

pub fn status(conn: &Connection) -> Result<PinStatus> {
    Ok(PinStatus {
        set: get_setting(conn, KEY)?.is_some(),
        unlocked: is_unlocked(),
        protected_chats: conn.query_row("SELECT count(*) FROM chats WHERE protected = 1", [], |r| r.get(0))?,
    })
}

fn digest(salt: &str, pin: &str) -> String { blake3::hash(format!("{salt}:{pin}").as_bytes()).to_hex().to_string() }

fn check(conn: &Connection, pin: &str) -> Result<bool> {
    let Some(stored) = get_setting(conn, KEY)? else { return Ok(false) };
    let Some((salt, hash)) = stored.split_once(':') else { return Ok(false) };
    Ok(digest(salt, pin) == hash)
}

fn valid(pin: &str) -> Result<()> {
    if pin.chars().count() < 4 || pin.chars().count() > 32 { bail!("The PIN needs 4 to 32 characters."); }
    Ok(())
}

/// Set the PIN, or change it (then the current one is needed).
pub fn set_pin(conn: &Connection, new: &str, current: Option<&str>) -> Result<()> {
    valid(new)?;
    if get_setting(conn, KEY)?.is_some() && !check(conn, current.unwrap_or(""))? { bail!("The current PIN is not right."); }
    let salt = blake3::hash(format!("{:?}{:p}", std::time::SystemTime::now(), &conn).as_bytes()).to_hex()[..16].to_string();
    set_setting(conn, KEY, &format!("{salt}:{}", digest(&salt, new)))
}

/// Remove the PIN. Chats stop being protected, since nobody could open them any more.
pub fn clear_pin(conn: &Connection, current: &str) -> Result<()> {
    if !check(conn, current)? { bail!("That PIN is not right."); }
    conn.execute("UPDATE chats SET protected = 0", [])?;
    conn.execute("DELETE FROM settings WHERE key = ?1", [KEY])?;
    lock();
    Ok(())
}

pub fn unlock(conn: &Connection, pin: &str) -> Result<()> {
    if check(conn, pin)? { UNLOCKED.store(true, Ordering::Relaxed); return Ok(()); }
    std::thread::sleep(std::time::Duration::from_millis(800)); // slow down guessing
    bail!("That PIN is not right.")
}

/// Protecting needs a PIN to exist; removing protection needs the chat to be unlocked.
pub fn set_protected(conn: &Connection, chat_id: i64, on: bool) -> Result<()> {
    if on && get_setting(conn, KEY)?.is_none() { bail!("Set a PIN in Settings first."); }
    if !on && !is_unlocked() { bail!("Enter the PIN to remove the protection."); }
    let n = conn.execute("UPDATE chats SET protected = ?2 WHERE id = ?1", params![chat_id, on as i64])?;
    if n == 0 { bail!("Chat not found."); }
    if on { lock(); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_protects_and_hides() {
        let conn = crate::db::open_in_memory().unwrap();
        assert!(set_protected(&conn, 1, true).is_err(), "needs a PIN first");
        assert!(set_pin(&conn, "12", None).is_err());
        set_pin(&conn, "1234", None).unwrap();
        assert!(set_pin(&conn, "5678", Some("0000")).is_err());
        set_pin(&conn, "5678", Some("1234")).unwrap();
        conn.execute("INSERT INTO chats (id, display_name, is_group) VALUES (1, 'Secret', 0)", []).unwrap();
        set_protected(&conn, 1, true).unwrap();
        assert!(unlock(&conn, "1234").is_err());
        unlock(&conn, "5678").unwrap();
        assert!(is_unlocked());
        lock();
        assert!(set_protected(&conn, 1, false).is_err(), "locked");
        assert_eq!(status(&conn).unwrap().protected_chats, 1);
        assert!(clear_pin(&conn, "x").is_err());
        clear_pin(&conn, "5678").unwrap();
        assert_eq!(status(&conn).unwrap().protected_chats, 0);
    }
}
