//! Google Photos via Takeout (plan 6.7). Exports arrive as zips (or an extracted folder) in a local inbox, usually put
//! there by an rclone timer. The JSON sidecar next to each photo is the truth for date, location and favorite.
//!
//! Everything goes through the normal ingest, so it dedupes against WhatsApp copies and phone imports, and a second
//! export adds only what is new.

use crate::ingest::{self, RemoteFile, Sidecar, Summary};
use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

// ---------- sidecars ----------

pub fn parse_sidecar(bytes: &[u8]) -> Option<Sidecar> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let num = |x: &serde_json::Value| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64());
    let taken_utc = v["photoTakenTime"]["timestamp"].as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| v["photoTakenTime"]["timestamp"].as_i64()).filter(|t| *t > 0);
    // 0,0 is how Google writes "no location"
    let geo = ["geoData", "geoDataExif"].iter().find_map(|k| {
        let (lat, lon) = (num(&v[*k]["latitude"])?, num(&v[*k]["longitude"])?);
        (lat != 0.0 || lon != 0.0).then_some((lat, lon))
    });
    Some(Sidecar { taken_utc, lat: geo.map(|g| g.0), lon: geo.map(|g| g.1), favorite: v["favorited"].as_bool().unwrap_or(false) })
}

fn split_dir(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// "IMG_1(2)" → ("IMG_1", Some(2))
fn split_dup(stem: &str) -> (&str, Option<u32>) {
    if let Some(open) = stem.rfind('(') {
        if let Some(n) = stem[open + 1..].strip_suffix(')').and_then(|d| d.parse::<u32>().ok()) {
            return (&stem[..open], Some(n));
        }
    }
    (stem, None)
}

/// Does the sidecar `jcore` (its file name minus ".json" and any "(N)") describe the media title `t`?
/// Google writes `t.json` (older exports) or `t.supplemental-metadata.json`, cut to 46 characters when too long.
fn core_matches(jcore: &str, t: &str) -> bool {
    const SUFFIX: &str = "supplemental-metadata";
    if jcore == t {
        return true;
    }
    if let Some(rest) = jcore.strip_prefix(t).and_then(|r| r.strip_prefix('.')) {
        if SUFFIX.starts_with(rest) {
            return true;
        }
    }
    jcore.chars().count() == 46 && t.starts_with(jcore)
}

/// Since 2025 Google names sidecars `photo.jpg.supplemental-metadata.json`; long names get the suffix cut short
/// (`.supplemental-metad`). Take it off so the rest matches like the old `photo.jpg.json`.
fn strip_supplemental(core: &str) -> &str {
    const FULL: &str = ".supplemental-metadata";
    match core.rfind(".s") {
        Some(i) if FULL.starts_with(&core[i..]) => &core[..i],
        _ => core,
    }
}

/// Find the JSON sidecar for a media file. Handles the three awkward cases: truncated names, "(1)" copies
/// (media `a(1).jpg` has sidecar `a.jpg(1).json`), and `-edited` copies (they share the original's sidecar).
pub fn match_sidecar(media: &str, jsons: &HashSet<String>) -> Option<String> {
    let (dir, name) = split_dir(media);
    let (stem, ext) = match name.rfind('.') {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    let mut titles: Vec<(String, Option<u32>)> = vec![(name.to_string(), None)];
    let (core, n) = split_dup(stem);
    if n.is_some() {
        titles.push((format!("{core}{ext}"), n));
    }
    if let Some(orig) = core.strip_suffix("-edited") {
        titles.push((format!("{orig}{ext}"), n));
    }
    for (t, want) in titles {
        for j in jsons {
            let (jdir, jname) = split_dir(j);
            if jdir != dir {
                continue;
            }
            let Some(jstem) = jname.strip_suffix(".json") else { continue };
            let (jcore, jn) = split_dup(jstem);
            let jcore = strip_supplemental(jcore);
            if jn == want && core_matches(jcore, &t) {
                return Some(j.clone());
            }
        }
    }
    None
}

/// Trash is deleted media; everything else (including Archive) is the user's photos.
pub fn is_junk(path: &str) -> bool {
    path.split('/').any(|c| c.eq_ignore_ascii_case("Trash") || c.eq_ignore_ascii_case("Bin"))
}

// ---------- archives ----------

#[derive(Debug, Clone)]
pub struct ArchEntry {
    pub path: String,
    pub size: u64,
    pub mtime: i64,
}

pub trait Archive: Send + Sync {
    fn entries(&self) -> Result<Vec<ArchEntry>>;
    fn read(&self, path: &str) -> Result<Vec<u8>>;
    fn extract(&self, path: &str, dest: &Path) -> Result<()>;
}

pub struct ZipSource {
    zip: Mutex<zip::ZipArchive<File>>,
    index: HashMap<String, usize>,
}

impl ZipSource {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let mut zip = zip::ZipArchive::new(file).with_context(|| format!("{} is not a complete zip yet", path.display()))?;
        let mut index = HashMap::new();
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i)?;
            if !f.is_dir() {
                index.insert(String::from_utf8_lossy(f.name_raw()).into_owned(), i);
            }
        }
        Ok(Self { zip: Mutex::new(zip), index })
    }
}

fn dos_time(t: Option<zip::DateTime>) -> i64 {
    t.and_then(|t| {
        chrono::NaiveDate::from_ymd_opt(t.year() as i32, t.month() as u32, t.day() as u32)?.and_hms_opt(t.hour() as u32, t.minute() as u32, t.second() as u32)
    })
    .map(|d| d.and_utc().timestamp())
    .unwrap_or(0)
}

impl Archive for ZipSource {
    fn entries(&self) -> Result<Vec<ArchEntry>> {
        let mut zip = self.zip.lock().unwrap();
        let mut out = vec![];
        for (path, &i) in &self.index {
            let f = zip.by_index_raw(i)?;
            out.push(ArchEntry { path: path.clone(), size: f.size(), mtime: dos_time(f.last_modified()) });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        let i = *self.index.get(path).context("not in this zip")?;
        let mut f = self.zip.lock().unwrap().by_index(i)?.take(8 << 20).bytes().collect::<std::io::Result<Vec<u8>>>()?;
        f.shrink_to_fit();
        Ok(f)
    }
    fn extract(&self, path: &str, dest: &Path) -> Result<()> {
        let i = *self.index.get(path).context("not in this zip")?;
        let mut zip = self.zip.lock().unwrap();
        let mut f = zip.by_index(i)?;
        std::io::copy(&mut f, &mut File::create(dest)?)?;
        Ok(())
    }
}

use std::io::Read;

/// An export that was already extracted: paths read as `<folder name>/…`, like inside a zip.
pub struct DirSource {
    root: PathBuf,
    name: String,
}

impl DirSource {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }
    }
    fn local(&self, path: &str) -> PathBuf {
        self.root.join(path.strip_prefix(&format!("{}/", self.name)).unwrap_or(path))
    }
}

impl Archive for DirSource {
    fn entries(&self) -> Result<Vec<ArchEntry>> {
        let mut out = vec![];
        for e in WalkDir::new(&self.root).follow_links(false).into_iter().filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()) {
            let md = e.metadata()?;
            let rel = e.path().strip_prefix(&self.root)?.to_string_lossy().replace('\\', "/");
            out.push(ArchEntry { path: format!("{}/{rel}", self.name), size: md.len(), mtime: md.modified()?.duration_since(UNIX_EPOCH)?.as_secs() as i64 });
        }
        Ok(out)
    }
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.local(path))?)
    }
    fn extract(&self, path: &str, dest: &Path) -> Result<()> {
        std::fs::copy(self.local(path), dest)?;
        Ok(())
    }
}

// ---------- import ----------

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeoutSummary {
    #[serde(flatten)]
    pub import: Summary,
    pub archives: usize,
    /// Photos and videos that found their JSON sidecar, and those that did not (they still import, from their own metadata).
    pub with_sidecar: usize,
    pub without_sidecar: usize,
    pub skipped_trash: usize,
    pub favorites: usize,
}

pub fn import(
    conn: &mut Connection,
    library: &Path,
    archives: &[Box<dyn Archive>],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(ingest::Progress),
) -> Result<TakeoutSummary> {
    let mut out = TakeoutSummary { archives: archives.len(), ..Default::default() };
    // Pass 1: every sidecar from every part. A photo and its JSON can sit in different zips of one export.
    let mut sidecars: HashMap<String, Sidecar> = HashMap::new();
    let mut listing: Vec<(usize, ArchEntry)> = vec![];
    for (ai, a) in archives.iter().enumerate() {
        for e in a.entries()? {
            if e.path.to_ascii_lowercase().ends_with(".json") {
                if let Some(sc) = a.read(&e.path).ok().and_then(|b| parse_sidecar(&b)) {
                    sidecars.entry(e.path.clone()).or_insert(sc);
                }
            } else if crate::meta::kind_of(Path::new(&e.path)).is_some() {
                if is_junk(&e.path) {
                    out.skipped_trash += 1;
                } else {
                    listing.push((ai, e));
                }
            }
        }
    }
    // By folder: a sidecar is always next to its photo, and a large export has tens of thousands of them.
    let mut json_names: HashMap<String, HashSet<String>> = HashMap::new();
    for j in sidecars.keys() {
        json_names.entry(split_dir(j).0.to_string()).or_default().insert(j.clone());
    }
    // Pass 2: pair each media file with its sidecar, once per internal path (a second part may repeat it).
    let mut owner: HashMap<String, usize> = HashMap::new();
    let mut files: Vec<RemoteFile> = vec![];
    for (ai, e) in listing {
        if owner.contains_key(&e.path) {
            continue;
        }
        let sc = json_names.get(split_dir(&e.path).0).and_then(|js| match_sidecar(&e.path, js)).and_then(|j| sidecars.get(&j).cloned());
        if sc.is_some() { out.with_sidecar += 1 } else { out.without_sidecar += 1 }
        owner.insert(e.path.clone(), ai);
        files.push(RemoteFile { path: e.path, size: e.size, mtime: e.mtime, sidecar: sc });
    }
    out.favorites = files.iter().filter(|f| f.sidecar.as_ref().is_some_and(|s| s.favorite)).count();
    let source_id = {
        conn.execute("INSERT OR IGNORE INTO sources (kind, name) VALUES ('takeout', 'Google Photos')", [])?;
        conn.query_row("SELECT id FROM sources WHERE kind = 'takeout' AND name = 'Google Photos'", [], |r| r.get::<_, i64>(0))?
    };
    let pull = |remote: &str, dest: &Path| -> Result<()> {
        let ai = *owner.get(remote).context("unknown file")?;
        archives[ai].extract(remote, dest)
    };
    out.import = ingest::import_remote(conn, library, source_id, files, &pull, cancel, progress)?;
    Ok(out)
}

// ---------- the inbox ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub name: String,
    pub size: u64,
    pub mtime: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub name: String,
    /// "zip" or "folder"
    pub kind: String,
    pub size: u64,
    pub mtime: i64,
    /// Not modified for a minute: rclone or a browser has finished writing it.
    pub ready: bool,
    pub imported: bool,
}

pub fn scan_inbox(dir: &Path, done: &[Done], now: i64) -> Vec<InboxItem> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<InboxItem> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let md = e.metadata().ok()?;
            let mtime = md.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
            let kind = if md.is_file() && name.to_ascii_lowercase().ends_with(".zip") {
                "zip"
            } else if md.is_dir() && name.eq_ignore_ascii_case("takeout") {
                "folder"
            } else {
                return None;
            };
            let size = if md.is_file() { md.len() } else { 0 };
            let imported = done.iter().any(|d| d.name == name && d.size == size && d.mtime == mtime);
            Some(InboxItem { name, kind: kind.into(), size, mtime, ready: now - mtime >= 60, imported })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Open what is ready and not yet imported. Archives that fail to open are reported, not fatal.
pub fn open_pending(dir: &Path, items: &[InboxItem]) -> (Vec<(InboxItem, Box<dyn Archive>)>, Vec<String>) {
    let mut ok = vec![];
    let mut errors = vec![];
    for it in items.iter().filter(|i| i.ready && !i.imported) {
        let p = dir.join(&it.name);
        let a: Result<Box<dyn Archive>> = if it.kind == "zip" { ZipSource::open(&p).map(|z| Box::new(z) as Box<dyn Archive>) } else { Ok(Box::new(DirSource::new(&p))) };
        match a {
            Ok(a) => ok.push((it.clone(), a)),
            Err(e) => errors.push(format!("{}: {e:#}", it.name)),
        }
    }
    (ok, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use image::{ImageBuffer, Rgb};
    use std::io::Write;
    use tempfile::TempDir;

    fn set(names: &[&str]) -> HashSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn newer_supplemental_metadata_sidecars_match() {
        let jsons: HashSet<String> = [
            "Takeout/Google Photos/Photos from 2026/PXL_20261128_163047404.jpg.supplemental-metadata.json",
            "Takeout/Google Photos/Photos from 2026/PXL_20261129_060446439.MP.jpg.supplemental-metadata.json",
            "Takeout/Google Photos/Photos from 2026/PXL_20250209_132026933.MP~2.jpg.supplemental-metadata.json",
            "Takeout/Google Photos/Photos from 2026/a.jpg.supplemental-metadata(1).json",
            "Takeout/Google Photos/Photos from 2026/a_very_long_file_name_that_overflows_the_limit_x.jpg.supplemental-metad.json",
        ].into_iter().map(String::from).collect();
        let m = |n: &str| match_sidecar(&format!("Takeout/Google Photos/Photos from 2026/{n}"), &jsons).map(|j| j.rsplit('/').next().unwrap().to_string());
        assert!(m("PXL_20261128_163047404.jpg").is_some());
        assert!(m("PXL_20261129_060446439.MP.jpg").is_some());
        assert!(m("PXL_20250209_132026933.MP~2.jpg").is_some());
        assert!(m("a(1).jpg").is_some(), "duplicate numbering still works");
        assert!(m("a_very_long_file_name_that_overflows_the_limit_x.jpg").is_some(), "a cut-short suffix matches");
        assert!(m("unrelated.jpg").is_none());
    }

    #[test]
    fn sidecar_name_corpus() {
        let d = "Takeout/Google Photos/Photos from 2024/";
        let p = |n: &str| format!("{d}{n}");
        let cases: Vec<(&str, Vec<&str>, Option<&str>)> = vec![
            ("IMG_1234.jpg", vec!["IMG_1234.jpg.json"], Some("IMG_1234.jpg.json")),
            ("IMG_1234.jpg", vec!["IMG_1234.jpg.supplemental-metadata.json"], Some("IMG_1234.jpg.supplemental-metadata.json")),
            ("IMG_1234.jpg", vec!["IMG_1234.jpg.supplemental-metad.json"], Some("IMG_1234.jpg.supplemental-metad.json")),
            ("IMG_1234.jpg", vec!["IMG_1234.jpg.s.json"], Some("IMG_1234.jpg.s.json")),
            ("IMG_1234.jpg", vec!["IMG_1235.jpg.json", "IMG_12345.jpg.json"], None),
            ("PXL_20240101_100000000.jpg", vec!["PXL_20240101_100000000.jpg.supplemental-metadata.json"], Some("PXL_20240101_100000000.jpg.supplemental-metadata.json")),
            // copies: a(1).jpg ↔ a.jpg(1).json, and the original keeps its own
            ("IMG_1234(1).jpg", vec!["IMG_1234.jpg.json", "IMG_1234.jpg(1).json"], Some("IMG_1234.jpg(1).json")),
            ("IMG_1234(1).jpg", vec!["IMG_1234.jpg.supplemental-metadata.json", "IMG_1234.jpg.supplemental-metadata(1).json"], Some("IMG_1234.jpg.supplemental-metadata(1).json")),
            ("IMG_1234.jpg", vec!["IMG_1234.jpg.json", "IMG_1234.jpg(1).json"], Some("IMG_1234.jpg.json")),
            // edited copies share the original's sidecar
            ("IMG_1234-edited.jpg", vec!["IMG_1234.jpg.json"], Some("IMG_1234.jpg.json")),
            ("IMG_1234-edited.jpg", vec!["IMG_1234.jpg.supplemental-metadata.json"], Some("IMG_1234.jpg.supplemental-metadata.json")),
            // a long title is cut at 46 characters, supplemental suffix and all
            ("PXL_20240101_100000000.NIGHT.MOTION.jpg", vec!["PXL_20240101_100000000.NIGHT.MOTION.jpg.suppl.json"], Some("PXL_20240101_100000000.NIGHT.MOTION.jpg.suppl.json")),
            ("A very long holiday photo name that keeps going on.jpg", vec!["A very long holiday photo name that keeps goin.json"], Some("A very long holiday photo name that keeps goin.json")),
            ("no-sidecar.jpg", vec![], None),
        ];
        for (media, jsons, want) in cases {
            let js: HashSet<String> = jsons.iter().map(|j| p(j)).collect();
            assert_eq!(match_sidecar(&p(media), &js), want.map(|w| p(w)), "{media} vs {jsons:?}");
        }
        // sidecars only count in the same folder
        assert_eq!(match_sidecar("a/IMG.jpg", &set(&["b/IMG.jpg.json"])), None);
    }

    #[test]
    fn parses_sidecar_fields() {
        let j = br#"{"title":"a.jpg","photoTakenTime":{"timestamp":"1704110400","formatted":"x"},"geoData":{"latitude":38.72,"longitude":-9.14,"altitude":1.0},"favorited":true}"#;
        let s = parse_sidecar(j).unwrap();
        assert_eq!((s.taken_utc, s.lat, s.lon, s.favorite), (Some(1_704_110_400), Some(38.72), Some(-9.14), true));
        let none = parse_sidecar(br#"{"photoTakenTime":{"timestamp":"5"},"geoData":{"latitude":0.0,"longitude":0.0},"geoDataExif":{"latitude":47.0,"longitude":8.0}}"#).unwrap();
        assert_eq!((none.lat, none.lon, none.favorite), (Some(47.0), Some(8.0), false), "0,0 means none, so the EXIF-derived copy is used");
        assert_eq!(parse_sidecar(br#"{"geoData":{"latitude":0,"longitude":0}}"#).unwrap().lat, None);
        assert!(parse_sidecar(b"not json").is_none());
        assert!(is_junk("Takeout/Google Photos/Trash/x.jpg") && !is_junk("Takeout/Google Photos/Archive/x.jpg") && !is_junk("Takeout/Google Photos/Trashcan trip/x.jpg"));
    }

    fn jpeg_bytes(seed: u8) -> Vec<u8> {
        let img: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_fn(64, 48, |x, y| Rgb([seed, (x * 3) as u8, (y * 5) as u8]));
        let mut b = std::io::Cursor::new(vec![]);
        img.write_to(&mut b, image::ImageFormat::Jpeg).unwrap();
        b.into_inner()
    }

    fn sidecar_json(title: &str, ts: i64, geo: Option<(f64, f64)>, fav: bool) -> Vec<u8> {
        let (la, lo) = geo.unwrap_or((0.0, 0.0));
        format!(r#"{{"title":"{title}","photoTakenTime":{{"timestamp":"{ts}"}},"geoData":{{"latitude":{la},"longitude":{lo}}},"favorited":{fav}}}"#).into_bytes()
    }

    fn write_zip(path: &Path, files: &[(&str, Vec<u8>)]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    const G: &str = "Takeout/Google Photos";
    const T: i64 = 1_704_110_400; // 2024-01-01 12:00 UTC

    fn run(conn: &mut Connection, lib: &Path, zips: &[PathBuf]) -> TakeoutSummary {
        let a: Vec<Box<dyn Archive>> = zips.iter().map(|z| Box::new(ZipSource::open(z).unwrap()) as Box<dyn Archive>).collect();
        import(conn, lib, &a, &AtomicBool::new(false), &mut |_| {}).unwrap()
    }

    #[test]
    fn imports_dates_gps_and_favorites_from_sidecars() {
        let (dir, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let zip = dir.path().join("takeout-1-001.zip");
        write_zip(&zip, &[
            (&format!("{G}/Photos from 2024/PXL_a.jpg"), jpeg_bytes(1)), // no EXIF, no date in the name: only the sidecar knows
            (&format!("{G}/Photos from 2024/PXL_a.jpg.supplemental-metadata.json"), sidecar_json("PXL_a.jpg", T, Some((38.72, -9.14)), true)),
            (&format!("{G}/Photos from 2024/plain.jpg"), jpeg_bytes(2)),
            (&format!("{G}/Photos from 2024/plain.jpg.json"), sidecar_json("plain.jpg", T + 86_400 * 3, None, false)),
            (&format!("{G}/Photos from 2024/orphan.jpg"), jpeg_bytes(3)), // no sidecar at all
            (&format!("{G}/Trash/deleted.jpg"), jpeg_bytes(4)),
            (&format!("{G}/Photos from 2024/PXL_a.MP"), vec![0; 10]), // motion half: not a photo or video we know
            (&format!("{G}/Photos from 2024/metadata.json"), b"{}".to_vec()),
        ]);
        let mut conn = db::open_in_memory().unwrap();
        let s = run(&mut conn, lib.path(), &[zip]);
        assert_eq!((s.import.new_assets, s.import.failed, s.with_sidecar, s.without_sidecar, s.skipped_trash, s.favorites), (3, 0, 2, 1, 1, 1));

        let row = |name: &str| -> (i64, i64, Option<f64>, Option<String>, i64, String) {
            conn.query_row(
                "SELECT taken_at_utc, utc_offset_min, lat, geo_source, is_favorite, taken_at_source FROM assets WHERE path LIKE ?1",
                [format!("%{name}")], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            ).unwrap()
        };
        let a = row("PXL_a.jpg");
        assert_eq!((a.0, a.2, a.3.as_deref(), a.4, a.5.as_str()), (T, Some(38.72), Some("takeout"), 1, "exif"));
        let p = row("plain.jpg");
        assert_eq!((p.0, p.2, p.4), (T + 86_400 * 3, None, 0));
        let o = row("orphan.jpg");
        assert_eq!(o.5, "mtime", "without a sidecar the normal date rules apply");
        let source: String = conn.query_row("SELECT s.kind FROM occurrences o JOIN sources s ON s.id = o.source_id LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(source, "takeout");
    }

    #[test]
    fn a_second_export_adds_only_new_items_whatever_the_zip_is_called() {
        let (dir, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let (a, b) = (dir.path().join("takeout-20260101-001.zip"), dir.path().join("takeout-20260301-001.zip"));
        let first = vec![
            (format!("{G}/Photos from 2024/one.jpg"), jpeg_bytes(10)),
            (format!("{G}/Photos from 2024/one.jpg.json"), sidecar_json("one.jpg", T, None, false)),
        ];
        let f: Vec<(&str, Vec<u8>)> = first.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
        write_zip(&a, &f);
        let mut second = f.clone();
        let two = format!("{G}/Photos from 2024/two.jpg");
        second.push((&two, jpeg_bytes(11)));
        write_zip(&b, &second);
        let mut conn = db::open_in_memory().unwrap();
        assert_eq!(run(&mut conn, lib.path(), &[a]).import.new_assets, 1);
        // the zip entry times are rewritten by the second zip, so size alone decides; same bytes → same content either way
        let s = run(&mut conn, lib.path(), &[b]);
        assert_eq!(s.import.new_assets, 1, "only two.jpg is new");
        assert_eq!(s.import.skipped_unchanged + s.import.already_in_library, 1);
        let n: i64 = conn.query_row("SELECT count(*) FROM assets", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn sidecar_in_another_part_still_applies() {
        let (dir, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let (p1, p2) = (dir.path().join("takeout-001.zip"), dir.path().join("takeout-002.zip"));
        write_zip(&p1, &[(&format!("{G}/Photos from 2024/split.jpg"), jpeg_bytes(20))]);
        write_zip(&p2, &[(&format!("{G}/Photos from 2024/split.jpg.json"), sidecar_json("split.jpg", T, None, true))]);
        let mut conn = db::open_in_memory().unwrap();
        let s = run(&mut conn, lib.path(), &[p1, p2]);
        assert_eq!((s.import.new_assets, s.favorites), (1, 1));
        let (taken, fav): (i64, i64) = conn.query_row("SELECT taken_at_utc, is_favorite FROM assets", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((taken, fav), (T, 1));
    }

    #[test]
    fn a_copy_without_sidecar_does_not_pin_the_date_of_a_copy_with_one() {
        let (dir, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let (p1, p2) = (dir.path().join("takeout-001.zip"), dir.path().join("takeout-002.zip"));
        let bytes = jpeg_bytes(40);
        // year-folder copy first and without a sidecar, album copy second with one
        write_zip(&p1, &[(&format!("{G}/Photos from 2024/same.jpg"), bytes.clone())]);
        write_zip(&p2, &[(&format!("{G}/Album/same.jpg"), bytes), (&format!("{G}/Album/same.jpg.json"), sidecar_json("same.jpg", T, None, false))]);
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, lib.path(), &[p1, p2]);
        let (n, taken): (i64, i64) = conn.query_row("SELECT count(*), max(taken_at_utc) FROM assets", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((n, taken), (1, T), "one asset, dated by the sidecar rather than the zip's file time");
    }

    #[test]
    fn google_favorites_and_location_enrich_a_photo_already_in_the_library() {
        let (dir, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        // the same bytes arrive first from a phone (no location, not a favorite), then from Takeout
        let bytes = jpeg_bytes(30);
        let phone = dir.path().join("phone");
        std::fs::create_dir_all(&phone).unwrap();
        std::fs::write(phone.join("IMG_20240101_120000.jpg"), &bytes).unwrap();
        let mut conn = db::open_in_memory().unwrap();
        ingest::import_folder(&mut conn, lib.path(), &phone, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let zip = dir.path().join("t.zip");
        write_zip(&zip, &[(&format!("{G}/Photos from 2024/IMG_20240101_120000.jpg"), bytes), (&format!("{G}/Photos from 2024/IMG_20240101_120000.jpg.json"), sidecar_json("x", T, Some((38.7, -9.1)), true))]);
        let s = run(&mut conn, lib.path(), &[zip]);
        assert_eq!((s.import.new_assets, s.import.already_in_library), (0, 1));
        let (fav, lat, geo, occ): (i64, Option<f64>, Option<String>, i64) = conn
            .query_row("SELECT is_favorite, lat, geo_source, (SELECT count(*) FROM occurrences) FROM assets", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap();
        assert_eq!((fav, lat, geo.as_deref(), occ), (1, Some(38.7), Some("takeout"), 2));
    }

    #[test]
    fn an_extracted_folder_works_like_a_zip() {
        let (dir, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let root = dir.path().join("Takeout");
        let d = root.join("Google Photos/Photos from 2024");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("x.jpg"), jpeg_bytes(40)).unwrap();
        std::fs::write(d.join("x.jpg.supplemental-metadata.json"), sidecar_json("x.jpg", T, None, true)).unwrap();
        let a: Vec<Box<dyn Archive>> = vec![Box::new(DirSource::new(&root))];
        let mut conn = db::open_in_memory().unwrap();
        let s = import(&mut conn, lib.path(), &a, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!((s.import.new_assets, s.favorites), (1, 1));
        let p: String = conn.query_row("SELECT source_path FROM occurrences", [], |r| r.get(0)).unwrap();
        assert_eq!(p, "Takeout/Google Photos/Photos from 2024/x.jpg");
    }

    #[test]
    fn inbox_scan_flags_unfinished_and_imported_archives() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("takeout-1.zip"), b"zip").unwrap();
        std::fs::write(dir.path().join("takeout-2.zip.partial"), b"x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::create_dir(dir.path().join("Takeout")).unwrap();
        let mt = std::fs::metadata(dir.path().join("takeout-1.zip")).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
        let items = scan_inbox(dir.path(), &[], mt + 5);
        assert_eq!(items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Takeout", "takeout-1.zip"]);
        assert!(items.iter().all(|i| !i.ready), "just written: still being copied");
        let later = scan_inbox(dir.path(), &[Done { name: "takeout-1.zip".into(), size: 3, mtime: mt }], mt + 120);
        let z = later.iter().find(|i| i.kind == "zip").unwrap();
        assert!(z.ready && z.imported);
        assert!(scan_inbox(&dir.path().join("missing"), &[], 0).is_empty());
        // a half-written zip is reported rather than crashing the run
        let (ok, errs) = open_pending(dir.path(), &scan_inbox(dir.path(), &[], mt + 120));
        assert_eq!(ok.len(), 1, "the extracted folder opens");
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("takeout-1.zip"));
    }
}
