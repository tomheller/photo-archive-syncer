//! SQLite access: connection setup and forward-only migrations keyed on `PRAGMA user_version`.

use anyhow::Result;
use rusqlite::Connection;
use std::path::Path;

const MIGRATIONS: &[&str] = &[include_str!("../migrations/0001_init.sql"), include_str!("../migrations/0002_dedupe.sql"), include_str!("../migrations/0003_trips.sql"), include_str!("../migrations/0004_chats.sql"), include_str!("../migrations/0005_wa_folders.sql"), include_str!("../migrations/0006_direction.sql"), include_str!("../migrations/0007_owner.sql"), include_str!("../migrations/0008_faces.sql"), include_str!("../migrations/0009_person_cover.sql"), include_str!("../migrations/0010_media_class.sql"), include_str!("../migrations/0011_forwarded.sql"), include_str!("../migrations/0012_luma.sql"), include_str!("../migrations/0013_places.sql"), include_str!("../migrations/0014_albums.sql"), include_str!("../migrations/0015_tags.sql"), include_str!("../migrations/0016_sharpness.sql"), include_str!("../migrations/0017_aesthetic.sql"), include_str!("../migrations/0018_chat_protected.sql"), include_str!("../migrations/0019_chat_hidden.sql"), include_str!("../migrations/0020_removed.sql"), include_str!("../migrations/0021_faster_pages.sql")];

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

#[cfg(test)]
pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// A second connection for readers (WAL allows readers alongside the single writer).
pub fn open_reader(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?; // the UI also edits and deletes through this one
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(conn)
}

pub fn latest_version() -> i64 {
    MIGRATIONS.len() as i64
}

/// The database file itself is broken (as opposed to busy, unreadable, or out of disk space).
pub fn is_damaged(e: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    e.chain().filter_map(|c| c.downcast_ref::<rusqlite::Error>()).any(|r| matches!(r.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)))
}

/// An update was undone, or an older copy of the app was started: its data must not be touched by this version.
#[derive(Debug, thiserror::Error)]
#[error("Your library was last opened with a newer version of Photo Archive Syncer. Nothing was changed. Install the newest version to open it.")]
pub struct TooNew;

/// Before a new version changes the database: keep a copy next to it as it was. Returns the copy's name when one was made.
pub fn copy_before_upgrade(path: &Path) -> Result<Option<String>> {
    if !path.is_file() {
        return Ok(None);
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if v == 0 || v >= latest_version() {
        return Ok(None);
    }
    let name = format!("library-before-upgrade-{v}.db");
    let (dest, tmp) = (path.with_file_name(&name), path.with_file_name(format!("{name}.partial")));
    let _ = std::fs::remove_file(&tmp);
    conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy()])?;
    std::fs::rename(&tmp, &dest)?;
    Ok(Some(name))
}

fn aside(path: &Path, act: impl Fn(&Path, &Path) -> std::io::Result<()>) -> Result<String> {
    let name = format!("library-damaged-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let dest = path.with_file_name(&name);
    act(path, &dest)?;
    for ext in ["-wal", "-shm"] {
        let with = |p: &Path| std::path::PathBuf::from(format!("{}{ext}", p.display()));
        if with(path).exists() {
            act(&with(path), &with(&dest))?;
        }
    }
    Ok(name)
}

/// Keep the raw files of a damaged database under another name. Returns that name.
pub fn copy_aside(path: &Path) -> Result<String> {
    aside(path, |a, b| std::fs::copy(a, b).map(|_| ()))
}

/// Move a damaged database out of the way, so the app can start with an empty one. Returns its new name.
pub fn move_aside(path: &Path) -> Result<String> {
    aside(path, |a, b| std::fs::rename(a, b))
}

fn configure(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

fn migrate(conn: &Connection) -> Result<()> {
    let current = conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
    if current > MIGRATIONS.len() {
        return Err(TooNew.into());
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?1")?;
    let mut rows = stmt.query([key])?;
    Ok(rows.next()?.map(|r| r.get(0)).transpose()?)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

/// Remove a setting and overwrite where it was, in the file and its log.
pub fn forget_securely(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    conn.pragma_update(None, "secure_delete", "ON")?;
    if conn.execute("DELETE FROM settings WHERE key = ?1", [key])? > 0 {
        let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upgrade_keeps_a_copy_and_an_older_app_keeps_out() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("library.db");
        assert_eq!(copy_before_upgrade(&path).unwrap(), None, "a new library");
        let c = open(&path).unwrap();
        set_setting(&c, "mark", "1").unwrap();
        assert_eq!(copy_before_upgrade(&path).unwrap(), None, "nothing to upgrade");
        c.pragma_update(None, "user_version", latest_version() - 1).unwrap();
        let name = copy_before_upgrade(&path).unwrap().unwrap();
        let copy = Connection::open(dir.path().join(name)).unwrap();
        assert_eq!(get_setting(&copy, "mark").unwrap().as_deref(), Some("1"));
        c.pragma_update(None, "user_version", latest_version() + 1).unwrap();
        drop(c);
        let e = open(&path).unwrap_err();
        assert!(e.is::<TooNew>() && !is_damaged(&e), "must not be put aside as damaged");
    }

    #[test]
    fn migrates_and_is_idempotent() {
        let conn = open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
        set_setting(&conn, "k", "a").unwrap();
        set_setting(&conn, "k", "b").unwrap();
        assert_eq!(get_setting(&conn, "k").unwrap().as_deref(), Some("b"));
    }
}
