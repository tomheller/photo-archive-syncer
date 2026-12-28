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
    /// Ignore files on the phone older than this (unix seconds). For a phone whose old media is already in the library.
    #[serde(default)]
    pub since: Option<i64>,
    /// Files that could not be copied last time (phone unplugged, file busy). The next sync looks at them again even if they
    /// are older than the last sync.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retry: Vec<String>,
}

const WA_MODERN: &str = "/sdcard/Android/media/com.whatsapp/WhatsApp/Media";
const WA_LEGACY: &str = "/sdcard/WhatsApp/Media";

fn root(id: &str, label: &str, path: &str, enabled: bool) -> Root {
    Root { id: id.into(), label: label.into(), path: path.into(), enabled }
}

/// A Pixel keeps its camera photos in Google Photos (they arrive through Takeout), so only WhatsApp is on by default.
/// Other phones, a Galaxy for instance, also get the camera folder and the SD card's DCIM and Pictures.
pub fn default_profile(manufacturer: &str, sd_volumes: &[String]) -> Profile {
    let google = manufacturer.to_ascii_lowercase().starts_with("google");
    let mut roots = vec![
        root("whatsapp", "WhatsApp", WA_MODERN, true),
        root("whatsapp-legacy", "WhatsApp (older location)", WA_LEGACY, true),
        root("camera", "Camera", "/sdcard/DCIM", !google),
    ];
    for v in sd_volumes {
        roots.push(root(&format!("sd-dcim:{v}"), "SD card · DCIM", &format!("/storage/{v}/DCIM"), !google));
        roots.push(root(&format!("sd-pictures:{v}"), "SD card · Pictures", &format!("/storage/{v}/Pictures"), !google));
    }
    Profile { roots, ..Default::default() }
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
    /// "adb" (USB debugging) or "mtp" (plain file transfer).
    pub transport: String,
}

pub fn parse_devices(out: &str) -> Vec<Found> {
    out.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let (serial, state) = (it.next()?, it.next()?);
            let model = it.find_map(|t| t.strip_prefix("model:")).map(|m| m.replace('_', " "));
            Some(Found { serial: serial.into(), state: state.into(), model, transport: "adb".into() })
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
            // WhatsApp keeps sticker-pack archives here; they are named .webp but are zip files, not pictures.
            if rel.split('/').any(|c| c == "WhatsApp Backup Excluded Stickers") {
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

// ---------- MTP (plain "file transfer" over USB, no developer options) ----------

/// Phones the desktop can reach over MTP, as the GNOME/GVfs layer sees them. Empty when `gio` is missing.
pub fn mtp_devices() -> Vec<Found> {
    let Ok(out) = Command::new("gio").args(["mount", "-li"]).output() else { return vec![] };
    parse_mtp_uris(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_mtp_uris(out: &str) -> Vec<Found> {
    let mut uris: Vec<String> = vec![];
    for tok in out.split_whitespace() {
        if let Some(i) = tok.find("mtp://") {
            let host = tok[i + 6..].trim_end_matches(['/', '\'']).trim_end_matches('\'');
            let host = host.split('/').next().unwrap_or("");
            if !host.is_empty() && !uris.iter().any(|u| u == host) {
                uris.push(host.to_string());
            }
        }
    }
    uris.into_iter()
        .map(|host| {
            // "Google_Pixel_8_0A00TESTPIXEL8" → serial is the last part, the rest is the model.
            let (model, serial) = host.rsplit_once('_').map(|(m, s)| (m.replace('_', " "), s.to_string())).unwrap_or((host.replace('_', " "), host.clone()));
            Found { serial, state: "device".into(), model: Some(model), transport: "mtp".into() }
        })
        .collect()
}

/// adb wins when a phone is reachable both ways (it is faster and has exact timestamps).
pub fn merge_found(mut adb: Vec<Found>, mtp: Vec<Found>) -> Vec<Found> {
    for m in mtp {
        if !adb.iter().any(|a| a.serial == m.serial && a.state == "device") {
            adb.retain(|a| a.serial != m.serial);
            adb.push(m);
        }
    }
    adb
}

/// A phone mounted through GVfs: its storage appears as an ordinary folder.
pub struct MtpPhone {
    storage: PathBuf,
}

impl MtpPhone {
    pub fn open(serial: &str) -> Result<Self> {
        let host = mtp_devices().into_iter().find(|f| f.serial == serial).map(|f| format!("{}_{}", f.model.unwrap_or_default().replace(' ', "_"), f.serial)).ok_or_else(|| anyhow!("The phone is not connected."))?;
        let _ = Command::new("gio").args(["mount", &format!("mtp://{host}/")]).output(); // "already mounted" is fine
        let mut candidates = vec![];
        if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
            candidates.push(PathBuf::from(rt).join("gvfs").join(format!("mtp:host={host}")));
        }
        if let Some(h) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(h).join(".gvfs").join(format!("mtp:host={host}")));
        }
        for _ in 0..40 {
            for c in &candidates {
                if let Some(s) = Self::storage_in(c) {
                    return Ok(Self { storage: s });
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        bail!("Could not open the phone's files. Unlock it, pull down the notification shade and choose “File transfer” for USB, then try again.")
    }

    /// The phone's main storage ("Internal storage", localized). An SD card also has a DCIM folder, so of the storages that
    /// look like a phone's, the fullest one (Android, Pictures, Download, …) is the internal one.
    fn storage_in(mount: &Path) -> Option<PathBuf> {
        std::fs::read_dir(mount)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && (p.join("DCIM").is_dir() || p.join("Android").is_dir()))
            .max_by_key(|p| (p.join("Android").is_dir(), std::fs::read_dir(p).map(|d| d.flatten().count()).unwrap_or(0)))
    }

    /// "/sdcard/DCIM" → "<storage>/DCIM". SD cards ("/storage/XXXX-XXXX/…") are not reachable this way.
    fn local(&self, remote: &str) -> Option<PathBuf> {
        let rel = remote.strip_prefix("/sdcard/").or_else(|| remote.strip_prefix("/sdcard").filter(|r| r.is_empty()))?;
        Some(self.storage.join(rel))
    }
}

impl DeviceConnector for MtpPhone {
    fn list_files(&self, root: &str) -> Result<Option<Vec<RemoteFile>>> {
        let Some(dir) = self.local(root).filter(|d| d.is_dir()) else { return Ok(None) };
        let mut out = vec![];
        for e in walkdir::WalkDir::new(&dir).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()) {
            let Ok(md) = e.metadata() else { continue };
            let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            let rel = e.path().strip_prefix(&self.storage)?.to_string_lossy().into_owned();
            out.extend(parse_stat_lines(&format!("{} {} /sdcard/{}", md.len(), mtime, rel), root.trim_end_matches('/')));
        }
        Ok(Some(out))
    }
    fn pull(&self, remote: &str, dest: &Path) -> Result<()> {
        let src = self.local(remote).ok_or_else(|| anyhow!("not on the phone's main storage: {remote}"))?;
        std::fs::copy(&src, dest).with_context(|| format!("could not copy {remote}"))?;
        Ok(())
    }
}

pub struct Adb {
    pub bin: PathBuf,
    pub serial: String,
}

impl Adb {
    pub fn shell(&self, cmd: &str) -> Result<String> {
        let out = Command::new(&self.bin).args(["-s", &self.serial, "shell", cmd]).output().context("could not run adb")?;
        // A command that merely ends with a non-zero status (`test -d` on a missing folder) is not an adb failure.
        let err = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() && out.stdout.is_empty() && !err.trim().is_empty() {
            bail!("{}", err.trim());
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
    /// How the last finished sync reached the phone ("adb" or "mtp"), kept so the card can say so after unplugging.
    pub last_transport: Option<String>,
    /// How the phone is connected right now: "adb", "mtp" or None.
    pub transport: Option<String>,
    /// The user's "only newer than" date for this phone, and the newest WhatsApp file already in the library (a sensible suggestion).
    pub since: Option<i64>,
    pub suggested_since: Option<i64>,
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
        let cfg_since = cfg.clone();
        let serial = serial.unwrap_or_default();
        let here = found.iter().find(|f| f.serial == serial);
        let transport = here.map(|f| f.transport.clone());
        let state = here.map(|f| if f.state == "device" { "ready".to_string() } else { f.state.clone() }).unwrap_or_else(|| "disconnected".into());
        let roots = cfg.and_then(|c| serde_json::from_str::<Profile>(&c).ok()).map(|p| p.roots).unwrap_or_default();
        let since = cfg_since.and_then(|c| serde_json::from_str::<Profile>(&c).ok()).and_then(|p| p.since);
        let suggested_since: Option<i64> = conn.query_row("SELECT max(source_mtime) FROM occurrences WHERE wa = 1", [], |r| r.get(0)).ok().flatten();
        let last_transport = crate::db::get_setting(conn, &format!("transport.{id}")).ok().flatten();
        out.push(DeviceInfo { last_transport, transport, since, suggested_since, source_id: Some(id), serial, model, name, owner, state, registered: true, last_sync_at: last, items, roots });
    }
    for f in found {
        if out.iter().any(|d| d.serial == f.serial) {
            continue;
        }
        let state = if f.state == "device" { "ready".to_string() } else { f.state.clone() };
        out.push(DeviceInfo { last_transport: None, transport: Some(f.transport.clone()), since: None, suggested_since: None, source_id: None, serial: f.serial.clone(), model: f.model.clone(), name: f.model.clone().unwrap_or_else(|| f.serial.clone()), owner: None, state, registered: false, last_sync_at: None, items: 0, roots: vec![] });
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
    let mut p: Profile = conn.query_row("SELECT config_json FROM sources WHERE id = ?1 AND kind = 'phone'", [id], |r| r.get::<_, Option<String>>(0))?.and_then(|c| serde_json::from_str(&c).ok()).unwrap_or_default();
    p.roots = roots; // the user's date is kept
    conn.execute("UPDATE sources SET config_json = ?2 WHERE id = ?1 AND kind = 'phone'", params![id, serde_json::to_string(&p)?])?;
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
    /// Files on the phone left alone because they are older than the cutoff (everything before the last sync, or the user's date).
    pub skipped_older: usize,
    pub cutoff: Option<i64>,
    /// The WhatsApp message database, pulled after the media so it is as new as the media.
    pub whatsapp_db: Option<WaDbReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WaDbReport {
    pub name: String,
    /// Where the pulled copy lives (still encrypted).
    pub local_path: String,
    /// When WhatsApp last wrote it: how old the chat information is.
    pub remote_mtime: i64,
    pub size: u64,
    /// false when the copy from an earlier sync was already current.
    pub pulled: bool,
}

const WA_DB_DIRS: [&str; 2] = ["/sdcard/Android/media/com.whatsapp/WhatsApp/Databases", "/sdcard/WhatsApp/Databases"];
/// Files that overlap a recent sync are looked at again, in case a clock or a late copy put them just behind the line.
const SYNC_MARGIN_SECS: i64 = 3 * 86400;

fn is_wa_db_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    // "msgstore-increment-N…" files are small deltas that cannot be opened on their own; only full backups count.
    n.starts_with("msgstore") && !n.contains("increment") && (n.ends_with(".crypt15") || n.ends_with(".crypt14") || n.ends_with(".crypt12"))
}

/// Where a phone's pulled WhatsApp database is kept.
pub fn wa_db_dir(library: &Path, source_id: i64) -> PathBuf {
    library.join("whatsapp").join(source_id.to_string())
}

pub fn read_wa_db_report(library: &Path, source_id: i64) -> Option<WaDbReport> {
    serde_json::from_slice(&std::fs::read(wa_db_dir(library, source_id).join("backup.json")).ok()?).ok().filter(|r: &WaDbReport| Path::new(&r.local_path).is_file())
}

/// The newest full WhatsApp backup on the phone. When two were saved in the same second, the current one ("msgstore.db.crypt15")
/// wins over a dated older one, whatever order the phone lists them in.
fn newest_wa_backup(dev: &dyn DeviceConnector) -> Option<RemoteFile> {
    let name = |f: &RemoteFile| f.path.rsplit('/').next().unwrap_or("").to_string();
    let files = WA_DB_DIRS.iter().filter_map(|d| dev.list_files(d).ok().flatten()).flatten();
    files.filter(|f| is_wa_db_name(&name(f))).max_by_key(|f| (f.mtime, std::cmp::Reverse(name(f).len())))
}

/// What the setup guide's test says about WhatsApp's backup, without copying it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaBackupFound {
    pub name: String,
    pub modified: i64,
    pub size: u64,
    /// End-to-end encrypted (crypt15). Older formats are locked with a key only WhatsApp has.
    pub end_to_end: bool,
}
pub fn find_wa_backup(dev: &dyn DeviceConnector) -> Option<WaBackupFound> {
    newest_wa_backup(dev).map(|f| {
        let name = f.path.rsplit('/').next().unwrap_or("").to_string();
        WaBackupFound { end_to_end: name.to_ascii_lowercase().ends_with(".crypt15"), name, modified: f.mtime, size: f.size }
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneTest {
    pub roots: Vec<RootResult>,
    /// One file really came across and arrived whole. None when the folders hold no files.
    pub read: Option<bool>,
}
/// Look into the chosen folders and copy one small file to a temporary place: everything a sync needs, without a sync.
pub fn test_phone(roots: &[Root], dev: &dyn DeviceConnector) -> Result<PhoneTest> {
    let (mut out, mut smallest) = (vec![], None::<RemoteFile>);
    for r in roots.iter().filter(|r| r.enabled) {
        let files = dev.list_files(&r.path)?;
        out.push(RootResult { label: r.label.clone(), path: r.path.clone(), files: files.as_ref().map_or(0, Vec::len), missing: files.is_none() });
        smallest = files.into_iter().flatten().chain(smallest).filter(|f| f.size > 0).min_by_key(|f| f.size);
    }
    let read = match smallest {
        None => None,
        Some(f) => {
            let dir = tempfile::tempdir()?;
            let to = dir.path().join("test");
            dev.pull(&f.path, &to)?;
            Some(std::fs::metadata(&to)?.len() == f.size)
        }
    };
    Ok(PhoneTest { roots: out, read })
}
pub fn roots_of(conn: &Connection, source_id: i64) -> Result<Vec<Root>> {
    let cfg: Option<String> = conn.query_row("SELECT config_json FROM sources WHERE id = ?1 AND kind = 'phone'", [source_id], |r| r.get(0))?;
    Ok(cfg.and_then(|c| serde_json::from_str::<Profile>(&c).ok()).unwrap_or_default().roots)
}

/// Pull the newest WhatsApp backup file (`msgstore.db.crypt15`) from the phone, unless the copy we have is already current.
/// A phone without WhatsApp, or without backups, simply has none.
pub fn fetch_wa_database(dev: &dyn DeviceConnector, library: &Path, source_id: i64) -> Result<Option<WaDbReport>> {
    let Some(f) = newest_wa_backup(dev) else { return Ok(None) };
    let name = f.path.rsplit('/').next().unwrap_or("msgstore.db.crypt15").to_string();
    if let Some(have) = read_wa_db_report(library, source_id).filter(|r| r.name == name && r.remote_mtime == f.mtime && r.size == f.size) {
        return Ok(Some(WaDbReport { pulled: false, ..have }));
    }
    let dir = wa_db_dir(library, source_id);
    std::fs::create_dir_all(&dir)?;
    let (dest, tmp) = (dir.join(&name), dir.join(format!("{name}.partial")));
    dev.pull(&f.path, &tmp)?;
    if std::fs::metadata(&tmp)?.len() != f.size {
        let _ = std::fs::remove_file(&tmp);
        bail!("the WhatsApp database changed while it was being copied; sync again");
    }
    std::fs::rename(&tmp, &dest)?;
    let report = WaDbReport { name, local_path: dest.to_string_lossy().into_owned(), remote_mtime: f.mtime, size: f.size, pulled: true };
    std::fs::write(dir.join("backup.json"), serde_json::to_vec(&report)?)?;
    Ok(Some(report))
}

/// Remember the "only newer than" date. None clears it.
pub fn set_since(conn: &Connection, id: i64, since: Option<i64>) -> Result<()> {
    let cfg: Option<String> = conn.query_row("SELECT config_json FROM sources WHERE id = ?1 AND kind = 'phone'", [id], |r| r.get(0))?;
    let mut p: Profile = cfg.and_then(|c| serde_json::from_str(&c).ok()).unwrap_or_default();
    p.since = since;
    conn.execute("UPDATE sources SET config_json = ?2 WHERE id = ?1", params![id, serde_json::to_string(&p)?])?;
    Ok(())
}

/// Remember which files still have to be copied. A finished run knows the whole list; a cancelled one only adds to it.
fn set_retry(conn: &Connection, id: i64, run: &ingest::Summary) -> Result<()> {
    let cfg: Option<String> = conn.query_row("SELECT config_json FROM sources WHERE id = ?1", [id], |r| r.get(0))?;
    let mut p: Profile = cfg.and_then(|c| serde_json::from_str(&c).ok()).unwrap_or_default();
    let mut retry = if run.cancelled { p.retry.clone() } else { vec![] };
    retry.extend(run.failed_paths.iter().cloned());
    retry.sort();
    retry.dedup();
    if retry != p.retry {
        p.retry = retry;
        conn.execute("UPDATE sources SET config_json = ?2 WHERE id = ?1", params![id, serde_json::to_string(&p)?])?;
    }
    Ok(())
}

/// Copy everything new from the phone's enabled folders into the library. Cheap when nothing changed: it lists files,
/// skips what it has already seen, and copies only the rest.
pub fn sync(
    conn: &mut Connection,
    library: &Path,
    source_id: i64,
    dev: &dyn DeviceConnector,
    full: bool,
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
    // Only what is newer: since the last finished sync (with a margin), or the user's own date, whichever is later.
    // "Sync everything" ignores both.
    let last: Option<i64> = conn.query_row("SELECT last_sync_at FROM sources WHERE id = ?1", [source_id], |r| r.get(0)).ok().flatten();
    let cutoff = if full { None } else { [profile.since, last.map(|t| t - SYNC_MARGIN_SECS)].into_iter().flatten().max() };
    let before = files.len();
    if let Some(c) = cutoff {
        let retry: std::collections::HashSet<&str> = profile.retry.iter().map(String::as_str).collect();
        files.retain(|f| f.mtime >= c || (retry.contains(f.path.as_str()) && profile.since.is_none_or(|s| f.mtime >= s)));
    }
    let skipped_older = before - files.len();
    // Newest first, so an interrupted first sync has already brought in the recent photos.
    files.sort_by_key(|f| std::cmp::Reverse(f.mtime));
    let import = ingest::import_remote(conn, library, source_id, files, &|remote, dest| dev.pull(remote, dest), cancel, progress)?;
    set_retry(conn, source_id, &import)?;
    // The chat database goes last so it is at least as new as the media; a problem here never fails the sync.
    let whatsapp_db = if import.cancelled || !profile.roots.iter().any(|r| r.enabled && r.id.starts_with("whatsapp")) { None } else { fetch_wa_database(dev, library, source_id).ok().flatten() };
    Ok(SyncSummary { import, roots, skipped_older, cutoff, whatsapp_db })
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
        sync(conn, lib, id, p, false, &AtomicBool::new(false), &mut |_| {}).unwrap()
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
        let wa = "5 1 /sdcard/WhatsApp/Media/WhatsApp Images/a.jpg\n9 1 /sdcard/WhatsApp/Media/WhatsApp Backup Excluded Stickers/x=.webp";
        assert_eq!(parse_stat_lines(wa, "/sdcard/WhatsApp/Media").len(), 1, "sticker-pack zips are not pictures");
        assert_eq!(parse_sd_volumes("emulated\nABCD-1234\nself\nnope-zzzz\n"), ["ABCD-1234"]);
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }

    /// Needs a phone with USB debugging: `PAS_TEST_ADB_SERIAL=… cargo test real_phone_wa -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_phone_wa_database() {
        let serial = std::env::var("PAS_TEST_ADB_SERIAL").expect("PAS_TEST_ADB_SERIAL");
        let adb = Adb { bin: find_adb().unwrap(), serial };
        let lib = TempDir::new().unwrap();
        let r = fetch_wa_database(&adb, lib.path(), 1).unwrap();
        println!("{r:?}");
        assert!(r.is_some());
    }

    #[test]
    fn mtp_phones_are_found_and_merged_with_adb() {
        let gio = "Drive(0): Pixel 8\n  Volume(0): Pixel 8\n    activation_root=mtp://Google_Pixel_8_0A00TESTPIXEL8/\nMount(0): Pixel 8 -> mtp://Google_Pixel_8_0A00TESTPIXEL8/\n";
        let m = parse_mtp_uris(gio);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].serial.as_str(), m[0].model.as_deref(), m[0].transport.as_str()), ("0A00TESTPIXEL8", Some("Google Pixel 8"), "mtp"));
        assert!(parse_mtp_uris("Drive(0): Disk\n  activation_root=file:///media/x\n").is_empty());
        let adb = vec![Found { serial: "0A00TESTPIXEL8".into(), state: "device".into(), model: None, transport: "adb".into() }];
        assert_eq!(merge_found(adb.clone(), m.clone())[0].transport, "adb", "adb wins");
        let unauth = vec![Found { state: "unauthorized".into(), ..adb[0].clone() }];
        let merged = merge_found(unauth, m.clone());
        assert_eq!((merged.len(), merged[0].transport.as_str()), (1, "mtp"), "file transfer is the fallback when debugging is not allowed");
        assert_eq!(merge_found(vec![], m).len(), 1);
    }

    #[test]
    fn the_test_reads_a_file_and_knows_the_backup_kind() {
        let dev = TempDir::new().unwrap();
        let phone = FolderPhone { base: dev.path().to_path_buf() };
        let roots = [root("camera", "Camera", "/sdcard/DCIM", true), root("wa", "WhatsApp", WA_MODERN, true), root("off", "Off", "/sdcard/Off", false)];
        assert!(test_phone(&roots, &phone).unwrap().read.is_none());
        jpeg(&dev.path().join("sdcard/DCIM/Camera/a.jpg"), 1);
        let t = test_phone(&roots, &phone).unwrap();
        assert_eq!((t.read, t.roots.len(), t.roots[0].files, t.roots[1].missing), (Some(true), 2, 1, true));
        assert!(find_wa_backup(&phone).is_none());
        let db = dev.path().join("sdcard/WhatsApp/Databases");
        fs::create_dir_all(&db).unwrap();
        fs::write(db.join("msgstore.db.crypt14"), b"x").unwrap();
        assert!(!find_wa_backup(&phone).unwrap().end_to_end);
        fs::remove_file(db.join("msgstore.db.crypt14")).unwrap();
        fs::write(db.join("msgstore.db.crypt15"), b"x").unwrap();
        assert!(find_wa_backup(&phone).unwrap().end_to_end);
    }

    #[test]
    fn an_mtp_folder_looks_like_a_phone() {
        let (dev, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let storage = dev.path().join("Internal storage");
        aged(&storage.join("DCIM/Camera/a.jpg"), 1, 1);
        aged(&storage.join("DCIM/Camera/old.jpg"), 2, 300);
        jpeg(&storage.join("Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/IMG-1-WA0001.jpg"), 3);
        fs::create_dir_all(dev.path().join("SD card/DCIM")).unwrap();
        assert_eq!(MtpPhone::storage_in(dev.path()), Some(storage.clone()), "the storage that holds DCIM or Android is the main one");
        let phone_fs = MtpPhone { storage };
        assert!(phone_fs.list_files("/storage/ABCD-1234/DCIM").unwrap().is_none(), "SD cards are not reachable");
        let mut conn = db::open_in_memory().unwrap();
        let id = register(&conn, "P1", "Pixel", None, &default_profile("samsung", &[])).unwrap();
        let s = sync(&mut conn, lib.path(), id, &phone_fs, false, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(s.import.new_assets, 3);
        // Same paths as adb would give, so a later adb sync stat-skips them.
        let p: String = conn.query_row("SELECT source_path FROM occurrences WHERE source_path LIKE '%a.jpg'", [], |r| r.get(0)).unwrap();
        assert_eq!(p, "/sdcard/DCIM/Camera/a.jpg");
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
        let id = phone(&conn, "Galaxy", "S1", "samsung");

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
        let s = sync(&mut conn, lib.path(), id, &phone_fs, false, &cancel, &mut |p| {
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
        let err = sync(&mut conn, lib.path(), id, &FolderPhone { base: dev.path().into() }, false, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
        assert!(err.to_string().contains("None of the chosen folders"));
    }

    fn aged(path: &Path, seed: u8, days_ago: u64) {
        jpeg(path, seed);
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days_ago * 86400);
        fs::File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn only_newer_files_are_synced() {
        let (dev, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        aged(&dev.path().join("sdcard/DCIM/Camera/old.jpg"), 1, 400);
        aged(&dev.path().join("sdcard/DCIM/Camera/mid.jpg"), 2, 100);
        aged(&dev.path().join("sdcard/DCIM/Camera/new.jpg"), 3, 1);
        let p = FolderPhone { base: dev.path().into() };
        let mut conn = db::open_in_memory().unwrap();
        let id = phone(&conn, "Galaxy", "S1", "samsung");
        // The user's date: nothing older than 200 days.
        let since = (std::time::SystemTime::now() - std::time::Duration::from_secs(200 * 86400)).duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
        set_since(&conn, id, Some(since)).unwrap();
        assert_eq!(list(&conn, &[]).unwrap()[0].since, Some(since));
        let s = run(&mut conn, lib.path(), id, &p);
        assert_eq!((s.import.new_assets, s.skipped_older), (2, 1));
        // After a finished sync the last-sync time (minus margin) takes over: the 100-day-old file is no longer looked at.
        aged(&dev.path().join("sdcard/DCIM/Camera/later.jpg"), 4, 0);
        let s = run(&mut conn, lib.path(), id, &p);
        assert_eq!((s.import.new_assets, s.skipped_older), (1, 2), "old and mid are skipped; new is inside the margin and already known");
        // "Sync everything" ignores both limits.
        set_since(&conn, id, None).unwrap();
        let s = sync(&mut conn, lib.path(), id, &p, true, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!((s.import.new_assets, s.skipped_older, s.cutoff), (1, 0, None));
        assert_eq!(count(&conn, "assets"), 4);
        // Choosing which folders to sync keeps the date.
        set_since(&conn, id, Some(5)).unwrap();
        set_roots(&conn, id, vec![root("x", "Camera", "/sdcard/DCIM/Camera", true)]).unwrap();
        assert_eq!(list(&conn, &[]).unwrap()[0].since, Some(5));
    }

    #[test]
    fn the_current_whatsapp_backup_wins_a_tie_in_any_order() {
        struct Listed(Vec<(&'static str, i64)>);
        impl DeviceConnector for Listed {
            fn list_files(&self, root: &str) -> Result<Option<Vec<RemoteFile>>> {
                let lines: String = self.0.iter().map(|(n, t)| format!("5 {t} {root}/{n}\n")).collect();
                Ok((root == WA_DB_DIRS[0]).then(|| parse_stat_lines(&lines, root)))
            }
            fn pull(&self, _: &str, _: &Path) -> Result<()> {
                unreachable!()
            }
        }
        let (now, old) = ("msgstore.db.crypt15", "msgstore-2024-01-01.1.db.crypt14");
        for (files, want) in [(vec![(now, 7), (old, 7)], now), (vec![(old, 7), (now, 7)], now), (vec![(now, 7), (old, 8)], old)] {
            assert!(newest_wa_backup(&Listed(files)).unwrap().path.ends_with(want));
        }
    }

    #[test]
    fn the_whatsapp_database_is_pulled_once_and_again_when_it_changes() {
        let (dev, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        aged(&dev.path().join("sdcard/Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/IMG-20240101-WA0001.jpg"), 1, 1);
        let dir = dev.path().join("sdcard/Android/media/com.whatsapp/WhatsApp/Databases");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("msgstore-2024-01-01.1.db.crypt14"), b"older").unwrap();
        fs::write(dir.join("msgstore.db.crypt15"), b"current backup").unwrap();
        fs::write(dir.join("wa.db.crypt15"), b"not the messages").unwrap();
        fs::write(dir.join("msgstore-increment-2.db.crypt15"), b"tiny delta").unwrap();
        let p = FolderPhone { base: dev.path().into() };
        let mut conn = db::open_in_memory().unwrap();
        let id = phone(&conn, "Pixel", "P1", "google");
        let s = run(&mut conn, lib.path(), id, &p);
        let r = s.whatsapp_db.expect("pulled");
        assert!(r.pulled && r.name == "msgstore.db.crypt15" && r.size == 14);
        assert_eq!(fs::read(&r.local_path).unwrap(), b"current backup");
        assert_eq!(read_wa_db_report(lib.path(), id).unwrap().local_path, r.local_path);
        // Unchanged on the phone: nothing is copied again.
        let again = fetch_wa_database(&p, lib.path(), id).unwrap().unwrap();
        assert!(!again.pulled);
        // WhatsApp wrote a new backup.
        fs::write(dir.join("msgstore.db.crypt15"), b"a newer, longer backup").unwrap();
        let third = fetch_wa_database(&p, lib.path(), id).unwrap().unwrap();
        assert!(third.pulled);
        assert_eq!(fs::read(&third.local_path).unwrap(), b"a newer, longer backup");
        // A phone with WhatsApp media switched off, or no backups, just has none.
        let none = TempDir::new().unwrap();
        assert!(fetch_wa_database(&FolderPhone { base: none.path().into() }, lib.path(), id).unwrap().is_none());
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
        let found = [Found { serial: "G1".into(), state: "device".into(), model: Some("SM".into()), transport: "adb".into() }, Found { serial: "NEW".into(), state: "unauthorized".into(), model: None, transport: "adb".into() }];
        let l = list(&conn, &found).unwrap();
        let g = l.iter().find(|d| d.name == "Alex's Galaxy").unwrap();
        assert_eq!((g.state.as_str(), g.roots.len()), ("ready", 1));
        assert_eq!(l.iter().find(|d| d.serial == "P1").unwrap().state, "disconnected");
        let n = l.iter().find(|d| d.serial == "NEW").unwrap();
        assert!(!n.registered && n.state == "unauthorized");
    }

    /// A phone whose cable comes loose: every copy fails while `broken` is set.
    struct Loose<'a>(&'a FolderPhone, bool);
    impl DeviceConnector for Loose<'_> {
        fn list_files(&self, root: &str) -> Result<Option<Vec<RemoteFile>>> { self.0.list_files(root) }
        fn pull(&self, remote: &str, dest: &Path) -> Result<()> { if self.1 { bail!("device not found") } else { self.0.pull(remote, dest) } }
    }

    #[test]
    fn files_that_failed_are_retried_even_if_they_are_old() {
        let (base, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let p = FolderPhone { base: base.path().to_path_buf() };
        let mut conn = db::open_in_memory().unwrap();
        let id = phone(&conn, "Galaxy", "S1", "samsung");
        let file = base.path().join("sdcard/DCIM/Camera/old.jpg");
        jpeg(&file, 7);
        // far older than the three-day margin
        fs::File::options().write(true).open(&file).unwrap().set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)).unwrap();
        let go = |conn: &mut Connection, broken: bool| sync(conn, lib.path(), id, &Loose(&p, broken), false, &AtomicBool::new(false), &mut |_| {}).unwrap();

        assert_eq!(go(&mut conn, true).import.failed, 1);
        let s = go(&mut conn, false);
        assert_eq!((s.import.new_assets, s.skipped_older), (1, 0), "the next sync picks it up");
        let s = go(&mut conn, false);
        assert_eq!((s.import.discovered, s.skipped_older), (0, 1), "and after that it is old news");
    }
}
