//! Export: copy chosen originals into a .zip (a trip to send to someone, one person's photos, a selection).
//! Photos and videos are already compressed, so entries are stored, not deflated: fast, and no size surprise.

use anyhow::{Context, Result};
use rusqlite::Connection;
use std::collections::HashSet;
use std::io::{Seek, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::query::Filter;

/// Everything the export is about: explicit ids (a selection), or whatever a filter shows right now.
pub fn resolve_ids(conn: &Connection, ids: Option<Vec<i64>>, filter: Option<&Filter>) -> Result<Vec<i64>> {
    if let Some(ids) = ids {
        return Ok(ids);
    }
    let f = filter.context("Nothing to export")?;
    let (wh, args) = f.where_clause();
    let (_, order) = f.order();
    let mut st = conn.prepare(&format!("SELECT id FROM assets WHERE {wh} ORDER BY {order}"))?;
    let ids = st.query_map(rusqlite::params_from_iter(args), |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

#[derive(Debug, serde::Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExportSummary {
    pub files: usize,
    pub bytes: u64,
    pub missing: usize,
    pub path: String,
}

/// A file name that is safe inside a zip and not used yet: "IMG_1.jpg", then "IMG_1 (2).jpg".
fn unique(name: &str, used: &mut HashSet<String>) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let clean = if clean.trim().is_empty() { "file".to_string() } else { clean };
    let p = Path::new(&clean);
    let (stem, ext) = (p.file_stem().and_then(|s| s.to_str()).unwrap_or("file").to_string(), p.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default());
    let mut cand = clean.clone();
    let mut n = 2;
    while !used.insert(cand.to_lowercase()) {
        cand = format!("{stem} ({n}){ext}");
        n += 1;
    }
    cand
}

pub fn write_zip<W: Write + Seek>(conn: &Connection, library: &Path, ids: &[i64], out: W, cancel: &AtomicBool, progress: &mut dyn FnMut(usize, usize)) -> Result<(ExportSummary, bool)> {
    let mut zip = zip::ZipWriter::new(out);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    let mut used = HashSet::new();
    let mut s = ExportSummary::default();
    for (i, id) in ids.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Ok((s, true));
        }
        progress(i, ids.len());
        let rel: Option<String> = conn.query_row("SELECT path FROM assets WHERE id = ?1", [id], |r| r.get(0)).ok();
        let Some(rel) = rel else { s.missing += 1; continue };
        let Ok(mut f) = std::fs::File::open(library.join("originals").join(&rel)) else { s.missing += 1; continue };
        let name = unique(Path::new(&rel).file_name().and_then(|n| n.to_str()).unwrap_or("file"), &mut used);
        zip.start_file(name, opts)?;
        s.bytes += std::io::copy(&mut f, &mut zip)?;
        s.files += 1;
    }
    zip.finish()?;
    progress(ids.len(), ids.len());
    Ok((s, false))
}

/// "Trip to Rome" → "Trip to Rome.zip"; nothing that could leave the chosen folder.
pub fn zip_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control() && !"/\\:*?\"<>|".contains(*c)).collect();
    let n = n.trim().trim_matches('.').to_string();
    format!("{}.zip", if n.is_empty() { "Photos" } else { &n })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn zips_originals_with_unique_names() {
        let dir = std::env::temp_dir().join(format!("pas-export-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("originals/a")).unwrap();
        std::fs::create_dir_all(dir.join("originals/b")).unwrap();
        std::fs::write(dir.join("originals/a/IMG_1.jpg"), b"one").unwrap();
        std::fs::write(dir.join("originals/b/IMG_1.jpg"), b"two!").unwrap();
        let conn = db::open_in_memory().unwrap();
        for (i, p) in ["a/IMG_1.jpg", "b/IMG_1.jpg", "gone.jpg"].iter().enumerate() {
            conn.execute(
                "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, is_favorite, imported_at) VALUES ('photo', ?1, 1, ?2, 0, 0, 'exif', 0, 0)",
                rusqlite::params![p, vec![i as u8; 32]],
            ).unwrap();
        }
        let ids = resolve_ids(&conn, None, Some(&Filter::default())).unwrap();
        assert_eq!(ids.len(), 3);
        let mut buf = std::io::Cursor::new(Vec::new());
        let (s, cancelled) = write_zip(&conn, &dir, &ids, &mut buf, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert!(!cancelled);
        assert_eq!((s.files, s.missing, s.bytes), (2, 1, 7));
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(buf.into_inner())).unwrap();
        let mut names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
        names.sort();
        assert_eq!(names, ["IMG_1 (2).jpg", "IMG_1.jpg"]);
        assert_eq!(zip_name("a/b: c"), "ab c.zip");
        let _ = std::fs::remove_dir_all(dir);
    }
}
