//! Photo calendar: the best photos of last year, month by month, for a printed calendar.
//! Slot 0 is the cover, slots 1-12 are the months. Each slot gets a ranked list of candidates; the user's picks are
//! kept in a setting per year and mirrored into an album ("Kalender 2027") so they show up like any other album.

use anyhow::{bail, Context, Result};
use chrono::{TimeZone, Utc};
use rayon::prelude::*;
use rusqlite::{params, Connection};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Long side (pixels) from which a photo prints well on an A3 page, and the floor below which we warn.
const GOOD_LONG_SIDE: f64 = 3500.0;
const LOW_LONG_SIDE: i64 = 2400;
/// Photos taken this close together are one burst: only the best of them is offered.
const BURST_SECS: i64 = 90;

pub const MONTHS: [&str; 12] = ["Januar", "Februar", "Maerz", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation { Landscape, Portrait, Any }

#[derive(Debug, Clone)]
pub struct Features { pub width: i64, pub height: i64, pub luma: Option<f64>, pub sharpness: Option<f64>, pub favorite: bool, pub faces: i64, pub named: i64 }

#[derive(Debug, serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Candidate { pub id: i64, pub score: f64, pub reasons: Vec<String>, pub low_res: bool, pub width: i64, pub height: i64, pub taken_at_utc: i64 }

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot { pub month: u32, pub total: i64, pub candidates: Vec<Candidate> }

/// Variance of the Laplacian: the usual cheap blur detector.
pub fn laplacian_variance(img: &image::GrayImage) -> f64 {
    let (w, h) = img.dimensions();
    if w < 3 || h < 3 { return 0.0; }
    let (mut sum, mut sum2, mut n) = (0.0f64, 0.0f64, 0.0f64);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let p = |dx: i32, dy: i32| img.get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32).0[0] as f64;
            let l = 4.0 * p(0, 0) - p(-1, 0) - p(1, 0) - p(0, -1) - p(0, 1);
            sum += l; sum2 += l * l; n += 1.0;
        }
    }
    let mean = sum / n;
    sum2 / n - mean * mean
}

/// 0..1 from the raw blur measure, on a log scale (soft ≈ 15, crisp ≈ 500 on a 256 px thumbnail).
fn sharp_unit(v: f64) -> f64 { (((1.0 + v.max(0.0)).ln() - 16f64.ln()) / (501f64.ln() - 16f64.ln())).clamp(0.0, 1.0) }

pub fn score(f: &Features, want: Orientation) -> (f64, Vec<String>) {
    let mut reasons = Vec::new();
    let sharp = f.sharpness.map(sharp_unit).unwrap_or(0.5);
    if f.sharpness.is_some() { if sharp > 0.7 { reasons.push("sharp".into()); } else if sharp < 0.3 { reasons.push("soft".into()); } }
    let expo = f.luma.map(|l| (1.0 - (l - 115.0).abs() / 115.0).clamp(0.0, 1.0)).unwrap_or(0.5);
    if let Some(l) = f.luma { if l < 60.0 { reasons.push("dark".into()); } else if l > 190.0 { reasons.push("bright".into()); } else if expo > 0.8 { reasons.push("well exposed".into()); } }
    let long = f.width.max(f.height) as f64;
    let res = (long / GOOD_LONG_SIDE).min(1.0);
    let landscape = f.width >= f.height;
    let orient = match want { Orientation::Any => 1.0, Orientation::Landscape => if landscape { 1.0 } else { 0.0 }, Orientation::Portrait => if landscape { 0.0 } else { 1.0 } };
    if f.favorite { reasons.push("favorite".into()); }
    if f.named > 0 { reasons.push(format!("{} {}", f.named, if f.named == 1 { "person" } else { "people" })); }
    let people = if f.named > 0 { 1.0 } else if f.faces > 0 { 0.5 } else { 0.0 };
    let s = 0.35 * sharp + 0.15 * expo + 0.15 * res + 0.10 * orient + 0.10 * people + 0.15 * if f.favorite { 1.0 } else { 0.0 };
    (s, reasons)
}

fn low_res(w: i64, h: i64) -> bool { w.max(h) < LOW_LONG_SIDE }

/// First and last second (UTC, with a day of slack for time zones) of a calendar year.
fn year_bounds(year: i32) -> Result<(i64, i64)> {
    let a = Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0).single().context("bad year")?.timestamp();
    let b = Utc.with_ymd_and_hms(year + 1, 1, 1, 0, 0, 0).single().context("bad year")?.timestamp();
    Ok((a - 86_400, b + 86_400))
}

const USABLE: &str = "a.kind = 'photo' AND a.trashed_at IS NULL AND a.has_thumb = 1 AND a.media_class IS NULL AND (a.luma IS NULL OR a.luma >= 6)
  AND NOT (EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = a.id AND o.wa = 1) AND NOT EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = a.id AND o.wa = 0))
  AND a.taken_at_utc BETWEEN ?1 AND ?2 AND strftime('%Y', a.taken_at_utc + a.utc_offset_min * 60, 'unixepoch') = ?3";

/// Photos of that year that have no blur measure yet: (id, content hash as hex).
pub fn unmeasured(conn: &Connection, year: i32) -> Result<Vec<(i64, String)>> {
    let (a, b) = year_bounds(year)?;
    let mut st = conn.prepare(&format!("SELECT a.id, lower(hex(a.content_hash)) FROM assets a WHERE {USABLE} AND a.sharpness IS NULL"))?;
    let rows = st.query_map(params![a, b, format!("{year:04}")], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Measure blur from the small thumbnails. No database access, so the caller need not hold a lock while this runs.
pub fn measure(library: &Path, todo: &[(i64, String)]) -> Vec<(i64, f64)> {
    todo.par_iter().filter_map(|(id, hex)| {
        let img = image::open(crate::thumbs::thumb_path(library, 256, hex)).ok()?;
        Some((*id, laplacian_variance(&img.to_luma8())))
    }).collect()
}

pub fn store_sharpness(conn: &mut Connection, vals: &[(i64, f64)]) -> Result<()> {
    let tx = conn.transaction()?;
    { let mut st = tx.prepare("UPDATE assets SET sharpness = ?2 WHERE id = ?1")?; for (id, v) in vals { st.execute(params![id, v])?; } }
    tx.commit()?;
    Ok(())
}

/// Ranked candidates for the cover (slot 0, the whole year) and each month of `year`.
pub fn candidates(conn: &Connection, year: i32, per_slot: usize, want: Orientation) -> Result<Vec<Slot>> {
    let (a, b) = year_bounds(year)?;
    let mut st = conn.prepare(&format!(
        "SELECT a.id, coalesce(a.width, 0), coalesce(a.height, 0), a.luma, a.sharpness, a.is_favorite, a.taken_at_utc,
                CAST(strftime('%m', a.taken_at_utc + a.utc_offset_min * 60, 'unixepoch') AS INTEGER),
                coalesce(f.n, 0), coalesce(f.named, 0)
         FROM assets a LEFT JOIN (SELECT asset_id, count(*) n, sum(person_id IS NOT NULL) named FROM faces GROUP BY asset_id) f ON f.asset_id = a.id
         WHERE {USABLE}"))?;
    let mut scored: Vec<(u32, Candidate)> = st.query_map(params![a, b, format!("{year:04}")], |r| {
        let f = Features { width: r.get(1)?, height: r.get(2)?, luma: r.get(3)?, sharpness: r.get(4)?, favorite: r.get::<_, i64>(5)? != 0, faces: r.get(8)?, named: r.get(9)? };
        let (s, mut reasons) = score(&f, want);
        let lr = f.width > 0 && low_res(f.width, f.height);
        if lr { reasons.push(format!("low resolution ({:.1} MP)", (f.width * f.height) as f64 / 1e6)); }
        Ok((r.get::<_, u32>(7)?, Candidate { id: r.get(0)?, score: s, reasons, low_res: lr, width: f.width, height: f.height, taken_at_utc: r.get(6)? }))
    })?.collect::<rusqlite::Result<_>>()?;
    scored.sort_by(|x, y| y.1.score.total_cmp(&x.1.score));
    let mut out = Vec::new();
    for slot in 0..=12u32 {
        let pool: Vec<&Candidate> = scored.iter().filter(|(m, _)| slot == 0 || *m == slot).map(|(_, c)| c).collect();
        let total = pool.len() as i64;
        let mut kept: Vec<Candidate> = Vec::new();
        for c in pool {
            if kept.len() >= per_slot { break; }
            if kept.iter().any(|k| (k.taken_at_utc - c.taken_at_utc).abs() <= BURST_SECS) { continue; }
            kept.push(c.clone());
        }
        out.push(Slot { month: slot, total, candidates: kept });
    }
    Ok(out)
}

fn key(year: i32) -> String { format!("calendar.{year}") }

/// The saved picks for a year (slot → photo), leaving out photos that were deleted since.
pub fn picks(conn: &Connection, year: i32) -> Result<BTreeMap<u32, i64>> {
    let m: BTreeMap<u32, i64> = crate::db::get_setting(conn, &key(year))?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut ok = BTreeMap::new();
    for (slot, id) in m {
        let live: bool = conn.query_row("SELECT count(*) FROM assets WHERE id = ?1 AND trashed_at IS NULL", [id], |r| r.get::<_, i64>(0)).map(|n| n > 0)?;
        if live { ok.insert(slot, id); }
    }
    Ok(ok)
}

/// Set (or clear, with None) one slot's pick and mirror all picks into the year's album.
pub fn set_pick(conn: &mut Connection, year: i32, slot: u32, asset: Option<i64>) -> Result<BTreeMap<u32, i64>> {
    if slot > 12 { bail!("A calendar has a cover and twelve months."); }
    let mut m = picks(conn, year)?;
    match asset { Some(id) => { m.insert(slot, id); } None => { m.remove(&slot); } }
    crate::db::set_setting(conn, &key(year), &serde_json::to_string(&m)?)?;
    sync_album(conn, year, &m)?;
    Ok(m)
}

fn sync_album(conn: &mut Connection, year: i32, m: &BTreeMap<u32, i64>) -> Result<()> {
    let name = format!("Kalender {year}");
    let id: i64 = match conn.query_row("SELECT id FROM albums WHERE name = ?1", [&name], |r| r.get(0)) {
        Ok(id) => id,
        Err(_) => crate::albums::create(conn, &name)?,
    };
    conn.execute("DELETE FROM album_assets WHERE album_id = ?1", [id])?;
    let ids: Vec<i64> = m.values().copied().collect();
    crate::albums::add(conn, id, &ids)?;
    if let Some(c) = m.get(&0).or_else(|| m.values().next()) { crate::albums::set_cover(conn, id, *c)?; }
    Ok(())
}

#[derive(Debug, serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult { pub folder: String, pub files: usize, pub missing_slots: Vec<u32>, pub not_jpeg: Vec<String>, pub low_res: Vec<String> }

fn slot_name(slot: u32) -> String { if slot == 0 { "00_Titel".into() } else { format!("{slot:02}_{}", MONTHS[slot as usize - 1]) } }

/// Copy the picked originals into `<folder>/Kalender <year>/`, named so they sort in calendar order.
pub fn export(conn: &Connection, library: &Path, year: i32, folder: &Path) -> Result<ExportResult> {
    if !folder.is_dir() { bail!("That folder does not exist."); }
    let m = picks(conn, year)?;
    if m.is_empty() { bail!("Pick at least one photo first."); }
    let mut dir: PathBuf = folder.join(format!("Kalender {year}"));
    let mut n = 2;
    while dir.exists() { dir = folder.join(format!("Kalender {year} ({n})")); n += 1; }
    std::fs::create_dir_all(&dir)?;
    let mut r = ExportResult { folder: dir.to_string_lossy().into_owned(), ..Default::default() };
    let mut seen = HashSet::new();
    for slot in 0..=12u32 {
        let Some(id) = m.get(&slot) else { if slot > 0 { r.missing_slots.push(slot); } continue };
        let (rel, w, h): (String, i64, i64) = conn.query_row("SELECT path, coalesce(width, 0), coalesce(height, 0) FROM assets WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let ext = Path::new(&rel).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "jpg".into());
        let name = format!("{}.{ext}", slot_name(slot));
        std::fs::copy(library.join("originals").join(&rel), dir.join(&name)).with_context(|| format!("copying {rel}"))?;
        seen.insert(name.clone());
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png") { r.not_jpeg.push(name.clone()); }
        if w > 0 && low_res(w, h) { r.low_res.push(name); }
        r.files += 1;
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn feat() -> Features { Features { width: 4000, height: 3000, luma: Some(115.0), sharpness: Some(400.0), favorite: false, faces: 0, named: 0 } }

    #[test]
    fn blur_is_measured() {
        let flat = image::GrayImage::from_pixel(32, 32, image::Luma([100]));
        let noisy = image::GrayImage::from_fn(32, 32, |x, y| image::Luma([if (x + y) % 2 == 0 { 20 } else { 230 }]));
        assert!(laplacian_variance(&flat) < 1.0);
        assert!(laplacian_variance(&noisy) > 1000.0);
    }

    #[test]
    fn sharp_well_exposed_favorites_win() {
        let good = score(&feat(), Orientation::Landscape).0;
        assert!(good > score(&Features { sharpness: Some(5.0), ..feat() }, Orientation::Landscape).0);
        assert!(good > score(&Features { luma: Some(20.0), ..feat() }, Orientation::Landscape).0);
        assert!(good > score(&Features { width: 1200, height: 800, ..feat() }, Orientation::Landscape).0);
        assert!(good > score(&Features { width: 3000, height: 4000, ..feat() }, Orientation::Landscape).0);
        assert!(score(&Features { favorite: true, ..feat() }, Orientation::Landscape).0 > good);
        assert!(score(&Features { named: 2, faces: 2, ..feat() }, Orientation::Landscape).0 > good);
        assert_eq!(score(&Features { width: 3000, height: 4000, ..feat() }, Orientation::Any).0, good);
    }

    fn ins(c: &Connection, taken: i64, w: i64, sharp: f64) -> i64 {
        c.execute("INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, taken_at_source, imported_at, width, height, has_thumb, luma, sharpness) VALUES ('photo','a/p.jpg',1,randomblob(16),?1,'exif',0,?2,3000,1,115,?3)", params![taken, w, sharp]).unwrap();
        c.last_insert_rowid()
    }

    #[test]
    fn candidates_rank_collapse_bursts_and_picks_mirror_into_an_album() {
        let mut conn = db::open_in_memory().unwrap();
        let jan = Utc.with_ymd_and_hms(2026, 1, 10, 12, 0, 0).unwrap().timestamp();
        let sharp = ins(&conn, jan, 4000, 400.0);
        let _burst_soft = ins(&conn, jan + 5, 4000, 10.0); // same burst, worse
        let other = ins(&conn, jan + 3 * 86_400, 4000, 100.0);
        let _march = ins(&conn, Utc.with_ymd_and_hms(2026, 3, 1, 12, 0, 0).unwrap().timestamp(), 4000, 50.0);
        let _old = ins(&conn, Utc.with_ymd_and_hms(2025, 1, 10, 12, 0, 0).unwrap().timestamp(), 4000, 50.0);
        let slots = candidates(&conn, 2026, 5, Orientation::Landscape).unwrap();
        assert_eq!(slots.len(), 13);
        assert_eq!(slots[1].candidates.iter().map(|c| c.id).collect::<Vec<_>>(), [sharp, other], "burst collapsed, best first");
        assert_eq!(slots[1].total, 3);
        assert_eq!(slots[2].candidates.len(), 0);
        assert_eq!(slots[0].candidates.len(), 3, "the cover draws from the whole year");
        assert_eq!(unmeasured(&conn, 2026).unwrap().len(), 0);

        set_pick(&mut conn, 2027, 1, Some(sharp)).unwrap();
        let m = set_pick(&mut conn, 2027, 0, Some(other)).unwrap();
        assert_eq!(m.len(), 2);
        let al = crate::albums::list(&conn).unwrap();
        assert_eq!((al[0].name.as_str(), al[0].items, al[0].cover_id), ("Kalender 2027", 2, Some(other)));
        let m = set_pick(&mut conn, 2027, 1, None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(crate::albums::list(&conn).unwrap()[0].items, 1);
        assert!(set_pick(&mut conn, 2027, 13, None).is_err());
    }

    #[test]
    fn export_names_files_in_calendar_order() {
        let mut conn = db::open_in_memory().unwrap();
        let lib = std::env::temp_dir().join(format!("pas-cal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        std::fs::create_dir_all(lib.join("originals/a")).unwrap();
        let t = Utc.with_ymd_and_hms(2026, 3, 5, 12, 0, 0).unwrap().timestamp();
        let (a, b) = (ins(&conn, t, 4000, 100.0), ins(&conn, t + 86_400 * 40, 1200, 100.0));
        for (id, name) in [(a, "x.JPG"), (b, "y.heic")] {
            conn.execute("UPDATE assets SET path = ?2 WHERE id = ?1", params![id, format!("a/{name}")]).unwrap();
            std::fs::write(lib.join("originals/a").join(name), b"img").unwrap();
        }
        conn.execute("UPDATE assets SET width = 1200, height = 800 WHERE id = ?1", [b]).unwrap();
        set_pick(&mut conn, 2027, 3, Some(a)).unwrap();
        set_pick(&mut conn, 2027, 0, Some(b)).unwrap();
        let out = lib.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let r = export(&conn, &lib, 2027, &out).unwrap();
        assert_eq!(r.files, 2);
        assert!(out.join("Kalender 2027/00_Titel.heic").is_file() && out.join("Kalender 2027/03_Maerz.jpg").is_file());
        assert_eq!((r.not_jpeg, r.low_res, r.missing_slots.len()), (vec!["00_Titel.heic".to_string()], vec!["00_Titel.heic".to_string()], 11));
        assert!(export(&conn, &lib, 2027, &out).unwrap().folder.ends_with("Kalender 2027 (2)"), "never overwrites");
        let _ = std::fs::remove_dir_all(&lib);
    }
}
