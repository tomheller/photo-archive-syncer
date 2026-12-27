//! Near-duplicate photos: 128-bit difference hash (horizontal + vertical dHash) → BK-tree candidates →
//! aspect-ratio and luminance-signature confirmation → union-find groups → primary recommendation.
//! Nothing here deletes anything: groups are proposals, merging moves copies to the trash (reversible).

use crate::{ingest, thumbs};
use anyhow::{bail, Context, Result};
use image::{imageops::FilterType, DynamicImage};
use rayon::prelude::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub const SIG_LEN: usize = 256; // 16 x 16 luminance

/// Detection thresholds for the user-facing Strict / Normal / Loose sensitivity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tolerance {
    /// Maximum Hamming distance out of 128 bits.
    pub max_bits: u32,
    /// Maximum mean absolute luminance difference (0-255) between signatures, brightness-offset removed.
    pub max_mse: f32,
}

pub fn tolerance(level: &str) -> Tolerance {
    match level {
        "strict" => Tolerance { max_bits: 8, max_mse: 6.0 },
        "loose" => Tolerance { max_bits: 24, max_mse: 18.0 },
        _ => Tolerance { max_bits: 16, max_mse: 12.0 },
    }
}

const VERY_SIMILAR_BITS: u32 = 8;
const EXACT_BITS: u32 = 2;
const EXACT_MSE: f32 = 2.0;
const ASPECT_TOLERANCE: f64 = 0.02;
const MAX_MEAN_SHIFT: f32 = 40.0; // different overall brightness = a different picture, even if shapes agree

// ---------- hashing ----------

pub fn signature(img: &DynamicImage) -> ([u8; 16], Vec<u8>) {
    let h = img.resize_exact(9, 8, FilterType::Triangle).to_luma8();
    let v = img.resize_exact(8, 9, FilterType::Triangle).to_luma8();
    let (mut hb, mut vb) = (0u64, 0u64);
    for y in 0..8 {
        for x in 0..8 {
            hb = (hb << 1) | (h.get_pixel(x, y)[0] > h.get_pixel(x + 1, y)[0]) as u64;
            vb = (vb << 1) | (v.get_pixel(x, y)[0] > v.get_pixel(x, y + 1)[0]) as u64;
        }
    }
    let hash = (((hb as u128) << 64) | vb as u128).to_be_bytes();
    (hash, img.resize_exact(16, 16, FilterType::Triangle).to_luma8().into_raw())
}

pub fn hash_u128(b: &[u8]) -> Option<u128> {
    Some(u128::from_be_bytes(<[u8; 16]>::try_from(b).ok()?))
}

#[inline]
pub fn distance(a: u128, b: u128) -> u32 {
    (a ^ b).count_ones()
}

/// Mean absolute difference between two luminance signatures after removing the overall brightness offset.
/// Returns infinity when the average brightness differs too much to be the same picture.
pub fn sig_difference(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != SIG_LEN || b.len() != SIG_LEN {
        return f32::INFINITY;
    }
    let mean = |s: &[u8]| s.iter().map(|&v| v as f32).sum::<f32>() / SIG_LEN as f32;
    let (ma, mb) = (mean(a), mean(b));
    if (ma - mb).abs() > MAX_MEAN_SHIFT {
        return f32::INFINITY;
    }
    a.iter().zip(b).map(|(&x, &y)| ((x as f32 - ma) - (y as f32 - mb)).abs()).sum::<f32>() / SIG_LEN as f32
}

// ---------- BK-tree over Hamming distance ----------

pub struct BkTree {
    nodes: Vec<BkNode>,
}
struct BkNode {
    hash: u128,
    item: usize,
    children: Vec<(u32, usize)>,
}

impl BkTree {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    pub fn insert(&mut self, hash: u128, item: usize) {
        if self.nodes.is_empty() {
            self.nodes.push(BkNode { hash, item, children: vec![] });
            return;
        }
        let mut cur = 0;
        loop {
            let d = distance(hash, self.nodes[cur].hash);
            match self.nodes[cur].children.iter().find(|(cd, _)| *cd == d) {
                Some(&(_, next)) => cur = next,
                None => {
                    let id = self.nodes.len();
                    self.nodes.push(BkNode { hash, item, children: vec![] });
                    self.nodes[cur].children.push((d, id));
                    return;
                }
            }
        }
    }

    /// All items within `radius` bits of `hash`, with their distance.
    pub fn within(&self, hash: u128, radius: u32) -> Vec<(usize, u32)> {
        let mut out = vec![];
        if self.nodes.is_empty() {
            return out;
        }
        let mut stack = vec![0usize];
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n];
            let d = distance(hash, node.hash);
            if d <= radius {
                out.push((node.item, d));
            }
            for &(cd, child) in &node.children {
                if cd + radius >= d && cd <= d + radius {
                    stack.push(child);
                }
            }
        }
        out
    }
}

// ---------- grouping ----------

#[derive(Debug, Clone)]
pub struct Cand {
    pub id: i64,
    pub hash: u128,
    pub sig: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub size: i64,
    pub has_gps: bool,
    pub imported_at: i64,
}

impl Cand {
    fn aspect(&self) -> f64 {
        self.width.max(1) as f64 / self.height.max(1) as f64
    }
    fn pixels(&self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Exact,
    Very,
    Similar,
}
impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Exact => "exact",
            Tier::Very => "very",
            Tier::Similar => "similar",
        }
    }
}

#[derive(Debug)]
pub struct Group {
    pub members: Vec<usize>, // indexes into the candidate slice
    pub tier: Tier,
    pub max_distance: u32,
    pub primary: usize,
}

struct Dsu(Vec<usize>);
impl Dsu {
    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.0[ra] = rb;
        }
    }
}

/// Find groups of near-identical photos. `dismissed` holds pairs (a < b) the user said are not duplicates.
pub fn find_groups(c: &[Cand], tol: Tolerance, dismissed: &std::collections::HashSet<(i64, i64)>) -> Vec<Group> {
    let mut tree = BkTree::new();
    for (i, x) in c.iter().enumerate() {
        tree.insert(x.hash, i);
    }
    // candidate edges, in parallel; keep each pair once (i < j)
    let edges: Vec<(usize, usize, u32, bool)> = (0..c.len())
        .into_par_iter()
        .flat_map(|i| {
            let mut out = vec![];
            for (j, d) in tree.within(c[i].hash, tol.max_bits) {
                if j <= i {
                    continue;
                }
                let (a, b) = (&c[i], &c[j]);
                if (a.aspect() / b.aspect() - 1.0).abs() > ASPECT_TOLERANCE {
                    continue;
                }
                let diff = sig_difference(&a.sig, &b.sig);
                if diff > tol.max_mse || dismissed.contains(&(a.id.min(b.id), a.id.max(b.id))) {
                    continue;
                }
                let same_dims = a.width == b.width && a.height == b.height;
                out.push((i, j, d, d <= EXACT_BITS && same_dims && diff <= EXACT_MSE));
            }
            out
        })
        .collect();

    let mut dsu = Dsu((0..c.len()).collect());
    for &(i, j, ..) in &edges {
        dsu.union(i, j);
    }
    let mut by_root: HashMap<usize, (Vec<usize>, u32, bool)> = HashMap::new();
    for &(i, j, d, exact) in &edges {
        let e = by_root.entry(dsu.find(i)).or_insert_with(|| (vec![], 0, true));
        e.0.extend([i, j]);
        e.1 = e.1.max(d);
        e.2 &= exact;
    }
    let mut groups: Vec<Group> = by_root
        .into_values()
        .map(|(mut members, max_d, all_exact)| {
            members.sort_unstable();
            members.dedup();
            let tier = if all_exact { Tier::Exact } else if max_d <= VERY_SIMILAR_BITS { Tier::Very } else { Tier::Similar };
            let primary = *members.iter().min_by_key(|&&m| primary_key(&c[m])).unwrap();
            Group { members, tier, max_distance: max_d, primary }
        })
        .collect();
    groups.sort_by_key(|g| c[g.members[0]].id);
    groups
}

/// Lower sorts first = better original (plan 6.3): pixel count → has location → file size → earliest import.
fn primary_key(c: &Cand) -> (std::cmp::Reverse<u64>, bool, std::cmp::Reverse<i64>, i64, i64) {
    (std::cmp::Reverse(c.pixels()), !c.has_gps, std::cmp::Reverse(c.size), c.imported_at, c.id)
}

/// One-line, plain-language reason for the recommendation ("Higher resolution, original location").
pub fn reason(members: &[&Cand], primary: &Cand) -> String {
    let others: Vec<_> = members.iter().filter(|m| m.id != primary.id).collect();
    let mut parts = vec![];
    if others.iter().any(|o| o.pixels() < primary.pixels()) {
        parts.push("Higher resolution".to_string());
    }
    if primary.has_gps && others.iter().any(|o| !o.has_gps) {
        parts.push("has location".to_string());
    }
    if parts.is_empty() && others.iter().any(|o| o.size < primary.size) {
        parts.push("Larger file".to_string());
    }
    if parts.is_empty() {
        parts.push("Imported first".to_string());
    }
    let mut s = parts.join(", ");
    if let Some(c) = s.get_mut(0..1) {
        c.make_ascii_uppercase();
    }
    s
}

// ---------- scan job ----------

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub hashed: usize,
    pub groups: usize,
    pub exact: usize,
    pub very: usize,
    pub similar: usize,
    pub reclaimable_bytes: i64,
    pub cancelled: bool,
}

/// Compute signatures for photos that don't have one yet, using the cached 256 px thumbnails (no re-decoding of originals).
fn hash_missing(conn: &mut Connection, library: &Path, cancel: &AtomicBool, on_progress: &mut dyn FnMut(usize, usize)) -> Result<usize> {
    let todo: Vec<(i64, Vec<u8>)> = {
        let mut stmt = conn.prepare(
            "SELECT id, content_hash FROM assets WHERE kind = 'photo' AND has_thumb = 1 AND phash IS NULL AND trashed_at IS NULL",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let total = todo.len();
    on_progress(0, total);
    let mut done = 0;
    for chunk in todo.chunks(128) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let computed: Vec<(i64, Option<([u8; 16], Vec<u8>)>)> = chunk
            .par_iter()
            .map(|(id, hash)| {
                let p = thumbs::thumb_path(library, 256, &ingest::hex(hash));
                (*id, image::open(p).ok().map(|img| signature(&img)))
            })
            .collect();
        let tx = conn.transaction()?;
        for (id, sig) in computed {
            if let Some((h, s)) = sig {
                tx.execute("UPDATE assets SET phash = ?1, sig = ?2 WHERE id = ?3", params![h.as_slice(), s, id])?;
            }
        }
        tx.commit()?;
        done += chunk.len();
        on_progress(done, total);
    }
    Ok(done)
}

fn load_candidates(conn: &Connection) -> Result<Vec<Cand>> {
    let mut stmt = conn.prepare(
        "SELECT id, phash, sig, width, height, size_bytes, lat IS NOT NULL, imported_at, orientation FROM assets
         WHERE kind = 'photo' AND trashed_at IS NULL AND phash IS NOT NULL AND sig IS NOT NULL AND width IS NOT NULL AND height IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |r| {
        let (w, h): (u32, u32) = (r.get(3)?, r.get(4)?);
        let orientation: Option<u8> = r.get(8)?;
        // EXIF orientations 5-8 are rotated 90°: the displayed aspect ratio is the inverse of the stored one.
        let (width, height) = if matches!(orientation, Some(5..=8)) { (h, w) } else { (w, h) };
        let phash: Vec<u8> = r.get(1)?;
        Ok((hash_u128(&phash), Cand { id: r.get(0)?, hash: 0, sig: r.get(2)?, width, height, size: r.get(5)?, has_gps: r.get(6)?, imported_at: r.get(7)? }))
    })?;
    let mut out = vec![];
    for row in rows {
        let (h, mut c) = row?;
        if let Some(h) = h {
            c.hash = h;
            out.push(c);
        }
    }
    Ok(out)
}

/// Hash new photos, regroup everything that is still open, and store the result. Resolved groups are left alone.
pub fn scan(conn: &mut Connection, library: &Path, level: &str, cancel: &AtomicBool, on_progress: &mut dyn FnMut(usize, usize)) -> Result<ScanSummary> {
    let mut summary = ScanSummary { hashed: hash_missing(conn, library, cancel, on_progress)?, ..Default::default() };
    if cancel.load(Ordering::Relaxed) {
        summary.cancelled = true;
        return Ok(summary);
    }
    let cands = load_candidates(conn)?;
    let dismissed: std::collections::HashSet<(i64, i64)> = {
        let mut stmt = conn.prepare("SELECT a, b FROM dup_dismissed")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    // Items already merged are in the trash (excluded above); items in a merged group's primary can still match new imports.
    let groups = find_groups(&cands, tolerance(level), &dismissed);

    let now = ingest_now();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM dup_groups WHERE status = 'open'", [])?;
    for g in &groups {
        tx.execute(
            "INSERT INTO dup_groups (tier, status, max_distance, created_at) VALUES (?1, 'open', ?2, ?3)",
            params![g.tier.as_str(), g.max_distance, now],
        )?;
        let gid = tx.last_insert_rowid();
        let p = &cands[g.primary];
        for &m in &g.members {
            let d = distance(p.hash, cands[m].hash);
            tx.execute(
                "INSERT INTO dup_members (group_id, asset_id, is_primary, distance) VALUES (?1, ?2, ?3, ?4)",
                params![gid, cands[m].id, (m == g.primary) as i64, d],
            )?;
        }
        match g.tier {
            Tier::Exact => summary.exact += 1,
            Tier::Very => summary.very += 1,
            Tier::Similar => summary.similar += 1,
        }
        summary.reclaimable_bytes += g.members.iter().filter(|&&m| m != g.primary).map(|&m| cands[m].size).sum::<i64>();
    }
    summary.groups = groups.len();
    crate::db::set_setting(&tx, "dup_last_scan", &now.to_string())?;
    tx.commit()?;
    Ok(summary)
}

fn ingest_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ---------- queries for the UI ----------

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub asset_id: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub size_bytes: i64,
    pub is_primary: bool,
    pub has_location: bool,
    pub favorite: bool,
    pub taken_at_utc: i64,
    pub utc_offset_min: i64,
    pub has_thumb: bool,
    /// Where this copy was seen, in plain words: "Import · Holiday", "Alex's Pixel 8", "WhatsApp — Family".
    pub sources: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GroupInfo {
    pub id: i64,
    pub tier: String,
    pub status: String,
    pub members: Vec<Member>,
    pub reclaimable_bytes: i64,
    pub newest_taken: i64,
    pub reason: String,
}

#[derive(Debug, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub exact: i64,
    pub very: i64,
    pub similar: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub counts: Counts,
    pub reclaimable_bytes: i64,
    pub last_scan: Option<i64>,
    pub groups: Vec<GroupInfo>,
}

fn source_label(kind: &str, name: &str, chat: Option<&str>) -> String {
    if let Some(c) = chat {
        return format!("WhatsApp — {c}");
    }
    let last = name.trim_end_matches('/').rsplit('/').next().unwrap_or(name);
    match kind {
        "folder" => format!("Import · {last}"),
        "takeout" => "Google Photos".to_string(),
        _ => name.to_string(),
    }
}

fn load_group(conn: &Connection, id: i64) -> Result<Option<GroupInfo>> {
    let head: Option<(String, String)> = conn.query_row("SELECT tier, status FROM dup_groups WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((tier, status)) = head else { return Ok(None) };
    let mut stmt = conn.prepare(
        "SELECT a.id, a.width, a.height, a.size_bytes, m.is_primary, a.lat IS NOT NULL, a.is_favorite, a.taken_at_utc, a.utc_offset_min, a.has_thumb, a.imported_at
         FROM dup_members m JOIN assets a ON a.id = m.asset_id
         WHERE m.group_id = ?1 AND (a.trashed_at IS NULL OR ?2 != 'open') ORDER BY m.is_primary DESC, a.id",
    )?;
    let mut members: Vec<(Member, i64)> = stmt
        .query_map(params![id, status], |r| {
            Ok((
                Member {
                    asset_id: r.get(0)?, width: r.get(1)?, height: r.get(2)?, size_bytes: r.get(3)?, is_primary: r.get::<_, i64>(4)? != 0,
                    has_location: r.get(5)?, favorite: r.get::<_, i64>(6)? != 0, taken_at_utc: r.get(7)?, utc_offset_min: r.get(8)?,
                    has_thumb: r.get::<_, i64>(9)? != 0, sources: vec![],
                },
                r.get::<_, i64>(10)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut occ = conn.prepare(
        "SELECT s.kind, s.name, c.display_name FROM occurrences o JOIN sources s ON s.id = o.source_id LEFT JOIN chats c ON c.id = o.chat_id WHERE o.asset_id = ?1 ORDER BY o.id",
    )?;
    for (m, _) in members.iter_mut() {
        let labels = occ.query_map([m.asset_id], |r| Ok(source_label(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.as_deref())))?;
        for l in labels {
            let l = l?;
            if !m.sources.contains(&l) {
                m.sources.push(l);
            }
        }
    }
    let cands: Vec<Cand> = members
        .iter()
        .map(|(m, imported)| Cand { id: m.asset_id, hash: 0, sig: vec![], width: m.width.unwrap_or(0) as u32, height: m.height.unwrap_or(0) as u32, size: m.size_bytes, has_gps: m.has_location, imported_at: *imported })
        .collect();
    let primary = cands.iter().min_by_key(|c| primary_key(c)).cloned();
    let reason_s = primary.as_ref().map(|p| reason(&cands.iter().collect::<Vec<_>>(), p)).unwrap_or_default();
    let members: Vec<Member> = members.into_iter().map(|(m, _)| m).collect();
    let reclaimable = members.iter().filter(|m| !m.is_primary).map(|m| m.size_bytes).sum();
    let newest = members.iter().map(|m| m.taken_at_utc).max().unwrap_or(0);
    Ok(Some(GroupInfo { id, tier, status, members, reclaimable_bytes: reclaimable, newest_taken: newest, reason: reason_s }))
}

pub fn get_group(conn: &Connection, id: i64) -> Result<GroupInfo> {
    load_group(conn, id)?.context("group not found")
}

/// Open groups with at least two live copies, filtered by tier and sorted by what you'd reclaim or by date.
pub fn overview(conn: &Connection, tier: Option<&str>, sort: &str) -> Result<Overview> {
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT id FROM dup_groups WHERE status = 'open' ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut all: Vec<GroupInfo> = vec![];
    for id in ids {
        if let Some(g) = load_group(conn, id)? {
            if g.members.len() >= 2 {
                all.push(g);
            }
        }
    }
    let mut counts = Counts::default();
    for g in &all {
        match g.tier.as_str() {
            "exact" => counts.exact += 1,
            "very" => counts.very += 1,
            _ => counts.similar += 1,
        }
    }
    let reclaimable_bytes = all.iter().map(|g| g.reclaimable_bytes).sum();
    let mut groups: Vec<GroupInfo> = all.into_iter().filter(|g| tier.map_or(true, |t| g.tier == t)).collect();
    if sort == "date" {
        groups.sort_by(|a, b| b.newest_taken.cmp(&a.newest_taken).then(a.id.cmp(&b.id)));
    } else {
        groups.sort_by(|a, b| b.reclaimable_bytes.cmp(&a.reclaimable_bytes).then(a.id.cmp(&b.id)));
    }
    let last_scan = crate::db::get_setting(conn, "dup_last_scan")?.and_then(|s| s.parse().ok());
    Ok(Overview { counts, reclaimable_bytes, last_scan, groups })
}

// ---------- merge / undo / dismiss ----------

#[derive(Serialize, Deserialize)]
struct PrimaryBefore {
    favorite: i64,
    favorited_at: Option<i64>,
    lat: Option<f64>,
    lon: Option<f64>,
    geo_source: Option<String>,
    taken_at_utc: i64,
    utc_offset_min: i64,
    taken_at_source: String,
}

#[derive(Serialize, Deserialize)]
struct Undo {
    primary_id: i64,
    before: PrimaryBefore,
    /// (occurrence id, asset id it belonged to before the merge)
    moved: Vec<(i64, i64)>,
    trashed: Vec<i64>,
    /// Albums the kept copy was added to.
    #[serde(default)]
    albums: Vec<i64>,
    /// (album, cover it had before)
    #[serde(default)]
    album_covers: Vec<(i64, i64)>,
    /// The trip the kept copy joined.
    #[serde(default)]
    trip: Option<i64>,
    /// (trip, cover it had before)
    #[serde(default)]
    trip_covers: Vec<(i64, i64)>,
    /// (calendar setting, slot, photo it held before)
    #[serde(default)]
    picks: Vec<(String, u32, i64)>,
}

/// The copy that stands for `id` now: itself, or what it was merged into (which may have been merged again since).
pub fn kept_copy(conn: &Connection, id: i64) -> Result<i64> {
    let mut cur = id;
    for _ in 0..32 {
        let next: Option<i64> = conn
            .query_row(
                "SELECT g.primary_id FROM dup_members m JOIN dup_groups g ON g.id = m.group_id JOIN assets a ON a.id = m.asset_id
                 WHERE m.asset_id = ?1 AND a.trashed_at IS NOT NULL AND g.status = 'merged' AND g.primary_id <> ?1
                   AND EXISTS (SELECT 1 FROM assets p WHERE p.id = g.primary_id)
                 ORDER BY g.resolved_at DESC, g.id DESC LIMIT 1",
                [cur],
                |r| r.get(0),
            )
            .optional()?;
        match next { Some(n) if n != id => cur = n, _ => break }
    }
    Ok(cur)
}

fn date_rank(source: &str) -> i32 {
    match source {
        "manual" => 4,
        "exif" | "video_meta" => 3,
        "filename" => 2,
        _ => 1,
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MergeResult {
    pub group_id: i64,
    pub copies_trashed: usize,
    pub bytes_reclaimable: i64,
}

/// Merge a group into `primary_id`. Lossless for context: favorites are OR-ed, location and the best date are
/// carried over, every place a copy was seen (chat, phone, folder) now points at the primary, and the other
/// files go to the trash where they can be restored.
pub fn merge_group(conn: &mut Connection, group_id: i64, primary_id: i64) -> Result<MergeResult> {
    let tx = conn.transaction()?;
    let status: String = tx.query_row("SELECT status FROM dup_groups WHERE id = ?1", [group_id], |r| r.get(0)).context("group not found")?;
    if status != "open" {
        bail!("this group has already been resolved");
    }
    let live: Vec<i64> = {
        let mut stmt = tx.prepare("SELECT m.asset_id FROM dup_members m JOIN assets a ON a.id = m.asset_id WHERE m.group_id = ?1 AND a.trashed_at IS NULL")?;
        let rows = stmt.query_map([group_id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if !live.contains(&primary_id) {
        bail!("the copy to keep is not part of this group");
    }
    let others: Vec<i64> = live.iter().copied().filter(|&i| i != primary_id).collect();
    if others.is_empty() {
        bail!("there is nothing left to merge");
    }

    let before: PrimaryBefore = tx.query_row(
        "SELECT is_favorite, favorited_at, lat, lon, geo_source, taken_at_utc, utc_offset_min, taken_at_source FROM assets WHERE id = ?1",
        [primary_id],
        |r| Ok(PrimaryBefore { favorite: r.get(0)?, favorited_at: r.get(1)?, lat: r.get(2)?, lon: r.get(3)?, geo_source: r.get(4)?, taken_at_utc: r.get(5)?, utc_offset_min: r.get(6)?, taken_at_source: r.get(7)? }),
    )?;

    let mut fav = before.favorite != 0;
    let mut fav_at = before.favorited_at;
    let (mut lat, mut lon, mut geo) = (before.lat, before.lon, before.geo_source.clone());
    let (mut when, mut off, mut when_src) = (before.taken_at_utc, before.utc_offset_min, before.taken_at_source.clone());
    let mut bytes = 0i64;
    for &o in &others {
        type Row = (i64, Option<i64>, Option<f64>, Option<f64>, Option<String>, i64, i64, String, i64);
        let r: Row = tx.query_row(
            "SELECT is_favorite, favorited_at, lat, lon, geo_source, taken_at_utc, utc_offset_min, taken_at_source, size_bytes FROM assets WHERE id = ?1",
            [o],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
        )?;
        bytes += r.8;
        if r.0 != 0 && !fav {
            fav = true;
            fav_at = r.1;
        }
        if lat.is_none() && r.2.is_some() {
            (lat, lon, geo) = (r.2, r.3, r.4.clone());
        }
        if date_rank(&r.7) > date_rank(&when_src) {
            (when, off, when_src) = (r.5, r.6, r.7.clone());
        }
    }
    tx.execute(
        "UPDATE assets SET is_favorite = ?1, favorited_at = ?2, lat = ?3, lon = ?4, geo_source = ?5, taken_at_utc = ?6, utc_offset_min = ?7, taken_at_source = ?8 WHERE id = ?9",
        params![fav as i64, fav_at, lat, lon, geo, when, off, when_src, primary_id],
    )?;

    let mut moved = vec![];
    for &o in &others {
        let ids: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT id FROM occurrences WHERE asset_id = ?1")?;
            let rows = stmt.query_map([o], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for oid in ids {
            tx.execute("UPDATE occurrences SET asset_id = ?1 WHERE id = ?2", params![primary_id, oid])?;
            moved.push((oid, o));
        }
        tx.execute("UPDATE assets SET trashed_at = ?1 WHERE id = ?2", params![ingest_now(), o])?;
    }
    // Albums, the trip and calendar picks follow the kept copy. The other copies keep their own entries while they are in the
    // trash, so undoing only has to take back what is added here.
    let mut undo = Undo { primary_id, before, moved, trashed: others.clone(), albums: vec![], album_covers: vec![], trip: None, trip_covers: vec![], picks: vec![] };
    for &o in &others {
        let ids = |sql: &str| -> Result<Vec<i64>> { Ok(tx.prepare(sql)?.query_map([o], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?) };
        for album in ids("SELECT album_id FROM album_assets WHERE asset_id = ?1")? {
            if tx.execute("INSERT OR IGNORE INTO album_assets (album_id, asset_id, added_at) SELECT album_id, ?3, added_at FROM album_assets WHERE album_id = ?1 AND asset_id = ?2", params![album, o, primary_id])? > 0 {
                undo.albums.push(album);
            }
        }
        for album in ids("SELECT id FROM albums WHERE cover_asset_id = ?1")? {
            tx.execute("UPDATE albums SET cover_asset_id = ?2 WHERE id = ?1", params![album, primary_id])?;
            undo.album_covers.push((album, o));
        }
        // An item is in one trip at most, and one the user took out of trips stays out.
        for trip in ids("SELECT trip_id FROM trip_assets WHERE asset_id = ?1")? {
            let n = tx.execute(
                "INSERT OR IGNORE INTO trip_assets (trip_id, asset_id, inferred) SELECT trip_id, ?2, inferred FROM trip_assets
                 WHERE asset_id = ?1 AND NOT EXISTS (SELECT 1 FROM trip_excluded WHERE asset_id = ?2)",
                params![o, primary_id],
            )?;
            if n > 0 { undo.trip = Some(trip); }
        }
        for trip in ids("SELECT id FROM trips WHERE cover_id = ?1")? {
            tx.execute("UPDATE trips SET cover_id = ?2 WHERE id = ?1", params![trip, primary_id])?;
            undo.trip_covers.push((trip, o));
        }
        undo.picks.extend(crate::calendar::replace_pick(&tx, o, primary_id)?);
    }
    tx.execute("UPDATE dup_members SET is_primary = (asset_id = ?2) WHERE group_id = ?1", params![group_id, primary_id])?;
    tx.execute(
        "UPDATE dup_groups SET status = 'merged', primary_id = ?2, resolved_at = ?3, undo_json = ?4 WHERE id = ?1",
        params![group_id, primary_id, ingest_now(), serde_json::to_string(&undo)?],
    )?;
    tx.commit()?;
    Ok(MergeResult { group_id, copies_trashed: others.len(), bytes_reclaimable: bytes })
}

/// Reverse a merge: restore the primary's old fields, give occurrences back, and bring the other copies out of the trash.
pub fn undo_merge(conn: &mut Connection, group_id: i64) -> Result<()> {
    let tx = conn.transaction()?;
    let (status, json): (String, Option<String>) = tx.query_row("SELECT status, undo_json FROM dup_groups WHERE id = ?1", [group_id], |r| Ok((r.get(0)?, r.get(1)?))).context("group not found")?;
    if status != "merged" {
        bail!("this group was not merged");
    }
    let undo: Undo = serde_json::from_str(&json.context("nothing to undo")?)?;
    for id in &undo.trashed {
        let exists: bool = tx.query_row("SELECT count(*) FROM assets WHERE id = ?1", [id], |r| Ok(r.get::<_, i64>(0)? > 0))?;
        if !exists {
            bail!("some copies were already deleted permanently, so this can't be undone");
        }
    }
    let b = &undo.before;
    tx.execute(
        "UPDATE assets SET is_favorite = ?1, favorited_at = ?2, lat = ?3, lon = ?4, geo_source = ?5, taken_at_utc = ?6, utc_offset_min = ?7, taken_at_source = ?8 WHERE id = ?9",
        params![b.favorite, b.favorited_at, b.lat, b.lon, b.geo_source, b.taken_at_utc, b.utc_offset_min, b.taken_at_source, undo.primary_id],
    )?;
    for (occ, asset) in &undo.moved {
        tx.execute("UPDATE occurrences SET asset_id = ?1 WHERE id = ?2", params![asset, occ])?;
    }
    for id in &undo.trashed {
        tx.execute("UPDATE assets SET trashed_at = NULL WHERE id = ?1", [id])?;
    }
    let p = undo.primary_id;
    for album in &undo.albums {
        tx.execute("DELETE FROM album_assets WHERE album_id = ?1 AND asset_id = ?2", params![album, p])?;
    }
    for (album, cover) in &undo.album_covers {
        tx.execute("UPDATE albums SET cover_asset_id = ?2 WHERE id = ?1 AND cover_asset_id = ?3", params![album, cover, p])?;
    }
    if let Some(trip) = undo.trip {
        tx.execute("DELETE FROM trip_assets WHERE trip_id = ?1 AND asset_id = ?2", params![trip, p])?;
    }
    for (trip, cover) in &undo.trip_covers {
        tx.execute("UPDATE trips SET cover_id = ?2 WHERE id = ?1 AND cover_id = ?3", params![trip, cover, p])?;
    }
    for (key, slot, old) in &undo.picks {
        crate::calendar::restore_pick(&tx, key, *slot, p, *old)?;
    }
    tx.execute("UPDATE dup_groups SET status = 'open', resolved_at = NULL, undo_json = NULL WHERE id = ?1", [group_id])?;
    tx.commit()?;
    Ok(())
}

/// "Keep all (not duplicates)": never propose any pair from this group again.
pub fn dismiss_group(conn: &mut Connection, group_id: i64) -> Result<()> {
    let tx = conn.transaction()?;
    let ids: Vec<i64> = {
        let mut stmt = tx.prepare("SELECT asset_id FROM dup_members WHERE group_id = ?1 ORDER BY asset_id")?;
        let rows = stmt.query_map([group_id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if ids.is_empty() {
        bail!("group not found");
    }
    for (i, a) in ids.iter().enumerate() {
        for b in &ids[i + 1..] {
            tx.execute("INSERT OR IGNORE INTO dup_dismissed (a, b) VALUES (?1, ?2)", params![a, b])?;
        }
    }
    tx.execute("UPDATE dup_groups SET status = 'dismissed', resolved_at = ?2 WHERE id = ?1", params![group_id, ingest_now()])?;
    tx.commit()?;
    Ok(())
}

/// Merge every open exact-tier group with its recommended primary. Returns the merged group ids (for one-click undo).
pub fn merge_all_exact(conn: &mut Connection) -> Result<Vec<i64>> {
    let ids: Vec<(i64, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT g.id, m.asset_id FROM dup_groups g JOIN dup_members m ON m.group_id = g.id AND m.is_primary = 1
             JOIN assets a ON a.id = m.asset_id AND a.trashed_at IS NULL WHERE g.status = 'open' AND g.tier = 'exact' ORDER BY g.id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut merged = vec![];
    for (gid, pid) in ids {
        if merge_group(conn, gid, pid).is_ok() {
            merged.push(gid);
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use image::{ImageBuffer, Rgb};
    use tempfile::TempDir;

    /// A synthetic "photo" with structure (so dHash has something to bite on): a few soft blobs from a seed.
    fn scene(seed: u32, w: u32, h: u32) -> DynamicImage {
        let blobs: Vec<(f32, f32, f32, [f32; 3])> = (0..6)
            .map(|i| {
                let r = |k: u32| {
                    // splitmix-style mixer so neighbouring seeds give unrelated scenes
                    let mut z = ((seed as u64) << 32 | (i * 16 + k) as u64).wrapping_add(0x9e3779b97f4a7c15);
                    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
                    ((z ^ (z >> 31)) & 0xffff) as f32 / 65535.0
                };
                (r(1), r(2), 0.12 + r(3) * 0.25, [r(4) * 255.0, r(5) * 255.0, r(6) * 255.0])
            })
            .collect();
        DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = [40.0f32; 3];
            for (bx, by, br, col) in &blobs {
                let d = ((u - bx).powi(2) + (v - by).powi(2)).sqrt() / br;
                let wgt = (1.0 - d).max(0.0);
                for k in 0..3 {
                    c[k] = c[k] * (1.0 - wgt) + col[k] * wgt;
                }
            }
            Rgb([c[0] as u8, c[1] as u8, c[2] as u8])
        }))
    }

    fn cand(id: i64, img: &DynamicImage, w: u32, h: u32, size: i64, gps: bool, imported: i64) -> Cand {
        let (hash, sig) = signature(img);
        Cand { id, hash: hash_u128(&hash).unwrap(), sig, width: w, height: h, size, has_gps: gps, imported_at: imported }
    }
    const NO_DISMISSED: Option<std::collections::HashSet<(i64, i64)>> = None;
    fn none() -> std::collections::HashSet<(i64, i64)> { NO_DISMISSED.unwrap_or_default() }

    #[test]
    fn resized_and_recompressed_copies_match_but_different_scenes_do_not() {
        let big = scene(1, 800, 600);
        let small = big.resize_exact(320, 240, FilterType::Lanczos3);
        let other = scene(2, 800, 600);
        let (a, b, c) = (signature(&big), signature(&small), signature(&other));
        let (ha, hb, hc) = (hash_u128(&a.0).unwrap(), hash_u128(&b.0).unwrap(), hash_u128(&c.0).unwrap());
        assert!(distance(ha, hb) <= 8, "copy distance {}", distance(ha, hb));
        assert!(distance(ha, hc) > 24, "different scene distance {}", distance(ha, hc));
        assert!(sig_difference(&a.1, &b.1) < 6.0);
    }

    #[test]
    fn bk_tree_matches_brute_force() {
        let mut state = 0x9e3779b97f4a7c15u128;
        let mut next = || { state = state.wrapping_mul(6364136223846793005u128).wrapping_add(1442695040888963407u128); state };
        let hashes: Vec<u128> = (0..500).map(|_| next()).collect();
        let mut tree = BkTree::new();
        for (i, h) in hashes.iter().enumerate() { tree.insert(*h, i); }
        let q = hashes[7] ^ 0b1011; // 3 bits away from item 7
        let mut got: Vec<usize> = tree.within(q, 10).into_iter().map(|x| x.0).collect();
        got.sort();
        let want: Vec<usize> = (0..500).filter(|&i| distance(q, hashes[i]) <= 10).collect();
        assert_eq!(got, want);
        assert!(got.contains(&7));
        assert!(BkTree::new().within(1, 5).is_empty());
    }

    #[test]
    fn solid_colours_of_different_brightness_are_not_duplicates() {
        let flat = |v: u8| DynamicImage::ImageRgb8(ImageBuffer::from_pixel(64, 64, Rgb([v, v, v])));
        let (a, b) = (signature(&flat(20)), signature(&flat(220)));
        assert_eq!(a.0, b.0, "flat images hash identically…");
        assert!(sig_difference(&a.1, &b.1).is_infinite(), "…so the brightness check must reject them");
    }

    #[test]
    fn groups_use_aspect_ratio_and_dismissals_and_pick_a_sensible_primary() {
        let big = scene(3, 800, 600);
        let small = big.resize_exact(400, 300, FilterType::Lanczos3);
        let cropped = scene(3, 800, 800); // same seed, different aspect ratio
        let c = vec![
            cand(1, &small, 400, 300, 40_000, false, 5),
            cand(2, &big, 800, 600, 160_000, true, 9),
            cand(3, &cropped, 800, 800, 200_000, false, 1),
            cand(4, &scene(9, 800, 600), 800, 600, 150_000, false, 2),
        ];
        let g = find_groups(&c, tolerance("normal"), &none());
        assert_eq!(g.len(), 1, "only 1 and 2 are copies: {g:?}");
        assert_eq!(g[0].members, vec![0, 1]);
        assert_eq!(c[g[0].primary].id, 2, "higher resolution wins");
        let refs: Vec<&Cand> = g[0].members.iter().map(|&m| &c[m]).collect();
        assert_eq!(reason(&refs, &c[g[0].primary]), "Higher resolution, has location");
        // dismissed pairs never come back
        let dismissed = [(1, 2)].into_iter().collect();
        assert!(find_groups(&c, tolerance("normal"), &dismissed).is_empty());
    }

    #[test]
    fn primary_tiebreakers() {
        let img = scene(4, 100, 100);
        let a = cand(1, &img, 100, 100, 500, false, 10);
        let b = cand(2, &img, 100, 100, 900, false, 10);
        let c2 = cand(3, &img, 100, 100, 900, false, 3);
        let gps = cand(4, &img, 100, 100, 100, true, 99);
        let best = |v: &[&Cand]| v.iter().min_by_key(|c| primary_key(c)).unwrap().id;
        assert_eq!(best(&[&a, &b]), 2, "bigger file");
        assert_eq!(best(&[&b, &c2]), 3, "earlier import");
        assert_eq!(best(&[&a, &b, &gps]), 4, "location beats file size");
        assert_eq!(reason(&[&b, &c2], &c2), "Imported first");
        assert_eq!(reason(&[&a, &b], &b), "Larger file");
    }

    fn insert_asset(conn: &Connection, id: i64, fav: bool, lat: Option<f64>, src: &str, when: i64, w: i64) {
        conn.execute(
            "INSERT INTO assets (id, kind, path, size_bytes, content_hash, width, height, taken_at_utc, utc_offset_min, taken_at_source, is_favorite, lat, lon, imported_at, has_thumb)
             VALUES (?1,'photo','p',?2,?3,?4,?4,?5,0,?6,?7,?8,?8,0,0)",
            params![id, w * 100, vec![id as u8; 32], w, when, src, fav as i64, lat],
        )
        .unwrap();
    }

    fn merge_fixture() -> Connection {
        let conn = db::open_in_memory().unwrap();
        conn.execute("INSERT INTO sources (kind, name) VALUES ('folder','/camera'), ('phone','Pixel')", []).unwrap();
        conn.execute("INSERT INTO chats (display_name) VALUES ('Family')", []).unwrap();
        // 1 = original (big, EXIF date, no fav, no gps); 2 = WhatsApp copy (small, filename date, favorite, has gps, in chat)
        insert_asset(&conn, 1, false, None, "exif", 1_000, 4000);
        insert_asset(&conn, 2, true, Some(51.5), "filename", 5_000, 1600);
        conn.execute("INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at) VALUES (1,1,'/camera/a.jpg',1,1,0)", []).unwrap();
        conn.execute("INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at, chat_id) VALUES (2,2,'wa/a.jpg',1,1,0,1)", []).unwrap();
        conn.execute("INSERT INTO dup_groups (id, tier, status, created_at) VALUES (1,'very','open',0)", []).unwrap();
        conn.execute("INSERT INTO dup_members (group_id, asset_id, is_primary) VALUES (1,1,1),(1,2,0)", []).unwrap();
        conn
    }

    #[test]
    fn merge_is_lossless_for_context_and_undoable() {
        let mut conn = merge_fixture();
        let r = merge_group(&mut conn, 1, 1).unwrap();
        assert_eq!((r.copies_trashed, r.bytes_reclaimable), (1, 160_000));
        let (fav, lat, when, src): (i64, Option<f64>, i64, String) =
            conn.query_row("SELECT is_favorite, lat, taken_at_utc, taken_at_source FROM assets WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
        assert_eq!((fav, lat, when, src.as_str()), (1, Some(51.5), 1_000, "exif"), "favorite OR-ed, location carried, better date kept");
        let chat_occ: i64 = conn.query_row("SELECT count(*) FROM occurrences WHERE asset_id = 1 AND chat_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(chat_occ, 1, "the chat tag now lives on the kept copy");
        let trashed: Option<i64> = conn.query_row("SELECT trashed_at FROM assets WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert!(trashed.is_some(), "the other copy is in the trash, not deleted");
        assert!(merge_group(&mut conn, 1, 1).is_err(), "a resolved group can't be merged twice");

        undo_merge(&mut conn, 1).unwrap();
        let (fav, lat): (i64, Option<f64>) = conn.query_row("SELECT is_favorite, lat FROM assets WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((fav, lat), (0, None), "primary restored to how it was");
        let owner: i64 = conn.query_row("SELECT asset_id FROM occurrences WHERE chat_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(owner, 2, "occurrence handed back");
        let trashed: Option<i64> = conn.query_row("SELECT trashed_at FROM assets WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert!(trashed.is_none());
        let st: String = conn.query_row("SELECT status FROM dup_groups WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(st, "open");
    }

    #[test]
    fn can_keep_the_smaller_copy_and_cannot_merge_foreign_primary() {
        let mut conn = merge_fixture();
        insert_asset(&conn, 3, false, None, "exif", 1, 100);
        assert!(merge_group(&mut conn, 1, 3).is_err(), "3 is not in the group");
        merge_group(&mut conn, 1, 2).unwrap();
        let trashed: Option<i64> = conn.query_row("SELECT trashed_at FROM assets WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert!(trashed.is_some());
        let (when, src): (i64, String) = conn.query_row("SELECT taken_at_utc, taken_at_source FROM assets WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((when, src.as_str()), (1_000, "exif"), "the original's trustworthy date is carried onto the kept copy");
    }

    #[test]
    fn undo_refuses_when_a_copy_was_deleted_for_good() {
        let mut conn = merge_fixture();
        merge_group(&mut conn, 1, 1).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM assets WHERE id = 2;").unwrap();
        assert!(undo_merge(&mut conn, 1).is_err());
    }

    #[test]
    fn dismiss_and_overview() {
        let mut conn = merge_fixture();
        let o = overview(&conn, None, "size").unwrap();
        assert_eq!((o.counts.very, o.groups.len(), o.reclaimable_bytes), (1, 1, 160_000));
        let g = &o.groups[0];
        assert_eq!(g.members[0].asset_id, 1);
        assert!(g.members[0].is_primary);
        assert!(g.members[1].sources.contains(&"WhatsApp — Family".to_string()));
        assert!(g.members[0].sources.contains(&"Import · camera".to_string()));
        assert_eq!(overview(&conn, Some("exact"), "size").unwrap().groups.len(), 0);
        dismiss_group(&mut conn, 1).unwrap();
        assert_eq!(overview(&conn, None, "date").unwrap().groups.len(), 0);
        let pairs: i64 = conn.query_row("SELECT count(*) FROM dup_dismissed WHERE a = 1 AND b = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(pairs, 1);
    }

    #[test]
    fn merge_all_exact_only_touches_exact_groups() {
        let mut conn = merge_fixture();
        conn.execute("UPDATE dup_groups SET tier = 'exact' WHERE id = 1", []).unwrap();
        insert_asset(&conn, 5, false, None, "exif", 1, 500);
        insert_asset(&conn, 6, false, None, "exif", 1, 400);
        conn.execute("INSERT INTO dup_groups (id, tier, status, created_at) VALUES (2,'similar','open',0)", []).unwrap();
        conn.execute("INSERT INTO dup_members (group_id, asset_id, is_primary) VALUES (2,5,1),(2,6,0)", []).unwrap();
        assert_eq!(merge_all_exact(&mut conn).unwrap(), vec![1]);
        let t: Option<i64> = conn.query_row("SELECT trashed_at FROM assets WHERE id = 6", [], |r| r.get(0)).unwrap();
        assert!(t.is_none(), "the 'similar' group must be left for a human");
    }

    #[test]
    fn end_to_end_import_then_scan_finds_the_resized_copy_and_not_the_burst() {
        let (src, lib) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let big = scene(11, 1200, 900);
        big.save(src.path().join("IMG_20240301_100000.jpg")).unwrap();
        big.resize_exact(600, 450, FilterType::Lanczos3).save(src.path().join("IMG-20240301-WA0001.jpg")).unwrap();
        scene(12, 1200, 900).save(src.path().join("IMG_20240301_100005.jpg")).unwrap(); // a different shot
        let mut conn = db::open_in_memory().unwrap();
        crate::ingest::import_folder(&mut conn, lib.path(), src.path(), &AtomicBool::new(false), &mut |_| {}).unwrap();

        let s = scan(&mut conn, lib.path(), "normal", &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!((s.hashed, s.groups), (3, 1), "{s:?}");
        let o = overview(&conn, None, "size").unwrap();
        let g = &o.groups[0];
        assert_eq!(g.members.len(), 2);
        let primary = g.members.iter().find(|m| m.is_primary).unwrap();
        assert_eq!(primary.width, Some(1200));
        // re-scanning is stable and does not duplicate groups
        let s2 = scan(&mut conn, lib.path(), "normal", &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!((s2.hashed, s2.groups), (0, 1));
        let n: i64 = conn.query_row("SELECT count(*) FROM dup_groups", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        // merging keeps the big one and trashes the small one; the scan then finds nothing
        merge_group(&mut conn, g.id, primary.asset_id).unwrap();
        let s3 = scan(&mut conn, lib.path(), "normal", &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(s3.groups, 0);
    }

    #[test]
    fn merge_carries_albums_trip_and_calendar_picks_and_gives_them_back() {
        let mut conn = merge_fixture();
        conn.execute("INSERT INTO albums (id, name, cover_asset_id, created_at) VALUES (1,'Best',2,0),(2,'Both',NULL,0)", []).unwrap();
        conn.execute("INSERT INTO album_assets (album_id, asset_id, added_at) VALUES (1,2,5),(2,1,5),(2,2,5)", []).unwrap();
        conn.execute("INSERT INTO trips (id, name, start_utc, end_utc, created_at, cover_id) VALUES (1,'London',1,2,0,2)", []).unwrap();
        conn.execute("INSERT INTO trip_assets (trip_id, asset_id) VALUES (1,2)", []).unwrap();
        db::set_setting(&conn, "calendar.2027", r#"{"3":2,"4":9}"#).unwrap();
        let state = |c: &Connection| -> (Vec<(i64, i64)>, i64, Vec<i64>, i64, String) {
            (
                c.prepare("SELECT album_id, asset_id FROM album_assets ORDER BY 1, 2").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect(),
                c.query_row("SELECT cover_asset_id FROM albums WHERE id = 1", [], |r| r.get(0)).unwrap(),
                c.prepare("SELECT asset_id FROM trip_assets ORDER BY 1").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect(),
                c.query_row("SELECT cover_id FROM trips WHERE id = 1", [], |r| r.get(0)).unwrap(),
                db::get_setting(c, "calendar.2027").unwrap().unwrap(),
            )
        };
        let before = state(&conn);
        merge_group(&mut conn, 1, 1).unwrap();
        assert_eq!(state(&conn), (vec![(1, 1), (1, 2), (2, 1), (2, 2)], 1, vec![1, 2], 1, r#"{"3":1,"4":9}"#.to_string()));
        undo_merge(&mut conn, 1).unwrap();
        assert_eq!(state(&conn), before, "undo leaves no trace, and keeps what the copy had in common");
    }
}
