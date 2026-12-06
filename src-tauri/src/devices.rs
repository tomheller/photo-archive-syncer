//! Android phones over ADB (plan 6.5): discovery, the device registry with per-phone profiles, and the sync itself.
//!
//! Everything device-specific sits behind `DeviceConnector`, so the sync flow is tested against a folder pretending to be a phone.
//! Sync is manual: plugging a phone in only updates its status.

use crate::ingest::{self, RemoteFile};
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

pub trait DeviceConnector: Send + Sync {
    /// Every file under `root`, or None when the folder does not exist on the device.
    fn list_files(&self, root: &str) -> Result<Option<Vec<RemoteFile>>>;
    fn pull(&self, remote: &str, dest: &Path) -> Result<()>;
}

// ---------- profiles ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Root {
    pub id: String,
    pub label: String,
    pub path: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub roots: Vec<Root>,
}

const WA_MODERN: &str = "/sdcard/Android/media/com.whatsapp/WhatsApp/Media";
const WA_LEGACY: &str = "/sdcard/WhatsApp/Media";

fn root(id: &str, label: &str, path: &str, enabled: bool) -> Root {
    Root { id: id.into(), label: label.into(), path: path.into(), enabled }
}

/// A Pixel keeps its camera photos in Google Photos (they arrive through Takeout), so only WhatsApp is on by default.
/// Other phones, a Galaxy for instance, also get the camera folder and the SD card's DCIM and Pictures.
pub fn default_profile(manufacturer: &str, sd_volumes: &[String]) -> Profile {
    let google = manufacturer.eq_ignore_ascii_case("google");
    let mut roots = vec![
        root("whatsapp", "WhatsApp", WA_MODERN, true),
        root("whatsapp-legacy", "WhatsApp (older location)", WA_LEGACY, true),
        root("camera", "Camera", "/sdcard/DCIM", !google),
    ];
    for v in sd_volumes {
        roots.push(root(&format!("sd-dcim:{v}"), "SD card · DCIM", &format!("/storage/{v}/DCIM"), !google));
        roots.push(root(&format!("sd-pictures:{v}"), "SD card · Pictures", &format!("/storage/{v}/Pictures"), !google));
    }
    Profile { roots }
}

/// Removable volumes show up in /storage as XXXX-XXXX volume ids.
pub fn parse_sd_volumes(ls: &str) -> Vec<String> {
    ls.split_whitespace()
        .filter(|n| n.len() == 9 && n.as_bytes()[4] == b'-' && n.chars().enumerate().all(|(i, c)| i == 4 || c.is_ascii_hexdigit()))
        .map(String::from)
        .collect()
}

// ---------- ADB ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub serial: String,
    /// "device" (ready), "unauthorized" (waiting for the phone's allow prompt), "offline", …
    pub state: String,
    pub model: Option<String>,
}

pub fn parse_devices(out: &str) -> Vec<Found> {
    out.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let (serial, state) = (it.next()?, it.next()?);
            let model = it.find_map(|t| t.strip_prefix("model:")).map(|m| m.replace('_', " "));
            Some(Found { serial: serial.into(), state: state.into(), model })
        })
        .collect()
}

/// Output of `find … -exec stat -c '%s %Y %n'`. Hidden folders and files (thumbnails, trashed items) are left out.
pub fn parse_stat_lines(out: &str, root: &str) -> Vec<RemoteFile> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, ' ');
            let (size, mtime, path) = (it.next()?.parse::<u64>().ok()?, it.next()?.parse::<i64>().ok()?, it.next()?.trim_end());
            let rel = path.strip_prefix(root)?;
            if rel.split('/').any(|c| c.starts_with('.')) {
                return None;
            }
            Some(RemoteFile { path: path.to_string(), size, mtime, sidecar: None })
        })
        .collect()
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn find_adb() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join("adb")).find(|c| c.is_file())) {
        return Some(p);
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    ["Android/Sdk/platform-tools/adb", "android-sdk/platform-tools/adb"].iter().map(|r| home.join(r)).find(|c| c.is_file())
}

pub fn adb_devices(bin: &Path) -> Result<Vec<Found>> {
    let out = Command::new(bin).args(["devices", "-l"]).output().context("could not run adb")?;
    Ok(parse_devices(&String::from_utf8_lossy(&out.stdout)))
}

pub struct Adb {
    pub bin: PathBuf,
    pub serial: String,
}

impl Adb {
    pub fn shell(&self, cmd: &str) -> Result<String> {
        let out = Command::new(&self.bin).args(["-s", &self.serial, "shell", cmd]).output().context("could not run adb")?;
        if !out.status.success() && out.stdout.is_empty() {
            bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn manufacturer(&self) -> String {
        self.shell("getprop ro.product.manufacturer").map(|s| s.trim().to_string()).unwrap_or_default()
    }

    /// Contact names for chat titles (read-only query of the phone's contacts). Empty if the phone refuses.
    pub fn contacts(&self) -> std::collections::HashMap<String, String> {
        self.shell("content query --uri content://com.android.contacts/data/phones --projection display_name:data1")
            .map(|o| crate::whatsapp::parse_contacts(&o))
            .unwrap_or_default()
    }

    pub fn sd_volumes(&self) -> Vec<String> {
        self.shell("ls /storage").map(|s| parse_sd_volumes(&s)).unwrap_or_default()
    }
}

impl DeviceConnector for Adb {
    fn list_files(&self, root: &str) -> Result<Option<Vec<RemoteFile>>> {
        let q = sh_quote(root);
        let exists = self.shell(&format!("test -d {q} && echo yes"))?;
        if !exists.contains("yes") {
            return Ok(None);
        }
        let out = self.shell(&format!("find {q} -type f -exec stat -c '%s %Y %n' {{}} +"))?;
        Ok(Some(parse_stat_lines(&out, root.trim_end_matches('/'))))
    }

    fn pull(&self, remote: &str, dest: &Path) -> Result<()> {
        // -a keeps the phone's modification time, which is the last-resort date for files with no metadata
        let out = Command::new(&self.bin).args(["-s", &self.serial, "pull", "-a", remote]).arg(dest).output().context("could not run adb")?;
        if !out.status.success() {
            bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(())
    }
}

// ---------- registry ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub source_id: Option<i64>,
    pub serial: String,
    pub model: Option<String>,
    pub name: String,
    /// Whose phone it is ("Alex"), for "sent by Alex".
    pub owner: Option<String>,
    /// "ready" | "unauthorized" | "offline" | "disconnected"
    pub state: String,
    pub registered: bool,
    pub last_sync_at: Option<i64>,
    /// Distinct items in the library that were seen on this phone.
    pub items: i64,
    pub roots: Vec<Root>,
}

pub fn list(conn: &Connection, found: &[Found]) -> Result<Vec<DeviceInfo>> {
    let mut out: Vec<DeviceInfo> = vec![];
    let mut stmt = conn.prepare(
        "SELECT s.id, s.name, s.device_serial, s.device_model, s.last_sync_at, s.config_json,
                (SELECT count(DISTINCT asset_id) FROM occurrences o WHERE o.source_id = s.id), s.owner
         FROM sources s WHERE s.kind = 'phone' ORDER BY s.name",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<i64>>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, i64>(6)?, r.get::<_, Option<String>>(7)?))
    })?;
    for row in rows {
        let (id, name, serial, model, last, cfg, items, owner) = row?;
        let serial = serial.unwrap_or_default();
        let state = found.iter().find(|f| f.serial == serial).map(|f| if f.state == "device" { "ready".to_string() } else { f.state.clone() }).unwrap_or_else(|| "disconnected".into());
        let roots = cfg.and_then(|c| serde_json::from_str::<Profile>(&c).ok()).map(|p| p.roots).unwrap_or_default();
        out.push(DeviceInfo { source_id: Some(id), serial, model, name, owner, state, registered: true, last_sync_at: last, items, roots });
    }
    for f in found {
        if out.iter().any(|d| d.serial == f.serial) {
            continue;
        }
        let state = if f.state == "device" { "ready".to_string() } else { f.state.clone() };
        out.push(DeviceInfo { source_id: None, serial: f.serial.clone(), model: f.model.clone(), name: f.model.clone().unwrap_or_else(|| f.serial.clone()), owner: None, state, registered: false, last_sync_at: None, items: 0, roots: vec![] });
    }
    Ok(out)
}

fn clean_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 60 {
        bail!("Give the phone a short name.");
    }
    Ok(n.to_string())
}

fn name_taken(conn: &Connection, name: &str, except: Option<i64>) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM sources WHERE kind = 'phone' AND name = ?1 AND id <> ?2)", params![name, except.unwrap_or(-1)], |r| r.get(0))?)
}

pub fn register(conn: &Connection, serial: &str, name: &str, model: Option<&str>, profile: &Profile) -> Result<i64> {
    let name = clean_name(name)?;
    if name_taken(conn, &name, None)? {
        bail!("Another phone is already called “{name}”.");
    }
    if let Ok(id) = conn.query_row("SELECT id FROM sources WHERE kind = 'phone' AND device_serial = ?1", [serial], |r| r.get::<_, i64>(0)) {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO sources (kind, name, device_serial, device_model, config_json, owner) VALUES ('phone', ?1, ?2, ?3, ?4, ?5)",
        params![name, serial, model, serde_json::to_string(profile)?, guess_owner(&name)],
    )?;
    Ok(conn.last_insert_rowid())
}

/// "Alex's Pixel 8" → Some("Alex").
pub fn guess_owner(name: &str) -> Option<String> {
    let i = name.find("'s ").or_else(|| name.find("’s "))?;
    let o = name[..i].trim();
    (!o.is_empty()).then(|| o.to_string())
}

/// Who the phone (or any source) belongs to. Empty clears it.
pub fn set_owner(conn: &Connection, id: i64, owner: &str) -> Result<()> {
    let o = owner.trim();
    if o.chars().count() > 40 {
        bail!("Use a short name for the owner.");
    }
    conn.execute("UPDATE sources SET owner = ?2 WHERE id = ?1", params![id, (!o.is_empty()).then_some(o)])?;
    Ok(())
}

pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    let name = clean_name(name)?;
    if name_taken(conn, &name, Some(id))? {
        bail!("Another phone is already called “{name}”.");
    }
    conn.execute("UPDATE sources SET name = ?2 WHERE id = ?1 AND kind = 'phone'", params![id, name])?;
    Ok(())
}

pub fn set_roots(conn: &Connection, id: i64, roots: Vec<Root>) -> Result<()> {
    if roots.iter().any(|r| !r.path.starts_with('/') || r.path.contains("..")) {
        bail!("Folders must be absolute paths on the phone.");
    }
    conn.execute("UPDATE sources SET config_json = ?2 WHERE id = ?1 AND kind = 'phone'", params![id, serde_json::to_string(&Profile { roots })?])?;
    Ok(())
}

pub fn serial_of(conn: &Connection, id: i64) -> Result<String> {
    conn.query_row("SELECT device_serial FROM sources WHERE id = ?1 AND kind = 'phone'", [id], |r| r.get::<_, Option<String>>(0))?.ok_or_else(|| anyhow!("Unknown phone."))
}

// ---------- sync ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RootResult {
    pub label: String,
    pub path: String,
    pub files: usize,
    /// The folder does not exist on this phone.
    pub missing: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummary {
    #[serde(flatten)]
    pub import: ingest::Summary,
    pub roots: Vec<RootResult>,
}

/// Copy everything new from the phone's enabled folders into the library. Cheap when nothing changed: it lists files,
/// skips what it has already seen, and copies only the rest.
pub fn sync(
    conn: &mut Connection,
    library: &Path,
    source_id: i64,
    dev: &dyn DeviceConnector,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(ingest::Progress),
) -> Result<SyncSummary> {
    let cfg: Option<String> = conn.query_row("SELECT config_json FROM sources WHERE id = ?1 AND kind = 'phone'", [source_id], |r| r.get(0))?;
    let profile: Profile = cfg.and_then(|c| serde_json::from_str(&c).ok()).unwrap_or_default();
    let mut files: Vec<RemoteFile> = vec![];
    let mut roots = vec![];
    for r in profile.roots.iter().filter(|r| r.enabled) {
        match dev.list_files(&r.path)? {
            Some(f) => {
                roots.push(RootResult { label: r.label.clone(), path: r.path.clone(), files: f.len(), missing: false });
                files.extend(f);
            }
            None => roots.push(RootResult { label: r.label.clone(), path: r.path.clone(), files: 0, missing: true }),
        }
    }
    if roots.iter().all(|r| r.missing) && !roots.is_empty() {
        bail!("None of the chosen folders exist on this phone. Check the folders in the phone's settings.");
    }
    // Overlapping roots (e.g. a folder and its parent) must not list a file twice.
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.dedup_by(|a, b| a.path == b.path);
    // Newest first, so an interrupted first sync has already brought in the recent photos.
    files.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    let import = ingest::import_remote(conn, library, source_id, files, &|remote, dest| dev.pull(remote, dest), cancel, progress)?;
    Ok(SyncSummary { import, roots })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use image::{ImageBuffer, Rgb};
    use std::fs;
    use std::time::UNIX_EPOCH;
    use tempfile::TempDir;
    use walkdir::WalkDir;

    /// A folder pretending to be a phone: device path /sdcard/X is `<base>/sdcard/X`.
    struct FolderPhone {
        base: PathBuf,
    }

    impl DeviceConnector for FolderPhone {
        fn list_files(&self, root: &str) -> Result<Option<Vec<RemoteFile>>> {
            let dir = self.base.join(root.trim_start_matches('/'));
            if !dir.is_dir() {
                return Ok(None);
            }
            let mut out = vec![];
            for e in WalkDir::new(&dir).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()) {
                let md = e.metadata()?;
                let mtime = md.modified()?.duration_since(UNIX_EPOCH)?.as_secs() as i64;
                let remote = format!("/{}", e.path().strip_prefix(&self.base)?.to_string_lossy());
                out.extend(parse_stat_lines(&format!("{} {} {}", md.len(), mtime, remote), root.trim_end_matches('/')));
            }
            Ok(Some(out))
        }
        fn pull(&self, remote: &str, dest: &Path) -> Result<()> {
            fs::copy(self.base.join(remote.trim_start_matches('/')), dest)?;
            Ok(())
        }
    }

    fn jpeg(path: &Path, seed: u8) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_fn(64, 48, |x, y| Rgb([seed, (x * 3) as u8, (y * 5) as u8]));
        img.save(path).unwrap();
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    fn phone(conn: &Connection, name: &str, serial: &str, manufacturer: &str) -> i64 {
        register(conn, serial, name, Some("Test"), &default_profile(manufacturer, &["ABCD-1234".to_string()])).unwrap()
    }

    fn run(conn: &mut Connection, lib: &Path, id: i64, p: &FolderPhone) -> SyncSummary {
        sync(conn, lib, id, p, &AtomicBool::new(false), &mut |_| {}).unwrap()
    }

    #[test]
    fn parses_adb_output() {
        let out = "List of devices attached\n1A2B3C   device usb:1-2 product:husky model:Pixel_8 device:husky transport_id:3\nXYZ      unauthorized usb:1-3 transport_id:4\n\n";
        let d = parse_devices(out);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].serial.as_str(), d[0].state.as_str(), d[0].model.as_deref()), ("1A2B3C", "device", Some("Pixel 8")));
        assert_eq!((d[1].state.as_str(), d[1].model.clone()), ("unauthorized", None));
        assert!(parse_devices("* daemon started successfully\nList of devices attached\n\n").is_empty());

        let stat = "1200 1700000000 /sdcard/DCIM/Camera/a b.jpg\n55 1700000001 /sdcard/DCIM/.thumbnails/x.jpg\n9 1 /sdcard/DCIM/Camera/.trashed-1-IMG.jpg\nnot a line\n7 5 /elsewhere/x.jpg";
        let f = parse_stat_lines(stat, "/sdcard/DCIM");
        assert_eq!(f.len(), 1, "hidden and foreign paths are dropped");
        assert_eq!((f[0].path.as_str(), f[0].size, f[0].mtime), ("/sdcard/DCIM/Camera/a b.jpg", 1200, 1_700_000_000), "spaces survive");
        assert_eq!(parse_sd_volumes("emulated\nABCD-1234\nself\nnope-zzzz\n"), ["ABCD-1234"]);
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn profiles_follow_the_phone() {
        let pixel = default_profile("Google", &[]);
        assert!(pixel.roots.iter().filter(|r| r.enabled).all(|r| r.id.starts_with("whatsapp")));
        let galaxy = default_profile("samsung", &["ABCD-1234".into()]);
        let on: Vec<_> = galaxy.roots.iter().filter(|r| r.enabled).map(|r| r.id.as_str()).collect();
        assert!(on.contains(&"camera") && on.contains(&"sd-dcim:ABCD-1234") && on.contains(&"sd-pictures:ABCD-1234") && on.contains(&"whatsapp"));
    }

    #[test]
    fn first_sync_imports_and_second_is_a_no_op() {
        let (dev, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        jpeg(&dev.path().join("sdcard/Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/IMG-20240131-WA0001.jpg"), 1);
        jpeg(&dev.path().join("sdcard/DCIM/Camera/IMG_20240201_120000.jpg"), 2);
        jpeg(&dev.path().join("sdcard/DCIM/.thumbnails/t.jpg"), 3);
        jpeg(&dev.path().join("storage/ABCD-1234/DCIM/Camera/IMG_20240202_120000.jpg"), 4);
        let p = FolderPhone { base: dev.path().into() };
        let mut conn = db::open_in_memory().unwrap();
        let id = phone(&mut conn, "Galaxy", "S1", "samsung");

        let s = run(&mut conn, lib.path(), id, &p);
        assert_eq!((s.import.new_assets, s.import.failed), (3, 0));
        assert!(s.roots.iter().any(|r| r.label == "WhatsApp" && r.files == 1));
        assert!(s.roots.iter().any(|r| r.path.ends_with("/Pictures") && r.missing), "a folder the phone lacks is reported, not fatal");
        let (path, src): (String, String) = conn.query_row("SELECT path, taken_at_source FROM assets WHERE path LIKE '2024/01/%'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((path.as_str(), src.as_str()), ("2024/01/IMG-20240131-WA0001.jpg", "filename"), "the original file name survives the pull");
        let occ: String = conn.query_row("SELECT source_path FROM occurrences ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
        assert!(occ.starts_with('/'), "occurrences record the path on the phone: {occ}");
        assert_eq!(fs::read_dir(lib.path().join(".staging")).map(|d| d.count()).unwrap_or(0), 0, "nothing left in staging");

        let again = run(&mut conn, lib.path(), id, &p);
        assert_eq!((again.import.skipped_unchanged, again.import.new_assets, again.import.already_in_library), (3, 0, 0));
        // a new photo on the phone is the only thing copied
        jpeg(&dev.path().join("sdcard/DCIM/Camera/IMG_20240203_120000.jpg"), 5);
        let third = run(&mut conn, lib.path(), id, &p);
        assert_eq!((third.import.skipped_unchanged, third.import.new_assets), (3, 1));
        let last: Option<i64> = conn.query_row("SELECT last_sync_at FROM sources WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert!(last.is_some());
    }

    #[test]
    fn the_same_photo_on_two_phones_is_one_asset_with_two_occurrences() {
        let (a, b, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap(), TempDir::new().unwrap());
        let wa = "sdcard/Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/IMG-20240131-WA0007.jpg";
        jpeg(&a.path().join(wa), 9);
        fs::create_dir_all(b.path().join(Path::new(wa).parent().unwrap())).unwrap();
        fs::copy(a.path().join(wa), b.path().join(wa)).unwrap();
        let mut conn = db::open_in_memory().unwrap();
        let (pixel, galaxy) = (phone(&conn, "Pixel", "P1", "google"), phone(&conn, "Galaxy", "G1", "samsung"));
        run(&mut conn, lib.path(), pixel, &FolderPhone { base: a.path().into() });
        let s = run(&mut conn, lib.path(), galaxy, &FolderPhone { base: b.path().into() });
        assert_eq!((s.import.new_assets, s.import.already_in_library), (0, 1));
        assert_eq!((count(&conn, "assets"), count(&conn, "occurrences")), (1, 2));
        let devices = list(&conn, &[]).unwrap();
        assert!(devices.iter().all(|d| d.items == 1 && d.state == "disconnected"));
    }

    #[test]
    fn cancelling_mid_sync_keeps_what_was_copied_and_resumes() {
        let (dev, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        for i in 0..80u32 {
            let p = dev.path().join(format!("sdcard/DCIM/Camera/IMG_20240101_{i:06}.jpg"));
            jpeg(&p, (i % 200) as u8);
            let mut bytes = fs::read(&p).unwrap();
            bytes.extend_from_slice(&i.to_le_bytes()); // unique content
            fs::write(&p, bytes).unwrap();
        }
        let phone_fs = FolderPhone { base: dev.path().into() };
        let mut conn = db::open_in_memory().unwrap();
        let id = phone(&conn, "Galaxy", "S1", "samsung");
        let cancel = AtomicBool::new(false);
        let s = sync(&mut conn, lib.path(), id, &phone_fs, &cancel, &mut |p| {
            if p.done >= 32 {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        })
        .unwrap();
        assert!(s.import.cancelled);
        let partial = count(&conn, "assets");
        assert!((32..80).contains(&partial), "{partial}");
        let last: Option<i64> = conn.query_row("SELECT last_sync_at FROM sources WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert!(last.is_none(), "an interrupted sync is not 'synced'");
        let done = run(&mut conn, lib.path(), id, &phone_fs);
        assert_eq!(count(&conn, "assets"), 80);
        assert_eq!(done.import.skipped_unchanged as i64, partial);
    }

    #[test]
    fn a_phone_with_none_of_the_folders_is_an_error() {
        let (dev, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let mut conn = db::open_in_memory().unwrap();
        let id = phone(&conn, "Pixel", "P1", "google");
        let err = sync(&mut conn, lib.path(), id, &FolderPhone { base: dev.path().into() }, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
        assert!(err.to_string().contains("None of the chosen folders"));
    }

    #[test]
    fn registry_rules() {
        let conn = db::open_in_memory().unwrap();
        let a = phone(&conn, "Pixel", "P1", "google");
        assert_eq!(phone(&conn, "Other name", "P1", "google"), a, "registering the same serial twice returns the same phone");
        assert!(register(&conn, "G1", "Pixel", None, &Profile::default()).is_err(), "names are unique");
        assert!(register(&conn, "G1", "  ", None, &Profile::default()).is_err());
        let b = register(&conn, "G1", "Galaxy", None, &Profile::default()).unwrap();
        assert!(rename(&conn, b, "Pixel").is_err());
        rename(&conn, b, "Alex's Galaxy").unwrap();
        assert!(set_roots(&conn, b, vec![root("x", "x", "relative/path", true)]).is_err());
        assert!(set_roots(&conn, b, vec![root("x", "x", "/sdcard/../etc", true)]).is_err());
        set_roots(&conn, b, vec![root("x", "Pictures", "/sdcard/Pictures", true)]).unwrap();
        let found = [Found { serial: "G1".into(), state: "device".into(), model: Some("SM".into()) }, Found { serial: "NEW".into(), state: "unauthorized".into(), model: None }];
        let l = list(&conn, &found).unwrap();
        let g = l.iter().find(|d| d.name == "Alex's Galaxy").unwrap();
        assert_eq!((g.state.as_str(), g.roots.len()), ("ready", 1));
        assert_eq!(l.iter().find(|d| d.serial == "P1").unwrap().state, "disconnected");
        let n = l.iter().find(|d| d.serial == "NEW").unwrap();
        assert!(!n.registered && n.state == "unauthorized");
    }
}
