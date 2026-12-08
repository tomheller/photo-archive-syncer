//! Tells memes, GIFs, stickers and screenshots from real photos, so a library can put the photos first.
//!
//! No model: a handful of cheap signals. WhatsApp strips EXIF, so "no camera tag" alone proves nothing; what separates
//! the two is shape (stickers are 512 px WebP, GIFs are short silent MP4s), and how the picture looks (few flat colours,
//! a plain white or black caption band). Anything with a camera tag or GPS is never classified: that is a real photo.
//! Nothing is hidden or deleted by this: it only fills `assets.media_class`, which the library can filter on.

use crate::thumbs;
use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a picture looks like, measured on its 256 px thumbnail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Colour bins (4 bits per channel) that hold at least 0.3% of the pixels. Photos have dozens to hundreds.
    pub palette: usize,
    /// Share of near-white pixels overall. (Near-black is not counted: night photos are black too.)
    pub white: f32,
    /// The larger share of near-white pixels in the top or bottom fifth.
    pub band: f32,
    /// Share of near-white pixels in the middle: low when white is only a border.
    pub mid: f32,
}

pub fn look(img: &image::RgbImage) -> Look {
    let (w, h) = img.dimensions();
    let total = (w * h).max(1) as usize;
    let mut bins = vec![0u32; 4096];
    for p in img.pixels() {
        bins[((p[0] >> 4) as usize) << 8 | ((p[1] >> 4) as usize) << 4 | (p[2] >> 4) as usize] += 1;
    }
    let palette = bins.iter().filter(|&&c| c as usize * 1000 >= total * 3).count();
    let white = |y0: u32, y1: u32| -> f32 {
        let (mut n, mut f) = (0u32, 0u32);
        for y in y0..y1 {
            for x in 0..w {
                n += 1;
                f += img.get_pixel(x, y).0.iter().all(|&c| c > 235) as u32;
            }
        }
        if n == 0 { 0.0 } else { f as f32 / n as f32 }
    };
    let fifth = h / 5;
    Look { palette, white: white(0, h), band: white(0, fifth).max(white(h - fifth, h)), mid: white(fifth, h - fifth) }
}

pub struct Signals<'a> {
    pub ext: &'a str,
    pub name: &'a str,
    pub is_video: bool,
    pub width: u32,
    pub height: u32,
    pub duration_ms: i64,
    /// Only known for short videos (`ffprobe`).
    pub has_audio: Option<bool>,
    pub camera_or_gps: bool,
    pub whatsapp: bool,
    pub look: Option<Look>,
}

/// `None` = an ordinary photo or video.
pub fn classify(s: &Signals) -> Option<&'static str> {
    if s.camera_or_gps {
        return None;
    }
    if s.is_video {
        // WhatsApp sends GIFs as short MP4s without sound.
        return (s.whatsapp && s.duration_ms > 0 && s.duration_ms <= 20_000 && s.has_audio == Some(false)).then_some("gif");
    }
    if s.ext == "gif" {
        return Some("gif");
    }
    let name = s.name.to_ascii_lowercase();
    if name.contains("screenshot") || name.starts_with("screen shot") || name.starts_with("bildschirmfoto") {
        return Some("screenshot");
    }
    if s.ext == "webp" && s.width <= 512 && s.height <= 512 && s.width.max(s.height) >= 256 {
        return Some("sticker");
    }
    let (w, h) = (s.width.max(1) as f32, s.height.max(1) as f32);
    let ratio = w.max(h) / w.min(h);
    // A tall or wide shape alone proves nothing (9:16 phone photos, panoramas): it has to look like flat app screens too.
    if ratio >= 1.9 && (s.ext == "png" || s.look.is_some_and(|l| l.palette <= 45 && l.white >= 0.25)) {
        return Some("screenshot"); // phone screens are 19.5:9 and up; a picture without camera data of that shape is a screen grab
    }
    let look = s.look?;
    if look.white >= 0.5 && look.palette <= 24 {
        return Some("meme"); // white-background graphics: quote cards, cartoons, colouring pages
    }
    None
}

fn has_audio(path: &Path) -> Option<bool> {
    let out = Command::new("ffprobe").args(["-v", "quiet", "-select_streams", "a", "-show_entries", "stream=codec_type", "-of", "csv=p=0"]).arg(path).output().ok()?;
    out.status.success().then(|| !out.stdout.iter().all(|b| b.is_ascii_whitespace()))
}

/// Classify every asset not looked at yet. Cheap enough to run after every import and once at start-up for old libraries.
pub fn classify_pending(conn: &mut Connection, library: &Path, cancel: &AtomicBool) -> Result<usize> {
    let rows: Vec<(i64, String, String, Option<u32>, Option<u32>, Option<i64>, bool, bool, bool, String)> = {
        let mut stmt = conn.prepare(
            "SELECT a.id, a.kind, a.path, a.width, a.height, a.duration_ms, a.camera_make IS NOT NULL OR a.lat IS NOT NULL, a.has_thumb,
                    EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = a.id AND o.wa = 1), lower(hex(a.content_hash))
             FROM assets a WHERE a.media_class_at IS NULL AND a.class_locked = 0",
        )?;
        let r = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)))?.collect::<rusqlite::Result<_>>()?;
        r
    };
    let mut n = 0;
    for chunk in rows.chunks(200) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let tx = conn.transaction()?;
        for (id, kind, path, w, h, dur, camera, has_thumb, wa, hex) in chunk {
            let file = Path::new(path);
            let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let is_video = kind == "video";
            let look = (!is_video && !camera && *has_thumb)
                .then(|| image::open(thumbs::thumb_path(library, 256, hex)).ok().map(|i| look(&i.to_rgb8())))
                .flatten();
            let audio = (is_video && *wa && !camera && dur.is_some_and(|d| d <= 20_000)).then(|| has_audio(&library.join("originals").join(path))).flatten();
            let class = classify(&Signals { ext: &ext, name, is_video, width: w.unwrap_or(0), height: h.unwrap_or(0), duration_ms: dur.unwrap_or(0), has_audio: audio, camera_or_gps: *camera, whatsapp: *wa, look });
            tx.execute("UPDATE assets SET media_class = ?2, media_class_at = strftime('%s','now') WHERE id = ?1", params![id, class])?;
            n += 1;
        }
        tx.commit()?;
    }
    Ok(n)
}

/// The user's call: `None` = "this is a real photo", and a rescan leaves it alone.
pub fn set_class(conn: &Connection, ids: &[i64], class: Option<&str>) -> Result<()> {
    for id in ids {
        conn.execute("UPDATE assets SET media_class = ?2, class_locked = 1, media_class_at = strftime('%s','now') WHERE id = ?1", params![id, class])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn s<'a>(ext: &'a str) -> Signals<'a> {
        Signals { ext, name: "IMG-20240101-WA0001.jpg", is_video: false, width: 1280, height: 960, duration_ms: 0, has_audio: None, camera_or_gps: false, whatsapp: true, look: None }
    }

    #[test]
    fn camera_photos_are_never_classified() {
        let mut x = s("jpg");
        x.camera_or_gps = true;
        x.look = Some(Look { palette: 3, white: 1.0, band: 1.0, mid: 1.0 });
        assert_eq!(classify(&x), None);
    }
    #[test]
    fn short_silent_whatsapp_videos_are_gifs_but_not_ones_with_sound() {
        let mut v = s("mp4");
        v.is_video = true;
        v.duration_ms = 4000;
        v.has_audio = Some(false);
        assert_eq!(classify(&v), Some("gif"));
        v.has_audio = Some(true);
        assert_eq!(classify(&v), None);
        v.has_audio = Some(false);
        v.whatsapp = false;
        assert_eq!(classify(&v), None);
    }
    #[test]
    fn stickers_gifs_and_screenshots_by_shape_and_name() {
        let mut x = s("webp");
        x.width = 512; x.height = 512;
        assert_eq!(classify(&x), Some("sticker"));
        assert_eq!(classify(&s("gif")), Some("gif"));
        let mut y = s("png");
        y.width = 1080; y.height = 2400;
        assert_eq!(classify(&y), Some("screenshot"));
        let mut t = s("jpg");
        t.width = 1080; t.height = 2400;
        assert_eq!(classify(&t), None); // a tall photo, no look: leave it
        t.look = Some(Look { palette: 30, white: 0.5, band: 0.0, mid: 0.5 });
        assert_eq!(classify(&t), Some("screenshot"));
        let mut z = s("jpg");
        z.name = "Screenshot_2024.jpg";
        assert_eq!(classify(&z), Some("screenshot"));
    }
    #[test]
    fn white_graphics_are_memes_but_photos_and_night_shots_are_not() {
        let mut x = s("jpg");
        x.look = Some(Look { palette: 8, white: 0.8, band: 0.9, mid: 0.7 });
        assert_eq!(classify(&x), Some("meme"));
        x.look = Some(Look { palette: 60, white: 0.3, band: 0.9, mid: 0.1 }); // bright sky above a photo: not a caption
        assert_eq!(classify(&x), None);
        x.look = Some(Look { palette: 14, white: 0.0, band: 0.0, mid: 0.0 }); // a dark photo
        assert_eq!(classify(&x), None);
        x.look = Some(Look { palette: 150, white: 0.2, band: 0.2, mid: 0.2 });
        assert_eq!(classify(&x), None);
    }
    #[test]
    fn look_measures_a_caption_band_and_a_flat_card() {
        let mut card = RgbImage::from_pixel(100, 100, Rgb([255, 255, 255]));
        for y in 40..60 { for x in 0..100 { card.put_pixel(x, y, Rgb([200, 30, 30])); } }
        let l = look(&card);
        assert!(l.palette <= 4 && l.band > 0.9 && l.white > 0.7);
        let noise = RgbImage::from_fn(100, 100, |x, y| Rgb([(x * 2) as u8, (y * 2) as u8, ((x + y) % 256) as u8]));
        assert!(look(&noise).palette > 90);
    }

    /// Run on a copy of a real library: `MC_DB=/copy/library.db MC_LIB=/library cargo test --lib real_library -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_library_classify() {
        let (db, lib) = (std::env::var("MC_DB").unwrap(), std::env::var("MC_LIB").unwrap());
        let mut c = crate::db::open(Path::new(&db)).unwrap();
        c.execute("UPDATE assets SET media_class_at = NULL WHERE class_locked = 0", []).unwrap();
        let n = classify_pending(&mut c, Path::new(&lib), &AtomicBool::new(false)).unwrap();
        println!("classified {n}");
        let mut q = c.prepare("SELECT coalesce(media_class,'(photo)'), EXISTS(SELECT 1 FROM occurrences o WHERE o.asset_id=a.id AND o.wa=1), count(*) FROM assets a GROUP BY 1,2").unwrap();
        for r in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))).unwrap() {
            let (k, wa, n) = r.unwrap();
            println!("{k:12} wa={wa} {n}");
        }
    }
}
