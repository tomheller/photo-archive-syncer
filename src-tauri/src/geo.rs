//! Geo grouping (plan 6.4): home detection, trip segmentation, offline naming, and the edit operations.
//!
//! Pure functions (`detect_home`, `segment`, `name_trip`) take plain points so they can be tested with synthetic GPS tracks.
//! The database layer on top regenerates automatic trips while leaving anything the user touched alone.

use anyhow::{bail, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Params {
    /// An item is "away" when it is farther than this from every home.
    pub min_km: f64,
    /// A pause longer than this between away items ends the trip.
    pub gap_hours: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self { min_km: 50.0, gap_hours: 36.0 }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Pt {
    pub id: i64,
    pub t: i64,
    pub lat: f64,
    pub lon: f64,
}

pub fn haversine_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, la2) = (a.0.to_radians(), b.0.to_radians());
    let dlat = la2 - la1;
    let dlon = (b.1 - a.1).to_radians();
    let h = (dlat / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlon / 2.0).sin().powi(2);
    12_742.0 * h.sqrt().asin()
}

/// The densest place: the ~25 km grid cell with the most distinct days of photos (not the most photos, so one busy
/// afternoon on holiday never beats ordinary life at home).
pub fn detect_home(pts: &[Pt]) -> Option<Home> {
    struct Cell {
        days: HashSet<i64>,
        n: usize,
        lat: f64,
        lon: f64,
    }
    let mut cells: HashMap<(i64, i64), Cell> = HashMap::new();
    for p in pts {
        let c = cells.entry(((p.lat / 0.25).floor() as i64, (p.lon / 0.25).floor() as i64)).or_insert(Cell { days: HashSet::new(), n: 0, lat: 0.0, lon: 0.0 });
        c.days.insert(p.t.div_euclid(86_400));
        c.n += 1;
        c.lat += p.lat;
        c.lon += p.lon;
    }
    // Deterministic on ties: most days, then most photos, then the lowest cell key.
    cells
        .into_iter()
        .max_by(|a, b| (a.1.days.len(), a.1.n, std::cmp::Reverse(a.0)).cmp(&(b.1.days.len(), b.1.n, std::cmp::Reverse(b.0))))
        .map(|(_, c)| Home { lat: c.lat / c.n as f64, lon: c.lon / c.n as f64 })
}

/// Group time-sorted points into trips: runs of "away" items without a long pause and without a return home.
/// Returns indexes into `pts`. Runs shorter than `min_items` are not trips.
pub fn segment(pts: &[Pt], homes: &[Home], p: &Params, min_items: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    if homes.is_empty() {
        return out;
    }
    let mut cur: Vec<usize> = vec![];
    let mut last_t = 0;
    let flush = |cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>| {
        if cur.len() >= min_items {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for (i, pt) in pts.iter().enumerate() {
        let away = homes.iter().all(|h| haversine_km((h.lat, h.lon), (pt.lat, pt.lon)) > p.min_km);
        if away {
            if !cur.is_empty() && (pt.t - last_t) as f64 >= p.gap_hours * 3600.0 {
                flush(&mut cur, &mut out);
            }
            cur.push(i);
            last_t = pt.t;
        } else {
            flush(&mut cur, &mut out); // back home
        }
    }
    flush(&mut cur, &mut out);
    out
}

// ---------- offline reverse geocoding ----------

fn geocoder() -> &'static reverse_geocoder::ReverseGeocoder {
    static G: OnceLock<reverse_geocoder::ReverseGeocoder> = OnceLock::new();
    G.get_or_init(reverse_geocoder::ReverseGeocoder::new)
}

/// Nearest populated place in the bundled GeoNames data: (place, country code, region). The data has no population
/// figures, so the nearest place can be a district ("Mitte"); the region ("Berlin") is the steadier name for a whole trip.
pub fn place_at(lat: f64, lon: f64) -> (String, String, String) {
    let r = geocoder().search((lat, lon)).record;
    (r.name.clone(), r.cc.clone(), r.admin1.clone())
}

/// Name the place of every photo that has GPS but no place yet (for search and the map). Offline.
pub fn geocode_pending(conn: &mut Connection) -> Result<usize> {
    let rows: Vec<(i64, f64, f64)> = {
        let mut stmt = conn.prepare("SELECT id, lat, lon FROM assets WHERE lat IS NOT NULL AND lon IS NOT NULL AND place IS NULL")?;
        let r = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        r
    };
    let tx = conn.transaction()?;
    for (id, lat, lon) in &rows {
        let (place, cc, region) = place_at(*lat, *lon);
        tx.execute("UPDATE assets SET place = ?2, region = ?3, country = ?4 WHERE id = ?1", params![id, place, region, country_name(&cc)])?;
    }
    tx.commit()?;
    Ok(rows.len())
}

const COUNTRIES: &[(&str, &str)] = &[
    ("AD", "Andorra"), ("AE", "United Arab Emirates"), ("AL", "Albania"), ("AM", "Armenia"), ("AR", "Argentina"), ("AT", "Austria"),
    ("AU", "Australia"), ("BA", "Bosnia and Herzegovina"), ("BE", "Belgium"), ("BG", "Bulgaria"), ("BR", "Brazil"), ("CA", "Canada"),
    ("CH", "Switzerland"), ("CL", "Chile"), ("CN", "China"), ("CO", "Colombia"), ("CR", "Costa Rica"), ("CU", "Cuba"), ("CY", "Cyprus"),
    ("CZ", "Czechia"), ("DE", "Germany"), ("DK", "Denmark"), ("DO", "Dominican Republic"), ("EC", "Ecuador"), ("EE", "Estonia"),
    ("EG", "Egypt"), ("ES", "Spain"), ("FI", "Finland"), ("FR", "France"), ("GB", "United Kingdom"), ("GE", "Georgia"), ("GR", "Greece"),
    ("HK", "Hong Kong"), ("HR", "Croatia"), ("HU", "Hungary"), ("ID", "Indonesia"), ("IE", "Ireland"), ("IL", "Israel"), ("IN", "India"),
    ("IS", "Iceland"), ("IT", "Italy"), ("JO", "Jordan"), ("JP", "Japan"), ("KE", "Kenya"), ("KR", "South Korea"), ("LI", "Liechtenstein"),
    ("LK", "Sri Lanka"), ("LT", "Lithuania"), ("LU", "Luxembourg"), ("LV", "Latvia"), ("MA", "Morocco"), ("ME", "Montenegro"),
    ("MK", "North Macedonia"), ("MT", "Malta"), ("MX", "Mexico"), ("MY", "Malaysia"), ("NL", "Netherlands"), ("NO", "Norway"),
    ("NP", "Nepal"), ("NZ", "New Zealand"), ("PE", "Peru"), ("PH", "Philippines"), ("PL", "Poland"), ("PT", "Portugal"), ("RO", "Romania"),
    ("RS", "Serbia"), ("SE", "Sweden"), ("SG", "Singapore"), ("SI", "Slovenia"), ("SK", "Slovakia"), ("TH", "Thailand"), ("TN", "Tunisia"),
    ("TR", "Türkiye"), ("TW", "Taiwan"), ("TZ", "Tanzania"), ("UA", "Ukraine"), ("US", "United States"), ("UY", "Uruguay"), ("VN", "Vietnam"),
    ("ZA", "South Africa"),
];

pub fn country_name(cc: &str) -> String {
    COUNTRIES.iter().find(|(c, _)| *c == cc).map(|(_, n)| n.to_string()).unwrap_or_else(|| cc.to_string())
}

/// "Lisbon, Portugal" · "Portugal & Spain" · "Portugal, Spain & France" · "A, B, C & 2 more".
/// `visits` is (place, country code, region) per photo; a single-country trip is named after its busiest region.
pub fn name_trip(visits: &[(String, String, String)]) -> String {
    if visits.is_empty() {
        return "Trip".into();
    }
    let ranked = |key: &dyn Fn(&(String, String, String)) -> String| {
        let mut count: HashMap<String, usize> = HashMap::new();
        let mut first: HashMap<String, usize> = HashMap::new();
        for (i, v) in visits.iter().enumerate() {
            let k = key(v);
            *count.entry(k.clone()).or_default() += 1;
            first.entry(k).or_insert(i);
        }
        let mut v: Vec<_> = count.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(first[&a.0].cmp(&first[&b.0])));
        v.into_iter().map(|(k, _)| k).collect::<Vec<_>>()
    };
    let countries = ranked(&|v| v.1.clone());
    let regions = ranked(&|v| if v.2.is_empty() { v.0.clone() } else { v.2.clone() });
    match countries.len() {
        1 => format!("{}, {}", regions[0], country_name(&countries[0])),
        2 => format!("{} & {}", country_name(&countries[0]), country_name(&countries[1])),
        3 => format!("{}, {} & {}", country_name(&countries[0]), country_name(&countries[1]), country_name(&countries[2])),
        n => format!("{}, {}, {} & {} more", country_name(&countries[0]), country_name(&countries[1]), country_name(&countries[2]), n - 3),
    }
}

/// Distinct city names in the order they were first visited, limited to the busiest few.
fn place_chips(visits: &[(String, String, String)], max: usize) -> Vec<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    let mut order: Vec<&str> = vec![];
    for (city, _, _) in visits {
        let c = count.entry(city).or_insert(0);
        if *c == 0 {
            order.push(city);
        }
        *c += 1;
    }
    let mut top = order.clone();
    top.sort_by(|a, b| count[b].cmp(&count[a])); // stable: ties keep first-visited order
    let keep: HashSet<&str> = top.into_iter().take(max).collect();
    order.into_iter().filter(|c| keep.contains(c)).map(String::from).collect()
}

/// Geocode a sample of points; nearby photos share a cache cell so a 500-photo trip costs a handful of lookups.
fn visits_for(pts: &[(f64, f64)]) -> Vec<(String, String, String)> {
    let mut cache: HashMap<(i64, i64), (String, String, String)> = HashMap::new();
    pts.iter()
        .map(|&(lat, lon)| cache.entry(((lat * 20.0).round() as i64, (lon * 20.0).round() as i64)).or_insert_with(|| place_at(lat, lon)).clone())
        .collect()
}

// ---------- settings ----------

pub fn load_params(conn: &Connection) -> Params {
    crate::db::get_setting(conn, "trip_params").ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn load_homes(conn: &Connection) -> Vec<Home> {
    crate::db::get_setting(conn, "trip_homes").ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TripSettings {
    pub homes: Vec<Home>,
    /// True while the home was found by the app; it is re-detected as the library grows.
    pub homes_auto: bool,
    pub min_km: f64,
    pub gap_hours: f64,
    /// Nearest place name for each home, for display.
    #[serde(default)]
    pub home_names: Vec<String>,
}

pub fn get_settings(conn: &Connection) -> TripSettings {
    let p = load_params(conn);
    let homes = load_homes(conn);
    let home_names = homes.iter().map(|h| { let (c, cc, _) = place_at(h.lat, h.lon); format!("{c}, {}", country_name(&cc)) }).collect();
    TripSettings {
        homes,
        homes_auto: crate::db::get_setting(conn, "trip_homes_auto").ok().flatten().as_deref() != Some("0"),
        min_km: p.min_km,
        gap_hours: p.gap_hours,
        home_names,
    }
}

pub fn set_settings(conn: &mut Connection, s: &TripSettings) -> Result<DetectSummary> {
    if !(1.0..=2000.0).contains(&s.min_km) || !(1.0..=24.0 * 30.0).contains(&s.gap_hours) {
        bail!("Distance or pause is out of range.");
    }
    crate::db::set_setting(conn, "trip_params", &serde_json::to_string(&Params { min_km: s.min_km, gap_hours: s.gap_hours })?)?;
    crate::db::set_setting(conn, "trip_homes", &serde_json::to_string(&s.homes)?)?;
    crate::db::set_setting(conn, "trip_homes_auto", if s.homes_auto { "1" } else { "0" })?;
    detect(conn)
}

// ---------- detection ----------

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectSummary {
    pub trips: usize,
    pub new_trips: usize,
    pub home_found: bool,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn gps_points(conn: &Connection, only_free: bool) -> Result<Vec<Pt>> {
    let free = if only_free { " AND id NOT IN (SELECT asset_id FROM trip_assets) AND id NOT IN (SELECT asset_id FROM trip_excluded)" } else { "" };
    let mut stmt = conn.prepare(&format!(
        "SELECT id, taken_at_utc, lat, lon FROM assets WHERE lat IS NOT NULL AND trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = assets.id AND hc.hidden = 1){free} ORDER BY taken_at_utc, id"
    ))?;
    let rows = stmt.query_map([], |r| Ok(Pt { id: r.get(0)?, t: r.get(1)?, lat: r.get(2)?, lon: r.get(3)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Rebuild automatic trips. Edited (`auto = 0`) and locked trips are kept as they are, and absorb new items in their window.
pub fn detect(conn: &mut Connection) -> Result<DetectSummary> {
    let params = load_params(conn);
    let mut homes = load_homes(conn);
    let auto_home = crate::db::get_setting(conn, "trip_homes_auto")?.as_deref() != Some("0");
    if homes.is_empty() || auto_home {
        if let Some(h) = detect_home(&gps_points(conn, false)?) {
            homes = vec![h];
            crate::db::set_setting(conn, "trip_homes", &serde_json::to_string(&homes)?)?;
            crate::db::set_setting(conn, "trip_homes_auto", "1")?;
        }
    }
    let mut summary = DetectSummary { home_found: !homes.is_empty(), ..Default::default() };
    if homes.is_empty() {
        return Ok(summary);
    }

    let tx = conn.transaction()?;
    // Remember which automatic trips the user already looked at, so regenerating does not nag again.
    let reviewed: Vec<(i64, i64)> = {
        let mut s = tx.prepare("SELECT start_utc, end_utc FROM trips WHERE auto = 1 AND locked = 0 AND reviewed = 1")?;
        let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    tx.execute("DELETE FROM trips WHERE auto = 1 AND locked = 0", [])?;

    // Items inside the window of a trip that stays: GPS ones belong to it, the rest are inferred.
    let kept: Vec<(i64, i64, i64)> = {
        let mut s = tx.prepare("SELECT id, start_utc, end_utc FROM trips")?;
        let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, a, b) in &kept {
        attach_in_window(&tx, *id, *a, *b)?;
        refresh_trip(&tx, *id, false)?;
    }

    let pts = gps_points(&tx, true)?;
    for seg in segment(&pts, &homes, &params, 2) {
        let (start, end) = (pts[seg[0]].t, pts[*seg.last().unwrap()].t);
        let was_reviewed = reviewed.iter().any(|(a, b)| start <= *b && end >= *a);
        tx.execute(
            "INSERT INTO trips (name, start_utc, end_utc, auto, locked, reviewed, created_at) VALUES ('Trip', ?1, ?2, 1, 0, ?3, ?4)",
            params![start, end, was_reviewed as i64, now()],
        )?;
        let id = tx.last_insert_rowid();
        for &i in &seg {
            tx.execute("INSERT OR IGNORE INTO trip_assets (trip_id, asset_id, inferred) VALUES (?1, ?2, 0)", params![id, pts[i].id])?;
        }
        attach_in_window(&tx, id, start, end)?;
        refresh_trip(&tx, id, true)?;
        if !was_reviewed {
            summary.new_trips += 1;
        }
    }
    summary.trips = tx.query_row("SELECT count(*) FROM trips", [], |r| r.get::<_, i64>(0))? as usize;
    tx.commit()?;
    Ok(summary)
}

fn attach_in_window(conn: &Connection, trip: i64, start: i64, end: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO trip_assets (trip_id, asset_id, inferred)
         SELECT ?1, id, lat IS NULL FROM assets
         WHERE trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = assets.id AND hc.hidden = 1) AND taken_at_utc BETWEEN ?2 AND ?3
           AND id NOT IN (SELECT asset_id FROM trip_assets) AND id NOT IN (SELECT asset_id FROM trip_excluded)
           AND (lat IS NULL OR NOT EXISTS (SELECT 1 FROM trips t WHERE t.id <> ?1 AND t.locked = 1 AND assets.taken_at_utc BETWEEN t.start_utc AND t.end_utc))",
        params![trip, start, end],
    )?;
    Ok(())
}

struct Member {
    id: i64,
    t: i64,
    off: i64,
    gps: Option<(f64, f64)>,
    photo: bool,
    fav: bool,
}

fn members(conn: &Connection, trip: i64) -> Result<Vec<Member>> {
    let mut s = conn.prepare(
        "SELECT a.id, a.taken_at_utc, a.utc_offset_min, a.lat, a.lon, a.kind = 'photo', a.is_favorite
         FROM trip_assets ta JOIN assets a ON a.id = ta.asset_id
         WHERE ta.trip_id = ?1 AND a.trashed_at IS NULL ORDER BY a.taken_at_utc, a.id",
    )?;
    let rows = s.query_map([trip], |r| {
        let (lat, lon): (Option<f64>, Option<f64>) = (r.get(3)?, r.get(4)?);
        Ok(Member { id: r.get(0)?, t: r.get(1)?, off: r.get(2)?, gps: lat.zip(lon), photo: r.get(5)?, fav: r.get::<_, i64>(6)? != 0 })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Recompute a trip's window, centre, places, cover and (optionally) name from its current members. Trips with no items left vanish.
pub fn refresh_trip(conn: &Connection, id: i64, rename: bool) -> Result<()> {
    let m = members(conn, id)?;
    if m.is_empty() {
        // With all its items in the trash the trip only goes out of sight: restoring them brings it back.
        conn.execute("DELETE FROM trips WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM trip_assets WHERE trip_id = ?1)", [id])?;
        return Ok(());
    }
    let gps: Vec<(f64, f64)> = m.iter().filter_map(|x| x.gps).collect();
    let center = (!gps.is_empty()).then(|| (gps.iter().map(|g| g.0).sum::<f64>() / gps.len() as f64, gps.iter().map(|g| g.1).sum::<f64>() / gps.len() as f64));
    let visits = visits_for(&gps);
    let chips = place_chips(&visits, 5);
    let cover: Option<i64> = conn
        .query_row("SELECT cover_id FROM trips WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .flatten()
        .filter(|c| m.iter().any(|x| x.id == *c))
        .or_else(|| {
            // favorite photo first, else the middle one: the first and last shots are often a car park
            let photos: Vec<&Member> = m.iter().filter(|x| x.photo).collect();
            let pool = if photos.is_empty() { m.iter().collect() } else { photos };
            pool.iter().find(|x| x.fav).or_else(|| pool.get(pool.len() / 2)).map(|x| x.id)
        });
    conn.execute(
        "UPDATE trips SET start_utc = ?2, end_utc = ?3, center_lat = ?4, center_lon = ?5, places_json = ?6, cover_id = ?7 WHERE id = ?1",
        params![id, m[0].t, m[m.len() - 1].t, center.map(|c| c.0), center.map(|c| c.1), serde_json::to_string(&chips)?, cover],
    )?;
    if rename {
        conn.execute("UPDATE trips SET name = ?2 WHERE id = ?1", params![id, name_trip(&visits)])?;
    }
    Ok(())
}

// ---------- reading ----------

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TripCard {
    pub id: i64,
    pub name: String,
    pub start_utc: i64,
    pub end_utc: i64,
    pub utc_offset_min: i64,
    pub auto: bool,
    pub locked: bool,
    pub reviewed: bool,
    pub items: i64,
    pub photos: i64,
    pub videos: i64,
    pub day_count: i64,
    pub inferred: i64,
    pub places: Vec<String>,
    pub cover_id: Option<i64>,
    pub center_lat: Option<f64>,
    pub center_lon: Option<f64>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TripDay {
    /// Local calendar day, YYYY-MM-DD.
    pub date: String,
    pub place: Option<String>,
    pub items: i64,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TripDetail {
    #[serde(flatten)]
    pub card: TripCard,
    pub days: Vec<TripDay>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TripsOverview {
    pub trips: Vec<TripCard>,
    /// Automatic trips the user has not looked at yet.
    pub unreviewed: i64,
}

const CARD_SQL: &str = "
SELECT t.id, t.name, t.start_utc, t.end_utc, t.auto, t.locked, t.reviewed, t.cover_id, t.center_lat, t.center_lon, t.places_json,
       count(a.id), coalesce(sum(a.kind = 'photo'), 0), coalesce(sum(a.kind = 'video'), 0),
       count(DISTINCT strftime('%Y-%m-%d', a.taken_at_utc + a.utc_offset_min * 60, 'unixepoch')),
       coalesce(sum(CASE WHEN a.id IS NOT NULL THEN ta.inferred END), 0), coalesce(max(a.utc_offset_min), 0)
FROM trips t
LEFT JOIN trip_assets ta ON ta.trip_id = t.id
LEFT JOIN assets a ON a.id = ta.asset_id AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1)";

fn card_from_row(r: &rusqlite::Row) -> rusqlite::Result<TripCard> {
    let places: String = r.get(10)?;
    Ok(TripCard {
        id: r.get(0)?, name: r.get(1)?, start_utc: r.get(2)?, end_utc: r.get(3)?, auto: r.get::<_, i64>(4)? != 0,
        locked: r.get::<_, i64>(5)? != 0, reviewed: r.get::<_, i64>(6)? != 0, cover_id: r.get(7)?, center_lat: r.get(8)?, center_lon: r.get(9)?,
        places: serde_json::from_str(&places).unwrap_or_default(), items: r.get(11)?, photos: r.get(12)?, videos: r.get(13)?,
        day_count: r.get(14)?, inferred: r.get(15)?, utc_offset_min: r.get(16)?,
    })
}

pub fn list_trips(conn: &Connection) -> Result<TripsOverview> {
    let mut s = conn.prepare(&format!("{CARD_SQL} GROUP BY t.id HAVING count(a.id) > 0 ORDER BY t.start_utc DESC"))?;
    let trips: Vec<TripCard> = s.query_map([], card_from_row)?.collect::<rusqlite::Result<_>>()?;
    let unreviewed = trips.iter().filter(|t| t.auto && !t.reviewed).count() as i64;
    Ok(TripsOverview { trips, unreviewed })
}

pub fn get_trip(conn: &Connection, id: i64) -> Result<TripDetail> {
    let card = conn.query_row(&format!("{CARD_SQL} WHERE t.id = ?1 GROUP BY t.id"), [id], card_from_row)?;
    let mut by_day: Vec<(String, i64, Vec<(f64, f64)>)> = vec![];
    for m in members(conn, id)? {
        let d = (m.t + m.off * 60).div_euclid(86_400);
        let date = chrono::DateTime::from_timestamp(d * 86_400, 0).map(|x| x.format("%Y-%m-%d").to_string()).unwrap_or_default();
        if by_day.last().map(|x| x.0 != date).unwrap_or(true) {
            by_day.push((date, 0, vec![]));
        }
        let last = by_day.last_mut().unwrap();
        last.1 += 1;
        if let Some(g) = m.gps {
            last.2.push(g);
        }
    }
    let days = by_day
        .into_iter()
        .map(|(date, items, g)| {
            if g.is_empty() {
                return TripDay { date, place: None, items, lat: None, lon: None };
            }
            let lat = g.iter().map(|p| p.0).sum::<f64>() / g.len() as f64;
            let lon = g.iter().map(|p| p.1).sum::<f64>() / g.len() as f64;
            TripDay { date, place: Some(place_at(lat, lon).0), items, lat: Some(lat), lon: Some(lon) }
        })
        .collect();
    Ok(TripDetail { card, days })
}

/// The trip an asset belongs to, for the viewer's info panel.
pub fn trip_of(conn: &Connection, asset: i64) -> Result<Option<(i64, String)>> {
    Ok(conn
        .query_row("SELECT t.id, t.name FROM trip_assets ta JOIN trips t ON t.id = ta.trip_id WHERE ta.asset_id = ?1", [asset], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

// ---------- editing ----------
// Any edit makes a trip the user's own: it stops being "Auto" and is never regenerated.

fn touch(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("UPDATE trips SET auto = 0, reviewed = 1 WHERE id = ?1", [id])?;
    Ok(())
}

pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        bail!("A trip needs a name.");
    }
    conn.execute("UPDATE trips SET name = ?2 WHERE id = ?1", params![id, name])?;
    touch(conn, id)
}

pub fn set_cover(conn: &Connection, id: i64, asset: i64) -> Result<()> {
    let ok: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM trip_assets WHERE trip_id = ?1 AND asset_id = ?2)", params![id, asset], |r| r.get(0))?;
    if !ok {
        bail!("That item is not in this trip.");
    }
    conn.execute("UPDATE trips SET cover_id = ?2 WHERE id = ?1", params![id, asset])?;
    touch(conn, id)
}

pub fn set_locked(conn: &Connection, id: i64, locked: bool) -> Result<()> {
    conn.execute("UPDATE trips SET locked = ?2 WHERE id = ?1", params![id, locked as i64])?;
    touch(conn, id)
}

pub fn mark_reviewed(conn: &Connection) -> Result<()> {
    conn.execute("UPDATE trips SET reviewed = 1", [])?;
    Ok(())
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

pub fn remove_items(conn: &mut Connection, id: i64, ids: &[i64]) -> Result<()> {
    let tx = conn.transaction()?;
    for a in ids {
        let n = tx.execute("DELETE FROM trip_assets WHERE trip_id = ?1 AND asset_id = ?2", params![id, a])?;
        if n > 0 {
            tx.execute("INSERT OR IGNORE INTO trip_excluded (asset_id) VALUES (?1)", [a])?;
        }
    }
    touch(&tx, id)?;
    refresh_trip(&tx, id, false)?;
    tx.commit()?;
    Ok(())
}

/// Move items into a trip (from another trip if need be). Items without GPS count as inferred.
pub fn add_items(conn: &mut Connection, id: i64, ids: &[i64]) -> Result<()> {
    let tx = conn.transaction()?;
    let mut from: HashSet<i64> = HashSet::new();
    for a in ids {
        if let Some(t) = tx.query_row("SELECT trip_id FROM trip_assets WHERE asset_id = ?1", [a], |r| r.get::<_, i64>(0)).optional()? {
            from.insert(t);
        }
        tx.execute("DELETE FROM trip_assets WHERE asset_id = ?1", [a])?;
        tx.execute("DELETE FROM trip_excluded WHERE asset_id = ?1", [a])?;
        tx.execute("INSERT INTO trip_assets (trip_id, asset_id, inferred) SELECT ?1, id, lat IS NULL FROM assets WHERE id = ?2", params![id, a])?;
    }
    touch(&tx, id)?;
    refresh_trip(&tx, id, false)?;
    for t in from.into_iter().filter(|t| *t != id) {
        touch(&tx, t)?;
        refresh_trip(&tx, t, false)?;
    }
    tx.commit()?;
    Ok(())
}

/// Merge several trips into the earliest one, which keeps its name.
pub fn merge(conn: &mut Connection, ids: &[i64]) -> Result<i64> {
    if ids.len() < 2 {
        bail!("Pick at least two trips to merge.");
    }
    let tx = conn.transaction()?;
    let q = format!("SELECT id FROM trips WHERE id IN ({}) ORDER BY start_utc, id", marks(ids.len()));
    let sorted: Vec<i64> = {
        let mut s = tx.prepare(&q)?;
        let rows = s.query_map(params_from_iter(ids.iter().map(|i| Value::Integer(*i))), |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let Some((&target, rest)) = sorted.split_first() else { bail!("Trips not found.") };
    for t in rest {
        tx.execute("UPDATE trip_assets SET trip_id = ?1 WHERE trip_id = ?2", params![target, t])?;
        tx.execute("DELETE FROM trips WHERE id = ?1", [t])?;
    }
    touch(&tx, target)?;
    refresh_trip(&tx, target, false)?;
    tx.commit()?;
    Ok(target)
}

/// Split at a local calendar day (YYYY-MM-DD): that day and everything after moves to a new trip. Returns the new id.
pub fn split(conn: &mut Connection, id: i64, day: &str) -> Result<i64> {
    let tx = conn.transaction()?;
    let moved: Vec<i64> = {
        let mut s = tx.prepare(
            "SELECT a.id FROM trip_assets ta JOIN assets a ON a.id = ta.asset_id
             WHERE ta.trip_id = ?1 AND strftime('%Y-%m-%d', a.taken_at_utc + a.utc_offset_min * 60, 'unixepoch') >= ?2",
        )?;
        let rows = s.query_map(params![id, day], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let total: i64 = tx.query_row("SELECT count(*) FROM trip_assets WHERE trip_id = ?1", [id], |r| r.get(0))?;
    if moved.is_empty() || moved.len() as i64 == total {
        bail!("Pick a day inside the trip, after its first day.");
    }
    tx.execute("INSERT INTO trips (name, start_utc, end_utc, auto, locked, reviewed, created_at) VALUES ('Trip', 0, 0, 0, 0, 1, ?1)", [now()])?;
    let new_id = tx.last_insert_rowid();
    for a in &moved {
        tx.execute("UPDATE trip_assets SET trip_id = ?1 WHERE asset_id = ?2", params![new_id, a])?;
    }
    touch(&tx, id)?;
    refresh_trip(&tx, id, false)?;
    refresh_trip(&tx, new_id, true)?;
    tx.commit()?;
    Ok(new_id)
}

/// Delete a trip. Its items stay in the library and are kept out of automatic detection so it does not come back.
pub fn delete(conn: &mut Connection, id: i64) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute("INSERT OR IGNORE INTO trip_excluded (asset_id) SELECT asset_id FROM trip_assets WHERE trip_id = ?1", [id])?;
    tx.execute("DELETE FROM trips WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const ZURICH: (f64, f64) = (47.37, 8.54);
    const LISBON: (f64, f64) = (38.72, -9.14);
    const SINTRA: (f64, f64) = (38.80, -9.38);
    const BERLIN: (f64, f64) = (52.52, 13.40);
    const DAY: i64 = 86_400;
    const T0: i64 = 1_700_000_000; // 2023-11-14

    fn pt(id: i64, day: f64, at: (f64, f64)) -> Pt {
        Pt { id, t: T0 + (day * DAY as f64) as i64, lat: at.0, lon: at.1 }
    }

    #[test]
    fn haversine_known_distance() {
        let d = haversine_km(ZURICH, BERLIN);
        assert!((d - 670.0).abs() < 15.0, "{d}");
    }

    #[test]
    fn home_is_where_most_days_are_not_most_photos() {
        let mut pts: Vec<Pt> = (0..30).map(|d| pt(d, d as f64, ZURICH)).collect();
        pts.extend((0..300).map(|i| pt(100 + i, 40.0 + (i as f64) * 0.001, LISBON))); // one very busy day on holiday
        let h = detect_home(&pts).unwrap();
        assert!(haversine_km((h.lat, h.lon), ZURICH) < 5.0);
        assert!(detect_home(&[]).is_none());
    }

    #[test]
    fn segmentation_table() {
        let home = [Home { lat: ZURICH.0, lon: ZURICH.1 }];
        let p = Params::default();
        // (description, points, expected trips as index lists)
        let cases: Vec<(&str, Vec<Pt>, Vec<Vec<usize>>)> = vec![
            ("all at home", vec![pt(1, 0.0, ZURICH), pt(2, 1.0, ZURICH)], vec![]),
            ("one far photo is not a trip", vec![pt(1, 0.0, ZURICH), pt(2, 1.0, LISBON), pt(3, 2.0, ZURICH)], vec![]),
            (
                "a week away",
                vec![pt(1, 0.0, ZURICH), pt(2, 1.0, LISBON), pt(3, 2.0, LISBON), pt(4, 3.0, SINTRA), pt(5, 8.0, ZURICH)],
                vec![vec![1, 2, 3]],
            ),
            ("35 h pause stays one trip", vec![pt(1, 0.0, LISBON), pt(2, 1.45, LISBON)], vec![vec![0, 1]]),
            ("37 h pause splits", vec![pt(1, 0.0, LISBON), pt(2, 0.1, LISBON), pt(3, 1.7, BERLIN), pt(4, 1.8, BERLIN)], vec![vec![0, 1], vec![2, 3]]),
            (
                "back home in between splits",
                vec![pt(1, 0.0, LISBON), pt(2, 0.2, LISBON), pt(3, 0.5, ZURICH), pt(4, 0.8, LISBON), pt(5, 0.9, LISBON)],
                vec![vec![0, 1], vec![3, 4]],
            ),
        ];
        for (name, pts, want) in cases {
            assert_eq!(segment(&pts, &home, &p, 2), want, "{name}");
        }
        assert!(segment(&[pt(1, 0.0, LISBON), pt(2, 0.1, LISBON)], &[], &p, 2).is_empty(), "no home, no trips");
        let near = Params { min_km: 1000.0, ..p };
        assert!(segment(&[pt(1, 0.0, BERLIN), pt(2, 0.1, BERLIN)], &home, &near, 2).is_empty(), "threshold is configurable");
    }

    #[test]
    fn naming() {
        let v = |c: &str, cc: &str, n: usize| vec![(c.to_string(), cc.to_string(), String::new()); n];
        assert_eq!(name_trip(&v("Lisbon", "PT", 3)), "Lisbon, Portugal");
        let districts = vec![("Mitte".to_string(), "DE".to_string(), "Berlin".to_string()); 2];
        assert_eq!(name_trip(&districts), "Berlin, Germany", "region beats a district name");
        let mut two = v("Lisbon", "PT", 3);
        two.extend(v("Madrid", "ES", 2));
        assert_eq!(name_trip(&two), "Portugal & Spain");
        let mut many = two.clone();
        many.extend(v("Paris", "FR", 1));
        many.extend(v("Rome", "IT", 1));
        assert_eq!(name_trip(&many), "Portugal, Spain, France & 1 more");
        assert_eq!(name_trip(&[]), "Trip");
        assert_eq!(place_chips(&[("A".into(), "X".into(), "".into()), ("B".into(), "X".into(), "".into()), ("A".into(), "X".into(), "".into()), ("C".into(), "X".into(), "".into())], 2), ["A", "B"]);
    }

    #[test]
    fn offline_geocoder_finds_the_country() {
        let (_, cc, _) = place_at(LISBON.0, LISBON.1);
        assert_eq!(cc, "PT");
        assert_eq!(country_name(&cc), "Portugal");
    }

    fn add_asset(conn: &Connection, i: i64, day: f64, at: Option<(f64, f64)>) -> i64 {
        conn.execute(
            "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, lat, lon, imported_at)
             VALUES ('photo', 'p', 1, ?1, ?2, 0, 'exif', ?3, ?4, 0)",
            params![vec![i as u8, (i >> 8) as u8], T0 + (day * DAY as f64) as i64, at.map(|a| a.0), at.map(|a| a.1)],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    /// 20 days at home, a Lisbon trip with two un-geotagged shots in its window, and a later Berlin trip.
    fn library() -> Connection {
        let mut conn = db::open_in_memory().unwrap();
        for d in 0..20 {
            add_asset(&conn, d, d as f64 * 0.99, Some(ZURICH));
        }
        for (i, d) in [30.0, 30.4, 31.0, 32.0, 33.0].iter().enumerate() {
            add_asset(&conn, 100 + i as i64, *d, Some(if i == 3 { SINTRA } else { LISBON }));
        }
        add_asset(&conn, 200, 31.5, None); // WhatsApp-like: no GPS, inside the window
        add_asset(&conn, 201, 34.9, None); // after the trip: stays out
        for (i, d) in [60.0, 60.5, 61.0].iter().enumerate() {
            add_asset(&conn, 300 + i as i64, *d, Some(BERLIN));
        }
        detect(&mut conn).unwrap();
        conn
    }

    #[test]
    fn detect_builds_named_trips_and_infers_gps_less_items() {
        let conn = library();
        let o = list_trips(&conn).unwrap();
        assert_eq!(o.trips.len(), 2);
        assert_eq!(o.unreviewed, 2);
        let berlin = &o.trips[0];
        assert_eq!(berlin.name, "Berlin, Germany");
        let lisbon = &o.trips[1];
        assert_eq!(lisbon.name, "Lisbon, Portugal");
        assert_eq!((lisbon.items, lisbon.inferred), (6, 1));
        assert!(lisbon.auto && lisbon.cover_id.is_some());
        assert!(lisbon.day_count >= 4);
        let d = get_trip(&conn, lisbon.id).unwrap();
        assert!(d.days.iter().any(|x| x.place.is_some()));
        assert_eq!(d.days.iter().map(|x| x.items).sum::<i64>(), 6);
        // running it again is idempotent
        let mut conn = conn;
        let s = detect(&mut conn).unwrap();
        assert_eq!((s.trips, s.new_trips), (2, 2));
        assert_eq!(list_trips(&conn).unwrap().trips.len(), 2);
    }

    #[test]
    fn trip_view_lists_oldest_first_and_can_hide_inferred() {
        use crate::query::{get_items, get_sections, Filter};
        let conn = library();
        let lisbon = list_trips(&conn).unwrap().trips.pop().unwrap();
        let f = Filter { trip_id: Some(lisbon.id), ..Default::default() };
        let items = get_items(&conn, 0, 50, &f).unwrap();
        assert_eq!(items.len(), 6);
        assert!(items.windows(2).all(|w| w[0].taken_at_utc <= w[1].taken_at_utc), "oldest first");
        assert_eq!(items.iter().filter(|i| i.inferred).count(), 1);
        let secs = get_sections(&conn, "day", &f).unwrap();
        assert!(secs.windows(2).all(|w| w[0].key < w[1].key));
        assert_eq!(secs.iter().map(|s| s.photos).sum::<i64>(), 6);
        let hidden = Filter { hide_inferred: true, ..f };
        assert_eq!(get_items(&conn, 0, 50, &hidden).unwrap().len(), 5);
        // the library itself is unaffected and still newest first
        let all = get_items(&conn, 0, 100, &Filter::default()).unwrap();
        assert!(all.windows(2).all(|w| w[0].taken_at_utc >= w[1].taken_at_utc) && all.iter().all(|i| !i.inferred));
    }

    #[test]
    fn edits_protect_a_trip_from_regeneration() {
        let mut conn = library();
        let lisbon = list_trips(&conn).unwrap().trips.pop().unwrap();
        rename(&conn, lisbon.id, "Holiday").unwrap();
        // a new photo arrives during the trip: the edited trip absorbs it instead of a second trip appearing
        let late = add_asset(&conn, 400, 32.5, Some(LISBON));
        detect(&mut conn).unwrap();
        let o = list_trips(&conn).unwrap();
        assert_eq!(o.trips.len(), 2);
        let t = o.trips.iter().find(|t| t.name == "Holiday").unwrap();
        assert!(!t.auto && t.items == 7);
        assert_eq!(trip_of(&conn, late).unwrap().unwrap().1, "Holiday");
        assert!(rename(&conn, t.id, "  ").is_err());
    }

    #[test]
    fn remove_keeps_items_out_and_delete_does_not_come_back() {
        let mut conn = library();
        let t = list_trips(&conn).unwrap().trips.pop().unwrap();
        let first = conn.query_row("SELECT asset_id FROM trip_assets WHERE trip_id = ?1 ORDER BY asset_id LIMIT 1", [t.id], |r| r.get::<_, i64>(0)).unwrap();
        remove_items(&mut conn, t.id, &[first]).unwrap();
        detect(&mut conn).unwrap();
        assert!(trip_of(&conn, first).unwrap().is_none());
        assert_eq!(list_trips(&conn).unwrap().trips.iter().find(|x| x.id == t.id).unwrap().items, 5);
        // delete the Berlin trip; regeneration leaves it deleted
        let berlin = list_trips(&conn).unwrap().trips.remove(0);
        delete(&mut conn, berlin.id).unwrap();
        detect(&mut conn).unwrap();
        assert!(list_trips(&conn).unwrap().trips.iter().all(|x| x.name != "Berlin, Germany"));
    }

    #[test]
    fn split_and_merge_round_trip() {
        let mut conn = library();
        let lisbon = list_trips(&conn).unwrap().trips.pop().unwrap();
        let second_day = chrono::DateTime::from_timestamp(T0 + 32 * DAY, 0).unwrap().format("%Y-%m-%d").to_string();
        let new_id = split(&mut conn, lisbon.id, &second_day).unwrap();
        let o = list_trips(&conn).unwrap();
        assert_eq!(o.trips.len(), 3);
        assert_eq!(o.trips.iter().map(|t| t.items).sum::<i64>(), 6 + 3);
        assert!(split(&mut conn, lisbon.id, "2000-01-01").is_err(), "splitting outside the trip is refused");
        let kept = merge(&mut conn, &[new_id, lisbon.id]).unwrap();
        assert_eq!(kept, lisbon.id, "the earliest trip survives");
        let merged = get_trip(&conn, lisbon.id).unwrap();
        assert_eq!(merged.card.items, 6);
        assert!(merge(&mut conn, &[lisbon.id]).is_err());
    }

    #[test]
    fn trashed_items_leave_trips_and_empty_trips_vanish() {
        let conn = library();
        let o = list_trips(&conn).unwrap();
        let berlin = &o.trips[0];
        conn.execute("UPDATE assets SET trashed_at = 1 WHERE id IN (SELECT asset_id FROM trip_assets WHERE trip_id = ?1)", [berlin.id]).unwrap();
        assert_eq!(list_trips(&conn).unwrap().trips.len(), 1);
    }

    #[test]
    fn a_trip_in_the_trash_comes_back_when_restored() {
        let conn = library();
        let id = list_trips(&conn).unwrap().trips[0].id;
        conn.execute("UPDATE assets SET trashed_at = 1 WHERE id IN (SELECT asset_id FROM trip_assets WHERE trip_id = ?1)", [id]).unwrap();
        refresh_trip(&conn, id, false).unwrap();
        assert!(list_trips(&conn).unwrap().trips.iter().all(|t| t.id != id), "out of sight");
        conn.execute("UPDATE assets SET trashed_at = NULL", []).unwrap();
        assert!(list_trips(&conn).unwrap().trips.iter().any(|t| t.id == id));
        conn.execute("DELETE FROM trip_assets WHERE trip_id = ?1", [id]).unwrap();
        refresh_trip(&conn, id, false).unwrap();
        let left: i64 = conn.query_row("SELECT count(*) FROM trips WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "really empty: gone");
    }

    #[test]
    fn manual_home_overrides_detection() {
        let mut conn = library();
        let s = TripSettings { homes: vec![Home { lat: BERLIN.0, lon: BERLIN.1 }], homes_auto: false, min_km: 50.0, gap_hours: 36.0, home_names: vec![] };
        set_settings(&mut conn, &s).unwrap();
        let o = list_trips(&conn).unwrap();
        // living in Berlin: Zurich and Lisbon are now the trips, ordinary Zurich days (one per day) cluster into one long trip
        assert!(o.trips.iter().any(|t| t.name.contains("Portugal")));
        assert!(get_settings(&conn).homes_auto == false);
        assert!(set_settings(&mut conn, &TripSettings { min_km: 0.0, ..s }).is_err());
    }
}
