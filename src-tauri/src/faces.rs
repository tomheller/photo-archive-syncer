//! Local face recognition, entirely on this machine. Two small pretrained models ship inside the app:
//! YuNet finds faces and five landmarks; SFace turns an aligned face into a 128-number fingerprint.
//! Faces with similar fingerprints are grouped into "people"; the user names, merges and corrects them.

use anyhow::{bail, Context, Result};
use image::{imageops::FilterType, RgbImage};
use rayon::prelude::*;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tract_onnx::prelude::*;

const YUNET: &[u8] = include_bytes!("../models/face_detection_yunet_2023mar.onnx");
const SFACE: &[u8] = include_bytes!("../models/face_recognition_sface_2021dec.onnx");

const DET_SIZE: usize = 640;
const DET_SCORE: f32 = 0.7;
const DET_NMS_IOU: f32 = 0.3;
/// Faces narrower than this (pixels in the analysed image) are too small to tell apart reliably.
const MIN_FACE_PX: f32 = 32.0;
/// A face joins a person when it is, on average, at least this similar (cosine) to the faces already in that group.
/// Averaging over the members, rather than comparing with a blended "average face", keeps loose groups from
/// swallowing everything that looks vaguely like them. (SFace's own same-person threshold for a single pair is 0.363.)
const JOIN: f32 = 0.35;
/// Unnamed groups whose members are on average this similar to another group's are the same person.
const MERGE: f32 = 0.40;
const DIM: usize = 128;

type Plan = Arc<TypedSimplePlan>;

pub struct Engine {
    det: Plan,
    rec: Plan,
}

#[derive(Debug, Clone)]
pub struct Detection {
    /// Box in pixels of the analysed image.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Right eye, left eye (as seen in the image), nose, right and left mouth corner.
    pub kps: [(f32, f32); 5],
    pub score: f32,
}

fn load(bytes: &[u8], shape: [usize; 4]) -> Result<Plan> {
    let m = tract_onnx::onnx()
        .model_for_read(&mut &bytes[..])?
        .with_input_fact(0, f32::fact(shape).into())?
        .into_optimized()?
        .into_runnable()?;
    Ok(m)
}

impl Engine {
    pub fn new() -> Result<Self> {
        Ok(Self { det: load(YUNET, [1, 3, DET_SIZE, DET_SIZE])?, rec: load(SFACE, [1, 3, 112, 112])? })
    }

    /// Find faces in an image. Large images are shrunk to fit the detector's square input.
    pub fn detect(&self, img: &RgbImage) -> Result<Vec<Detection>> {
        let (w, h) = img.dimensions();
        let scale = DET_SIZE as f32 / w.max(h) as f32;
        let (nw, nh) = (((w as f32 * scale).round() as u32).clamp(1, DET_SIZE as u32), ((h as f32 * scale).round() as u32).clamp(1, DET_SIZE as u32));
        let small = image::imageops::resize(img, nw, nh, FilterType::Triangle);
        // BGR, 0..255, planar; the unused part of the square stays black
        let plane = DET_SIZE * DET_SIZE;
        let mut data = vec![0f32; 3 * plane];
        for (x, y, p) in small.enumerate_pixels() {
            let i = y as usize * DET_SIZE + x as usize;
            data[i] = p[2] as f32;
            data[plane + i] = p[1] as f32;
            data[2 * plane + i] = p[0] as f32;
        }
        let input = Tensor::from_shape(&[1, 3, DET_SIZE, DET_SIZE], &data)?;
        let out = self.det.run(tvec!(input.into()))?;
        if out.len() != 12 {
            bail!("unexpected detector output ({} tensors)", out.len());
        }
        let get = |i: usize| -> Result<Vec<f32>> { Ok(out[i].to_plain_array_view::<f32>()?.iter().copied().collect()) };
        let mut found = vec![];
        for (k, stride) in [8usize, 16, 32].into_iter().enumerate() {
            let (cls, obj, bbox, kps) = (get(k)?, get(3 + k)?, get(6 + k)?, get(9 + k)?);
            let cols = DET_SIZE / stride;
            for i in 0..cls.len() {
                let score = (cls[i].clamp(0.0, 1.0) * obj[i].clamp(0.0, 1.0)).sqrt();
                if score < DET_SCORE {
                    continue;
                }
                let (r, c) = ((i / cols) as f32, (i % cols) as f32);
                let s = stride as f32;
                let (cx, cy) = ((c + bbox[i * 4]) * s, (r + bbox[i * 4 + 1]) * s);
                let (bw, bh) = (bbox[i * 4 + 2].exp() * s, bbox[i * 4 + 3].exp() * s);
                let mut k5 = [(0f32, 0f32); 5];
                for (n, p) in k5.iter_mut().enumerate() {
                    *p = ((kps[i * 10 + 2 * n] + c) * s / scale, (kps[i * 10 + 2 * n + 1] + r) * s / scale);
                }
                found.push(Detection { x: (cx - bw / 2.0) / scale, y: (cy - bh / 2.0) / scale, w: bw / scale, h: bh / scale, kps: k5, score });
            }
        }
        Ok(nms(found))
    }

    /// Fingerprint of one detected face: 128 numbers, unit length. Similar faces point the same way.
    pub fn embed(&self, img: &RgbImage, d: &Detection) -> Result<Vec<f32>> {
        let aligned = align(img, &d.kps);
        let plane = 112 * 112;
        let mut data = vec![0f32; 3 * plane];
        for (x, y, p) in aligned.enumerate_pixels() {
            let i = y as usize * 112 + x as usize;
            data[i] = p[0] as f32;
            data[plane + i] = p[1] as f32;
            data[2 * plane + i] = p[2] as f32;
        }
        let out = self.rec.run(tvec!(Tensor::from_shape(&[1, 3, 112, 112], &data)?.into()))?;
        let mut v: Vec<f32> = out[0].to_plain_array_view::<f32>()?.iter().copied().collect();
        if v.len() != DIM {
            bail!("unexpected embedding size {}", v.len());
        }
        normalize(&mut v);
        Ok(v)
    }
}

fn normalize(v: &mut [f32]) {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x /= n);
}

fn iou(a: &Detection, b: &Detection) -> f32 {
    let (x1, y1) = (a.x.max(b.x), a.y.max(b.y));
    let (x2, y2) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    inter / (a.w * a.h + b.w * b.h - inter).max(1e-9)
}

fn nms(mut v: Vec<Detection>) -> Vec<Detection> {
    v.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut keep: Vec<Detection> = vec![];
    for d in v {
        if keep.iter().all(|k| iou(k, &d) < DET_NMS_IOU) {
            keep.push(d);
        }
    }
    keep
}

/// Where the five landmarks sit in the 112×112 crop the recogniser was trained on.
const REFERENCE: [(f32, f32); 5] = [(38.2946, 51.6963), (73.5318, 51.5014), (56.0252, 71.7366), (41.5493, 92.3655), (70.7299, 92.2041)];

/// Rotate, scale and shift the face so its landmarks land on the reference points (a least-squares similarity transform).
fn align(img: &RgbImage, kps: &[(f32, f32); 5]) -> RgbImage {
    let n = 5.0;
    let (mpx, mpy) = (kps.iter().map(|p| p.0).sum::<f32>() / n, kps.iter().map(|p| p.1).sum::<f32>() / n);
    let (mqx, mqy) = (REFERENCE.iter().map(|p| p.0).sum::<f32>() / n, REFERENCE.iter().map(|p| p.1).sum::<f32>() / n);
    let (mut sxx, mut a_num, mut b_num) = (0f32, 0f32, 0f32);
    for (p, q) in kps.iter().zip(REFERENCE.iter()) {
        let (px, py, qx, qy) = (p.0 - mpx, p.1 - mpy, q.0 - mqx, q.1 - mqy);
        sxx += px * px + py * py;
        a_num += px * qx + py * qy;
        b_num += px * qy - py * qx;
    }
    let sxx = sxx.max(1e-6);
    let (a, b) = (a_num / sxx, b_num / sxx); // dst = [a -b; b a] · (src - mp) + mq
    let det = (a * a + b * b).max(1e-9);
    let (w, h) = img.dimensions();
    let mut out = RgbImage::new(112, 112);
    for v in 0..112u32 {
        for u in 0..112u32 {
            let (dx, dy) = (u as f32 - mqx, v as f32 - mqy);
            let sx = mpx + (a * dx + b * dy) / det;
            let sy = mpy + (-b * dx + a * dy) / det;
            out.put_pixel(u, v, bilinear(img, sx, sy, w, h));
        }
    }
    out
}

fn bilinear(img: &RgbImage, x: f32, y: f32, w: u32, h: u32) -> image::Rgb<u8> {
    if x < 0.0 || y < 0.0 || x > (w - 1) as f32 || y > (h - 1) as f32 {
        return image::Rgb([0, 0, 0]);
    }
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut px = [0u8; 3];
    for (c, out) in px.iter_mut().enumerate() {
        let top = img.get_pixel(x0, y0)[c] as f32 * (1.0 - fx) + img.get_pixel(x1, y0)[c] as f32 * fx;
        let bot = img.get_pixel(x0, y1)[c] as f32 * (1.0 - fx) + img.get_pixel(x1, y1)[c] as f32 * fx;
        *out = (top * (1.0 - fy) + bot * fy).round() as u8;
    }
    image::Rgb(px)
}

/// A face worth keeping: big enough, fully in frame enough to align.
pub fn analyse(engine: &Engine, img: &RgbImage) -> Result<Vec<(Detection, Vec<f32>)>> {
    let mut out = vec![];
    for d in engine.detect(img)? {
        if d.w < MIN_FACE_PX || d.h < MIN_FACE_PX {
            continue;
        }
        let e = engine.embed(img, &d)?;
        out.push((d, e));
    }
    Ok(out)
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn from_blob(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub scanned: usize,
    pub faces: usize,
    pub people: i64,
    pub cancelled: bool,
}

/// Look for faces in every item not scanned yet, then group the new faces. Resumable: a cancelled scan keeps its work.
pub fn scan(conn: &mut Connection, library: &Path, cancel: &AtomicBool, on_progress: &mut dyn FnMut(usize, usize)) -> Result<ScanSummary> {
    let todo: Vec<(i64, String)> = {
        let mut s = conn.prepare(
            "SELECT id, content_hash FROM assets WHERE has_thumb = 1 AND trashed_at IS NULL AND id NOT IN (SELECT asset_id FROM face_scans) ORDER BY id",
        )?;
        let rows = s.query_map([], |r| Ok((r.get::<_, i64>(0)?, crate::ingest::hex(&r.get::<_, Vec<u8>>(1)?))))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut summary = ScanSummary::default();
    if todo.is_empty() {
        summary.people = count_people(conn)?;
        return Ok(summary);
    }
    let engine = Engine::new().context("loading the face models")?;
    // leave a core or two for the rest of the machine
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).saturating_sub(2).max(1);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build()?;
    let total = todo.len();
    on_progress(0, total);
    for chunk in todo.chunks(threads * 4) {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        let results: Vec<(i64, Option<(u32, u32, Vec<(Detection, Vec<f32>)>)>)> = pool.install(|| {
            chunk
                .par_iter()
                .map(|(id, hex)| {
                    let found = [1024u32, 256].iter().find_map(|s| image::open(crate::thumbs::thumb_path(library, *s, hex)).ok()).map(|img| {
                        let rgb = img.to_rgb8();
                        let (w, h) = rgb.dimensions();
                        // a photo that fails to analyse counts as "no faces" rather than stalling the whole scan
                        (w, h, analyse(&engine, &rgb).unwrap_or_default())
                    });
                    (*id, found)
                })
                .collect()
        });
        let tx = conn.transaction()?;
        for (id, found) in results {
            if let Some((w, h, faces)) = found {
                for (d, e) in faces {
                    let (fw, fh) = (w as f32, h as f32);
                    tx.execute(
                        "INSERT INTO faces (asset_id, x, y, w, h, img_w, img_h, score, embedding) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                        params![id, (d.x / fw).max(0.0), (d.y / fh).max(0.0), (d.w / fw).min(1.0), (d.h / fh).min(1.0), w, h, d.score, to_blob(&e)],
                    )?;
                    summary.faces += 1;
                }
                tx.execute("INSERT OR IGNORE INTO face_scans (asset_id, scanned_at) VALUES (?1, strftime('%s','now'))", [id])?;
            }
            // no thumbnail on disk: leave it unscanned so a later scan can try again
            summary.scanned += 1;
        }
        tx.commit()?;
        on_progress(summary.scanned, total);
    }
    group(conn)?;
    summary.people = count_people(conn)?;
    Ok(summary)
}

fn count_people(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM people WHERE id IN (SELECT person_id FROM faces)", [], |r| r.get(0))?)
}

struct Centroid {
    id: i64,
    sum: Vec<f32>,
    n: usize,
    /// Named, or holding a face the user placed: never merged away automatically.
    named: bool,
}

impl Centroid {
    fn add(&mut self, e: &[f32]) {
        self.sum.iter_mut().zip(e).for_each(|(s, x)| *s += x);
        self.n += 1;
    }

    /// Average similarity of a face to the group's members.
    fn affinity(&self, e: &[f32]) -> f32 {
        dot(&self.sum, e) / self.n as f32
    }
}

/// Put every face that has no person yet with the most similar one, or start a new person. Faces already placed
/// (by an earlier grouping or by the user) never move. Unnamed groups that turn out alike are then merged.
pub fn group(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    let mut cents: Vec<Centroid> = vec![];
    {
        let mut s = tx.prepare("SELECT f.person_id, f.embedding, (p.name IS NOT NULL OR f.locked = 1) FROM faces f JOIN people p ON p.id = f.person_id")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            let (pid, e, named): (i64, Vec<u8>, bool) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let e = from_blob(&e);
            match cents.iter_mut().find(|c| c.id == pid) {
                Some(c) => {
                    c.add(&e);
                    c.named |= named;
                }
                None => cents.push(Centroid { id: pid, sum: e, n: 1, named }),
            }
        }
    }
    // biggest, clearest faces first: they make the best seeds
    let loose: Vec<(i64, Vec<u8>)> = {
        let mut s = tx.prepare("SELECT id, embedding FROM faces WHERE person_id IS NULL ORDER BY score * w * h DESC")?;
        let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (fid, blob) in loose {
        let e = from_blob(&blob);
        let best = cents.iter().enumerate().map(|(i, c)| (i, c.affinity(&e))).max_by(|a, b| a.1.total_cmp(&b.1));
        let pid = match best {
            Some((i, sim)) if sim >= JOIN => {
                cents[i].add(&e);
                cents[i].id
            }
            _ => {
                tx.execute("INSERT INTO people (created_at) VALUES (strftime('%s','now'))", [])?;
                let id = tx.last_insert_rowid();
                cents.push(Centroid { id, sum: e, n: 1, named: false });
                id
            }
        };
        tx.execute("UPDATE faces SET person_id = ?1 WHERE id = ?2", params![pid, fid])?;
    }
    // merge unnamed groups into the group they most resemble, smallest first
    let mut order: Vec<usize> = (0..cents.len()).filter(|&i| !cents[i].named).collect();
    order.sort_by_key(|&i| cents[i].n);
    let mut gone = vec![false; cents.len()];
    for i in order {
        let best = (0..cents.len()).filter(|&j| j != i && !gone[j]).map(|j| (j, dot(&cents[i].sum, &cents[j].sum) / (cents[i].n * cents[j].n) as f32)).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((j, sim)) = best {
            if sim >= MERGE {
                let e = cents[i].sum.clone();
                let n = cents[i].n;
                let (from, into) = (cents[i].id, cents[j].id);
                tx.execute("UPDATE faces SET person_id = ?1 WHERE person_id = ?2", params![into, from])?;
                tx.execute("DELETE FROM people WHERE id = ?1", [from])?;
                cents[j].sum.iter_mut().zip(&e).for_each(|(s, x)| *s += x);
                cents[j].n += n;
                gone[i] = true;
            }
        }
    }
    // people that lost every face (merged or emptied) go
    tx.execute("DELETE FROM people WHERE name IS NULL AND id NOT IN (SELECT person_id FROM faces WHERE person_id IS NOT NULL)", [])?;
    tx.commit()?;
    Ok(())
}

/// Forget the automatic grouping (named people and faces the user placed stay) and group again.
pub fn regroup(conn: &mut Connection) -> Result<()> {
    conn.execute(
        "UPDATE faces SET person_id = NULL WHERE locked = 0 AND person_id IN (SELECT id FROM people WHERE name IS NULL)",
        [],
    )?;
    conn.execute("DELETE FROM people WHERE name IS NULL AND id NOT IN (SELECT person_id FROM faces WHERE person_id IS NOT NULL)", [])?;
    group(conn)
}

// ---------- reading ----------

#[derive(Debug, Serialize, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FaceRef {
    pub id: i64,
    pub asset_id: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub img_w: i64,
    pub img_h: i64,
    /// When the photo was taken (local day = utc + offset), for the preview.
    pub taken_at_utc: i64,
    pub utc_offset_min: i64,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PersonCard {
    pub id: i64,
    pub name: Option<String>,
    pub faces: i64,
    pub photos: i64,
    pub cover: Option<FaceRef>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PeopleOverview {
    pub people: Vec<PersonCard>,
    /// Items still to be scanned for faces.
    pub pending: i64,
    pub scanned: i64,
    /// Groups with a single face are left out of `people` (usually a bystander); this is how many.
    pub singles: i64,
    /// Faces found in total, and whether the user has agreed to scanning (first use shows an explanation).
    pub faces: i64,
    pub consent: bool,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PersonDetail {
    #[serde(flatten)]
    pub card: PersonCard,
    /// Faces from `offset` on, most typical of this person first.
    pub shown: Vec<FaceRef>,
    pub offset: usize,
    /// First and last photo date (UTC seconds) and photos per year, for the page header.
    pub first_utc: Option<i64>,
    pub last_utc: Option<i64>,
    pub years: Vec<YearCount>,
    /// Faces that look least like the rest, worth a second look; `sure` of the faces before them are typical.
    pub to_check: i64,
    pub sure: i64,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct YearCount {
    pub year: i32,
    pub photos: i64,
}

/// Below this similarity to the rest of the group a face is shown as "to check".
const CHECK: f32 = 0.32;

fn face_from_row(r: &rusqlite::Row, o: usize) -> rusqlite::Result<FaceRef> {
    Ok(FaceRef { id: r.get(o)?, asset_id: r.get(o + 1)?, x: r.get(o + 2)?, y: r.get(o + 3)?, w: r.get(o + 4)?, h: r.get(o + 5)?, img_w: r.get(o + 6)?, img_h: r.get(o + 7)?, taken_at_utc: r.get(o + 8)?, utc_offset_min: r.get(o + 9)? })
}

const FACE_COLS: &str = "f.id, f.asset_id, f.x, f.y, f.w, f.h, f.img_w, f.img_h, a.taken_at_utc, a.utc_offset_min";

fn cover_of(conn: &Connection, person: i64) -> Result<Option<FaceRef>> {
    // the face the user picked, if it is still theirs and its photo is not in the Trash; otherwise the clearest one
    let sql = format!(
        "SELECT {FACE_COLS} FROM faces f JOIN assets a ON a.id = f.asset_id JOIN people p ON p.id = f.person_id
         WHERE f.person_id = ?1 AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1)
         ORDER BY (f.id = p.cover_face_id) DESC, f.score * f.w * f.h DESC LIMIT 1"
    );
    Ok(conn.query_row(&sql, [person], |r| face_from_row(r, 0)).ok())
}

fn card(conn: &Connection, id: i64, name: Option<String>, faces: i64, photos: i64) -> Result<PersonCard> {
    Ok(PersonCard { id, name, faces, photos, cover: cover_of(conn, id)? })
}

pub fn list_people(conn: &Connection, include_singles: bool) -> Result<PeopleOverview> {
    let mut s = conn.prepare(
        "SELECT p.id, p.name, count(f.id), count(DISTINCT f.asset_id)
         FROM people p JOIN faces f ON f.person_id = p.id JOIN assets a ON a.id = f.asset_id AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1)
         WHERE p.hidden = 0 GROUP BY p.id ORDER BY (p.name IS NOT NULL) DESC, count(f.id) DESC",
    )?;
    let rows: Vec<(i64, Option<String>, i64, i64)> = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
    let singles = rows.iter().filter(|r| r.1.is_none() && r.2 < 2).count() as i64;
    let mut people = vec![];
    for (id, name, faces, photos) in rows {
        if !include_singles && name.is_none() && faces < 2 {
            continue;
        }
        people.push(card(conn, id, name, faces, photos)?);
    }
    let scanned: i64 = conn.query_row("SELECT count(*) FROM face_scans", [], |r| r.get(0))?;
    let pending: i64 = conn.query_row(
        "SELECT count(*) FROM assets WHERE has_thumb = 1 AND trashed_at IS NULL AND id NOT IN (SELECT asset_id FROM face_scans)",
        [],
        |r| r.get(0),
    )?;
    let faces: i64 = conn.query_row("SELECT count(*) FROM faces", [], |r| r.get(0))?;
    let consent = crate::db::get_setting(conn, "faces_consent")?.as_deref() == Some("1") || scanned > 0;
    Ok(PeopleOverview { people, pending, scanned, singles, faces, consent })
}

/// One person. `limit` faces are returned from `offset` on, ordered from the most typical of this person to the least
/// (mistakes collect at the end). Limit 0 returns just the card and the header statistics.
pub fn get_person(conn: &Connection, id: i64, offset: usize, limit: usize) -> Result<PersonDetail> {
    let name: Option<String> = conn.query_row("SELECT name FROM people WHERE id = ?1", [id], |r| r.get(0))?;
    let (faces, photos): (i64, i64) = conn.query_row(
        "SELECT count(*), count(DISTINCT f.asset_id) FROM faces f JOIN assets a ON a.id = f.asset_id AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1) WHERE f.person_id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (first_utc, last_utc): (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT min(a.taken_at_utc), max(a.taken_at_utc) FROM faces f JOIN assets a ON a.id = f.asset_id AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1) WHERE f.person_id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let years: Vec<YearCount> = {
        let mut s = conn.prepare(
            "SELECT CAST(strftime('%Y', a.taken_at_utc + a.utc_offset_min * 60, 'unixepoch') AS INTEGER) yr, count(DISTINCT a.id)
             FROM faces f JOIN assets a ON a.id = f.asset_id AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1) WHERE f.person_id = ?1 GROUP BY yr ORDER BY yr",
        )?;
        let rows = s.query_map([id], |r| Ok(YearCount { year: r.get(0)?, photos: r.get(1)? }))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    // typicality: similarity of each face to the average of the group
    let mut ranked: Vec<(i64, f32, f64)> = {
        let mut s = conn.prepare("SELECT f.id, f.embedding, f.score * f.w * f.h FROM faces f JOIN assets a ON a.id = f.asset_id AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1) WHERE f.person_id = ?1")?;
        let rows: Vec<(i64, Vec<u8>, f64)> = s.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let embs: Vec<Vec<f32>> = rows.iter().map(|r| from_blob(&r.1)).collect();
        let mut centroid = vec![0f32; DIM];
        for e in &embs {
            centroid.iter_mut().zip(e).for_each(|(c, x)| *c += x);
        }
        normalize(&mut centroid);
        rows.iter().zip(&embs).map(|(r, e)| (r.0, dot(&centroid, e), r.2)).collect()
    };
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.total_cmp(&a.2)));
    let sure = ranked.iter().filter(|r| r.1 >= CHECK).count() as i64;
    let to_check = if ranked.len() >= 8 { ranked.len() as i64 - sure } else { 0 };
    let ids: Vec<i64> = ranked.iter().skip(offset).take(limit).map(|r| r.0).collect();
    let mut shown = Vec::with_capacity(ids.len());
    if !ids.is_empty() {
        let sql = format!("SELECT {FACE_COLS} FROM faces f JOIN assets a ON a.id = f.asset_id WHERE f.id = ?1");
        let mut s = conn.prepare(&sql)?;
        for fid in ids {
            shown.push(s.query_row([fid], |r| face_from_row(r, 0))?);
        }
    }
    Ok(PersonDetail { card: PersonCard { id, name, faces, photos, cover: cover_of(conn, id)? }, shown, offset, first_utc, last_utc, years, to_check, sure })
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SimilarPerson {
    #[serde(flatten)]
    pub card: PersonCard,
    /// Average similarity between the two groups' faces (about 0.3 unlikely, 0.45 very likely).
    pub sim: f32,
}

/// The groups whose faces most resemble this person's: merge candidates.
pub fn similar_people(conn: &Connection, id: i64, limit: usize) -> Result<Vec<SimilarPerson>> {
    let mut sums: Vec<(i64, Vec<f32>, usize)> = vec![];
    let mut index: std::collections::HashMap<i64, usize> = Default::default();
    {
        let mut s = conn.prepare("SELECT f.person_id, f.embedding FROM faces f JOIN people p ON p.id = f.person_id WHERE p.hidden = 0")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            let (pid, blob): (i64, Vec<u8>) = (r.get(0)?, r.get(1)?);
            let e = from_blob(&blob);
            match index.get(&pid) {
                Some(&i) => {
                    sums[i].1.iter_mut().zip(&e).for_each(|(a, b)| *a += b);
                    sums[i].2 += 1;
                }
                None => {
                    index.insert(pid, sums.len());
                    sums.push((pid, e, 1));
                }
            }
        }
    }
    let Some(me) = sums.iter().find(|x| x.0 == id) else { return Ok(vec![]) };
    let mut scored: Vec<(i64, f32)> = sums.iter().filter(|x| x.0 != id).map(|x| (x.0, dot(&me.1, &x.1) / (me.2 * x.2) as f32)).filter(|x| x.1 >= 0.22).collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out = vec![];
    for (pid, sim) in scored.into_iter().take(limit) {
        // just the card: the full detail ranks every face of the group, far more than is needed here
        let name: Option<String> = conn.query_row("SELECT name FROM people WHERE id = ?1", [pid], |r| r.get(0))?;
        let (faces, photos): (i64, i64) = conn.query_row(
            "SELECT count(*), count(DISTINCT f.asset_id) FROM faces f JOIN assets a ON a.id = f.asset_id AND a.trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = a.id AND hc.hidden = 1) WHERE f.person_id = ?1",
            [pid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if faces > 0 {
            out.push(SimilarPerson { card: card(conn, pid, name, faces, photos)?, sim });
        }
    }
    Ok(out)
}

/// The people recognised in one item, one entry per face, named people and bigger faces first.
pub fn people_in(conn: &Connection, asset: i64) -> Result<Vec<crate::query::PersonInPhoto>> {
    let sql = format!(
        "SELECT p.id, p.name, {FACE_COLS} FROM faces f JOIN people p ON p.id = f.person_id JOIN assets a ON a.id = f.asset_id
         WHERE f.asset_id = ?1 AND p.hidden = 0 ORDER BY (p.name IS NOT NULL) DESC, f.w * f.h DESC"
    );
    let mut s = conn.prepare(&sql)?;
    let rows = s.query_map([asset], |r| Ok(crate::query::PersonInPhoto { id: r.get(0)?, name: r.get(1)?, face: face_from_row(r, 2)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// ---------- editing ----------

pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    let name = name.trim();
    conn.execute("UPDATE people SET name = ?2 WHERE id = ?1", params![id, if name.is_empty() { None } else { Some(name) }])?;
    Ok(())
}

/// Use this face as the person's cover.
pub fn set_cover(conn: &Connection, person: i64, face: i64) -> Result<()> {
    let n = conn.execute("UPDATE people SET cover_face_id = ?2 WHERE id = ?1 AND EXISTS (SELECT 1 FROM faces WHERE id = ?2 AND person_id = ?1)", params![person, face])?;
    if n == 0 {
        bail!("That face is not this person's.");
    }
    Ok(())
}

pub fn set_hidden(conn: &Connection, id: i64, hidden: bool) -> Result<()> {
    conn.execute("UPDATE people SET hidden = ?2 WHERE id = ?1", params![id, hidden])?;
    Ok(())
}

/// What a merge changed, so it can be undone: the absorbed person comes back with exactly their faces.
#[derive(Debug, Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MergeUndo {
    pub name: Option<String>,
    pub hidden: bool,
    pub cover_face_id: Option<i64>,
    pub into: i64,
    /// (face id, was placed by the user)
    pub faces: Vec<(i64, bool)>,
    /// The target's name before the merge (it may have taken the absorbed person's name).
    pub into_name: Option<String>,
}

/// Fold other people into `into`. The result keeps a name if either side had one; the moved faces count as placed by the user.
pub fn merge(conn: &mut Connection, ids: &[i64], into: i64) -> Result<Vec<MergeUndo>> {
    let tx = conn.transaction()?;
    let mut undo = vec![];
    for &from in ids.iter().filter(|&&i| i != into) {
        let (name, hidden, cover): (Option<String>, bool, Option<i64>) = tx.query_row("SELECT name, hidden, cover_face_id FROM people WHERE id = ?1", [from], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let into_name: Option<String> = tx.query_row("SELECT name FROM people WHERE id = ?1", [into], |r| r.get(0))?;
        let faces: Vec<(i64, bool)> = {
            let mut s = tx.prepare("SELECT id, locked FROM faces WHERE person_id = ?1")?;
            let rows = s.query_map([from], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        tx.execute("UPDATE faces SET person_id = ?1, locked = 1 WHERE person_id = ?2", params![into, from])?;
        tx.execute(
            "UPDATE people SET name = coalesce(name, ?2), cover_face_id = coalesce(cover_face_id, (SELECT cover_face_id FROM people WHERE id = ?3)) WHERE id = ?1",
            params![into, name, from],
        )?;
        tx.execute("DELETE FROM people WHERE id = ?1", [from])?;
        undo.push(MergeUndo { name, hidden, cover_face_id: cover, into, faces, into_name });
    }
    tx.commit()?;
    Ok(undo)
}

/// Take a merge back: the absorbed person returns (as a new entry) with the faces they had.
pub fn unmerge(conn: &mut Connection, u: &MergeUndo) -> Result<i64> {
    let tx = conn.transaction()?;
    tx.execute("INSERT INTO people (name, hidden, created_at) VALUES (?1, ?2, strftime('%s','now'))", params![u.name, u.hidden])?;
    let pid = tx.last_insert_rowid();
    for (fid, locked) in &u.faces {
        tx.execute("UPDATE faces SET person_id = ?1, locked = ?2 WHERE id = ?3 AND person_id = ?4", params![pid, locked, fid, u.into])?;
    }
    if let Some(c) = u.cover_face_id {
        tx.execute("UPDATE people SET cover_face_id = ?2 WHERE id = ?1 AND EXISTS (SELECT 1 FROM faces WHERE id = ?2 AND person_id = ?1)", params![pid, c])?;
    }
    // the target gets its old name back if it had only taken the absorbed person's
    tx.execute("UPDATE people SET name = ?2 WHERE id = ?1 AND name IS ?3", params![u.into, u.into_name, u.name])?;
    tx.commit()?;
    Ok(pid)
}

/// Put faces (back) with a person. Faces left with no person that was unnamed vanish with them.
pub fn move_faces(conn: &mut Connection, face_ids: &[i64], person: i64) -> Result<()> {
    let tx = conn.transaction()?;
    for f in face_ids {
        tx.execute("UPDATE faces SET person_id = ?1, locked = 1 WHERE id = ?2", params![person, f])?;
    }
    tx.execute("DELETE FROM people WHERE name IS NULL AND id NOT IN (SELECT person_id FROM faces WHERE person_id IS NOT NULL)", [])?;
    tx.commit()?;
    Ok(())
}

/// "Not this person": the faces move to a new, unnamed person of their own (which can then be named or merged).
pub fn split_off(conn: &mut Connection, face_ids: &[i64]) -> Result<i64> {
    if face_ids.is_empty() {
        bail!("No faces chosen.");
    }
    let tx = conn.transaction()?;
    tx.execute("INSERT INTO people (created_at) VALUES (strftime('%s','now'))", [])?;
    let pid = tx.last_insert_rowid();
    for f in face_ids {
        tx.execute("UPDATE faces SET person_id = ?1, locked = 1 WHERE id = ?2", params![pid, f])?;
    }
    tx.execute("DELETE FROM people WHERE name IS NULL AND id NOT IN (SELECT person_id FROM faces WHERE person_id IS NOT NULL)", [])?;
    tx.commit()?;
    Ok(pid)
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FaceStats {
    pub faces: i64,
    pub people: i64,
    /// Roughly what the face data takes in the library database.
    pub bytes: i64,
    pub auto: bool,
    pub paused: bool,
}

pub fn stats(conn: &Connection) -> Result<FaceStats> {
    let faces: i64 = conn.query_row("SELECT count(*) FROM faces", [], |r| r.get(0))?;
    let people = count_people(conn)?;
    Ok(FaceStats {
        faces,
        people,
        bytes: faces * (DIM as i64 * 4 + 80),
        auto: crate::db::get_setting(conn, "faces_auto")?.as_deref() != Some("0"),
        paused: crate::db::get_setting(conn, "faces_paused")?.as_deref() == Some("1"),
    })
}

/// Forget everything the face scan found. Photos are not touched; the next scan starts from scratch.
pub fn delete_all(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM faces", [])?;
    tx.execute("DELETE FROM face_scans", [])?;
    tx.execute("DELETE FROM people", [])?;
    tx.execute("DELETE FROM settings WHERE key = 'faces_consent'", [])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = crate::db::open_in_memory().unwrap();
        c.execute_batch("INSERT INTO sources (id, kind, name) VALUES (1,'folder','t')").ok();
        c
    }

    fn unit(seed: usize) -> Vec<f32> {
        // deterministic pseudo-random unit vectors; different seeds are close to orthogonal
        let mut s = seed as u64 * 2654435761 + 12345;
        let mut v: Vec<f32> = (0..DIM)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((s >> 33) as f32 / (1u64 << 31) as f32) - 0.5
            })
            .collect();
        normalize(&mut v);
        v
    }

    fn near(base: &[f32], noise_seed: usize, amount: f32) -> Vec<f32> {
        let n = unit(noise_seed + 1000);
        let mut v: Vec<f32> = base.iter().zip(&n).map(|(b, x)| b + x * amount).collect();
        normalize(&mut v);
        v
    }

    fn add_face(c: &Connection, asset: i64, e: &[f32]) -> i64 {
        c.execute(
            "INSERT OR IGNORE INTO assets (id, path, content_hash, size_bytes, kind, taken_at_utc, taken_at_source, imported_at, has_thumb) VALUES (?1, ?2, ?3, 1, 'photo', 1, 'exif', 0, 1)",
            params![asset, format!("p{asset}.jpg"), vec![asset as u8; 32]],
        )
        .unwrap();
        c.execute(
            "INSERT INTO faces (asset_id, x, y, w, h, img_w, img_h, score, embedding) VALUES (?1,.4,.4,.2,.2,1000,800,.9,?2)",
            params![asset, to_blob(e)],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    #[test]
    fn groups_similar_faces_and_keeps_strangers_apart() {
        let mut c = db();
        let (a, b) = (unit(1), unit(2));
        assert!(dot(&a, &b).abs() < 0.3);
        for i in 0..5 {
            add_face(&c, 10 + i, &near(&a, i as usize, 0.25));
            add_face(&c, 20 + i, &near(&b, i as usize, 0.25));
        }
        group(&mut c).unwrap();
        let o = list_people(&c, true).unwrap();
        assert_eq!(o.people.len(), 2);
        assert!(o.people.iter().all(|p| p.faces == 5));
    }

    #[test]
    fn new_faces_join_named_people_and_user_edits_stick() {
        let mut c = db();
        let a = unit(3);
        let first = add_face(&c, 1, &a);
        group(&mut c).unwrap();
        let pid: i64 = c.query_row("SELECT person_id FROM faces WHERE id = ?1", [first], |r| r.get(0)).unwrap();
        rename(&c, pid, "  Mia ").unwrap();
        add_face(&c, 2, &near(&a, 1, 0.2));
        add_face(&c, 3, &unit(4));
        group(&mut c).unwrap();
        let o = list_people(&c, true).unwrap();
        assert_eq!(o.people.len(), 2);
        let mia = o.people.iter().find(|p| p.name.as_deref() == Some("Mia")).unwrap();
        assert_eq!((mia.faces, mia.photos), (2, 2));
        // wrongly placed: split it off, regroup, it stays where the user put it
        let moved = split_off(&mut c, &[first + 1]).unwrap();
        regroup(&mut c).unwrap();
        let p: i64 = c.query_row("SELECT person_id FROM faces WHERE id = ?1", [first + 1], |r| r.get(0)).unwrap();
        assert_eq!(p, moved);
        // merge back keeps the name and removes the empty person
        merge(&mut c, &[moved], pid).unwrap();
        assert_eq!(get_person(&c, pid, 0, 50).unwrap().card.faces, 2);
        assert_eq!(list_people(&c, true).unwrap().people.len(), 2);
    }

    #[test]
    fn person_filter_and_people_in_photo() {
        let mut c = db();
        let (a, b) = (unit(7), unit(8));
        add_face(&c, 1, &a);
        add_face(&c, 2, &near(&a, 1, 0.2));
        add_face(&c, 3, &b);
        // a second face of person B in photo 1
        c.execute("INSERT INTO faces (asset_id, x, y, w, h, img_w, img_h, score, embedding) VALUES (1,.1,.1,.1,.1,1000,800,.9,?1)", params![to_blob(&b)]).unwrap();
        group(&mut c).unwrap();
        let pa: i64 = c.query_row("SELECT person_id FROM faces WHERE asset_id = 2", [], |r| r.get(0)).unwrap();
        rename(&c, pa, "Ana").unwrap();
        let f = crate::query::Filter { person_id: Some(pa), ..Default::default() };
        let ids: Vec<i64> = crate::query::get_items(&c, 0, 10, &f).unwrap().iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&1) && ids.contains(&2));
        let who = people_in(&c, 1).unwrap();
        assert_eq!(who.len(), 2);
        assert_eq!(who[0].name.as_deref(), Some("Ana")); // named first
        assert_eq!(crate::query::get_detail(&c, 1).unwrap().people.len(), 2);
    }

    #[test]
    fn chosen_cover_wins_and_survives_a_merge() {
        let mut c = db();
        let a = unit(9);
        let f1 = add_face(&c, 1, &a);
        let f2 = add_face(&c, 2, &near(&a, 1, 0.2));
        group(&mut c).unwrap();
        let pid: i64 = c.query_row("SELECT person_id FROM faces WHERE id = ?1", [f1], |r| r.get(0)).unwrap();
        c.execute("UPDATE faces SET w = .3, h = .3 WHERE id = ?1", [f1]).unwrap(); // f1 is the clearest by default
        assert_eq!(get_person(&c, pid, 0, 50).unwrap().card.cover.unwrap().id, f1);
        set_cover(&c, pid, f2).unwrap();
        assert_eq!(get_person(&c, pid, 0, 50).unwrap().card.cover.unwrap().id, f2);
        assert_eq!(list_people(&c, true).unwrap().people[0].cover.as_ref().unwrap().id, f2);
        // a face of someone else cannot be the cover
        let other = add_face(&c, 3, &unit(10));
        group(&mut c).unwrap();
        assert!(set_cover(&c, pid, other).is_err());
        // merging a person with a chosen cover into one without keeps the choice
        let p2: i64 = c.query_row("SELECT person_id FROM faces WHERE id = ?1", [other], |r| r.get(0)).unwrap();
        merge(&mut c, &[pid], p2).unwrap();
        assert_eq!(get_person(&c, p2, 0, 50).unwrap().card.cover.unwrap().id, f2);
    }

    #[test]
    fn merge_can_be_undone_and_similar_people_are_suggested() {
        let mut c = db();
        let a = unit(11);
        for i in 0..3 { add_face(&c, 10 + i, &near(&a, i as usize, 0.25)); }
        // a distant look-alike (a mildly different fingerprint) and a stranger
        let alike = near(&a, 50, 1.6);
        for i in 0..2 { add_face(&c, 20 + i, &near(&alike, i as usize, 0.05)); }
        add_face(&c, 30, &unit(12));
        group(&mut c).unwrap();
        let big: i64 = c.query_row("SELECT person_id FROM faces WHERE asset_id = 10", [], |r| r.get(0)).unwrap();
        rename(&c, big, "Mia").unwrap();
        let other: i64 = c.query_row("SELECT person_id FROM faces WHERE asset_id = 30", [], |r| r.get(0)).unwrap();
        rename(&c, other, "Alex").unwrap();
        let sim = similar_people(&c, big, 3).unwrap();
        assert!(sim.iter().all(|s| s.card.id != big));
        let un: i64 = c.query_row("SELECT person_id FROM faces WHERE asset_id = 30", [], |r| r.get(0)).unwrap();
        let n0 = get_person(&c, big, 0, 0).unwrap().card.faces;
        let undo = merge(&mut c, &[other], big).unwrap();
        assert_eq!(get_person(&c, big, 0, 0).unwrap().card.faces, n0 + 1);
        assert_eq!(un, other);
        let back = unmerge(&mut c, &undo[0]).unwrap();
        assert_eq!(get_person(&c, big, 0, 0).unwrap().card.faces, n0);
        let d = get_person(&c, back, 0, 0).unwrap();
        assert_eq!((d.card.faces, d.card.name.as_deref()), (1, Some("Alex")));
    }

    #[test]
    fn typical_faces_come_first_and_odd_ones_are_flagged() {
        let mut c = db();
        let a = unit(13);
        for i in 0..9 { add_face(&c, 40 + i, &near(&a, i as usize, 0.15)); }
        let odd = add_face(&c, 60, &unit(14));
        group(&mut c).unwrap();
        let pid: i64 = c.query_row("SELECT person_id FROM faces WHERE asset_id = 40", [], |r| r.get(0)).unwrap();
        // force the odd one into the group (as an automatic grouping mistake would)
        c.execute("UPDATE faces SET person_id = ?1 WHERE id = ?2", params![pid, odd]).unwrap();
        c.execute("UPDATE faces SET y = id * 0.01", []).unwrap(); // faces have a y column too: the year grouping must not use it
        let d = get_person(&c, pid, 0, 20).unwrap();
        assert_eq!(d.shown.last().unwrap().id, odd);
        assert_eq!(d.to_check, 1);
        assert_eq!(d.sure, 9);
        let ys: Vec<i32> = d.years.iter().map(|y| y.year).collect();
        assert_eq!(ys.len(), ys.iter().collect::<std::collections::HashSet<_>>().len(), "one entry per year: {ys:?}");
        let tail = get_person(&c, pid, 9, 5).unwrap();
        assert_eq!((tail.shown.len(), tail.shown[0].id), (1, odd));
    }

    #[test]
    fn face_data_can_be_counted_and_deleted() {
        let mut c = db();
        add_face(&c, 1, &unit(15));
        group(&mut c).unwrap();
        assert_eq!(stats(&c).unwrap().faces, 1);
        delete_all(&mut c).unwrap();
        let st = stats(&c).unwrap();
        assert_eq!((st.faces, st.people), (0, 0));
    }

    #[test]
    fn singles_are_counted_but_hidden_by_default() {
        let mut c = db();
        add_face(&c, 1, &unit(5));
        add_face(&c, 2, &unit(6));
        add_face(&c, 3, &unit(6));
        group(&mut c).unwrap();
        let o = list_people(&c, false).unwrap();
        assert_eq!((o.people.len(), o.singles), (1, 1));
    }

    #[test]
    fn alignment_maps_landmarks_onto_the_reference() {
        // a rotated, scaled and shifted copy of the reference landmarks, each marked by a white dot
        let mut img = RgbImage::new(400, 400);
        let (ang, k): (f32, f32) = (0.2, 1.6);
        let kps = REFERENCE.map(|(x, y)| (150.0 + k * (ang.cos() * x - ang.sin() * y), 60.0 + k * (ang.sin() * x + ang.cos() * y)));
        for (x, y) in kps {
            for dy in -3i32..=3 {
                for dx in -3i32..=3 {
                    img.put_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32, image::Rgb([255, 255, 255]));
                }
            }
        }
        let out = align(&img, &kps);
        for (x, y) in REFERENCE {
            assert!(out.get_pixel(x as u32, y as u32)[0] > 150, "landmark at ({x},{y}) not where the reference expects it");
        }
        assert!(out.get_pixel(5, 5)[0] < 50);
    }

    /// Manual check against a real library: `FACES_PROBE_DB=copy.db FACES_PROBE_LIB=~/Pictures/PhotoArchive FACES_PROBE_N=300 cargo test --release real_library -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_library_probe() {
        let (Ok(db), Ok(lib)) = (std::env::var("FACES_PROBE_DB"), std::env::var("FACES_PROBE_LIB")) else { return };
        let n: i64 = std::env::var("FACES_PROBE_N").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
        let mut conn = crate::db::open(Path::new(&db)).unwrap();
        // pretend everything past the first n thumbnails is already scanned
        conn.execute("DELETE FROM faces", []).unwrap();
        conn.execute("DELETE FROM face_scans", []).unwrap();
        conn.execute("DELETE FROM people", []).unwrap();
        conn.execute("INSERT INTO face_scans (asset_id, scanned_at) SELECT id, 0 FROM assets WHERE id NOT IN (SELECT id FROM assets WHERE has_thumb = 1 AND trashed_at IS NULL ORDER BY id LIMIT ?1)", [n]).unwrap();
        let t = std::time::Instant::now();
        let s = scan(&mut conn, Path::new(&lib), &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        eprintln!("{s:?} in {:.1}s", t.elapsed().as_secs_f64());
        let o = list_people(&conn, true).unwrap();
        for p in o.people.iter().take(15) {
            eprintln!("person {} faces {} photos {}", p.id, p.faces, p.photos);
        }
        eprintln!("people {} singles {}", o.people.len(), o.singles);
    }
}
