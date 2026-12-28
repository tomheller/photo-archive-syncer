//! Per-file metadata: EXIF for photos, `ffprobe` for videos (optional; degrades gracefully if absent).

use crate::dates::Stamp;
use chrono::NaiveDate;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Photo => "photo",
            Kind::Video => "video",
        }
    }
}

const PHOTO_EXT: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif"];
const VIDEO_EXT: &[&str] = &["mp4", "mov", "m4v", "mkv", "avi", "3gp", "webm"];

pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if PHOTO_EXT.contains(&ext.as_str()) {
        Some(Kind::Photo)
    } else if VIDEO_EXT.contains(&ext.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}

#[derive(Debug, Default, Clone)]
pub struct Meta {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<i64>,
    pub orientation: Option<u8>,
    pub exif_stamp: Option<Stamp>,
    pub video_stamp: Option<Stamp>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub make: Option<String>,
    pub model: Option<String>,
}

pub fn extract(path: &Path, kind: Kind) -> Meta {
    match kind {
        Kind::Photo => photo_meta(path),
        Kind::Video => video_meta(path),
    }
}

fn photo_meta(path: &Path) -> Meta {
    let mut m = Meta::default();
    if let Ok((w, h)) = image::image_dimensions(path) {
        m.width = Some(w);
        m.height = Some(h);
    }
    let Ok(file) = File::open(path) else { return m };
    let Ok(exif) = exif::Reader::new().read_from_container(&mut BufReader::new(file)) else { return m };
    use exif::{In, Tag, Value};

    let ascii = |tag: Tag| -> Option<Vec<u8>> {
        match &exif.get_field(tag, In::PRIMARY)?.value {
            Value::Ascii(v) => v.first().cloned(),
            _ => None,
        }
    };
    if let Some(raw) = ascii(Tag::DateTimeOriginal).or_else(|| ascii(Tag::DateTime)) {
        if let Ok(mut dt) = exif::DateTime::from_ascii(&raw) {
            if let Some(off) = ascii(Tag::OffsetTimeOriginal).or_else(|| ascii(Tag::OffsetTime)) {
                let _ = dt.parse_offset(&off);
            }
            if let Some(local) = NaiveDate::from_ymd_opt(dt.year as i32, dt.month as u32, dt.day as u32)
                .and_then(|d| d.and_hms_opt(dt.hour as u32, dt.minute as u32, dt.second as u32))
            {
                m.exif_stamp = Some(Stamp { local, offset_min: dt.offset.map(i32::from) });
            }
        }
    }
    m.orientation = exif.get_field(Tag::Orientation, In::PRIMARY).and_then(|f| f.value.get_uint(0)).map(|v| v as u8);
    m.make = ascii(Tag::Make).map(|v| clean(&v)).filter(|s| !s.is_empty());
    m.model = ascii(Tag::Model).map(|v| clean(&v)).filter(|s| !s.is_empty());

    let dms = |tag: Tag, ref_tag: Tag| -> Option<f64> {
        let Value::Rational(r) = &exif.get_field(tag, In::PRIMARY)?.value else { return None };
        if r.len() < 3 {
            return None;
        }
        let v = r[0].to_f64() + r[1].to_f64() / 60.0 + r[2].to_f64() / 3600.0;
        let neg = ascii(ref_tag).map(|s| matches!(s.first(), Some(b'S') | Some(b'W'))).unwrap_or(false);
        Some(if neg { -v } else { v })
    };
    if let (Some(lat), Some(lon)) = (dms(Tag::GPSLatitude, Tag::GPSLatitudeRef), dms(Tag::GPSLongitude, Tag::GPSLongitudeRef)) {
        if lat.abs() <= 90.0 && lon.abs() <= 180.0 && !(lat == 0.0 && lon == 0.0) {
            m.lat = Some(lat);
            m.lon = Some(lon);
        }
    }
    m
}

fn clean(v: &[u8]) -> String {
    String::from_utf8_lossy(v).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()
}

fn video_meta(path: &Path) -> Meta {
    let mut m = Meta::default();
    let Ok(out) = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
    else {
        return m; // ffprobe missing: still import, just without metadata
    };
    let Ok(j) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else { return m };
    if let Some(d) = j["format"]["duration"].as_str().and_then(|s| s.parse::<f64>().ok()) {
        m.duration_ms = Some((d * 1000.0) as i64);
    }
    if let Some(s) = j["streams"].as_array().and_then(|a| a.iter().find(|s| s["codec_type"] == "video")) {
        m.width = s["width"].as_u64().map(|v| v as u32);
        m.height = s["height"].as_u64().map(|v| v as u32);
    }
    let tags = &j["format"]["tags"];
    if let Some(ct) = tags["creation_time"].as_str() {
        if let Ok(t) = chrono::DateTime::parse_from_rfc3339(ct) {
            m.video_stamp = Some(Stamp { local: t.naive_local(), offset_min: Some(t.offset().local_minus_utc() / 60) });
        }
    }
    if let Some(loc) = tags["location"].as_str().or_else(|| tags["com.apple.quicktime.location.ISO6709"].as_str()) {
        if let Some((lat, lon)) = parse_iso6709(loc) {
            m.lat = Some(lat);
            m.lon = Some(lon);
        }
    }
    m
}

/// `+51.5074-000.1278/` → (51.5074, -0.1278)
pub fn parse_iso6709(s: &str) -> Option<(f64, f64)> {
    let s = s.trim_end_matches('/');
    let split = s.char_indices().skip(1).find(|(_, c)| *c == '+' || *c == '-').map(|(i, _)| i)?;
    let lat: f64 = s[..split].parse().ok()?;
    let rest = &s[split..];
    // a third component (altitude) may follow the longitude
    let end = rest.char_indices().skip(1).find(|(_, c)| *c == '+' || *c == '-').map(|(i, _)| i).unwrap_or(rest.len());
    let lon: f64 = rest[..end].parse().ok()?;
    Some((lat, lon))
}

/// Lens, exposure, aperture, ISO and focal length as label/value pairs, read from the file when asked (not stored).
pub fn shooting_details(path: &Path) -> Vec<(String, String)> {
    use exif::{In, Tag};
    let Ok(file) = File::open(path) else { return vec![] };
    let Ok(exif) = exif::Reader::new().read_from_container(&mut BufReader::new(file)) else { return vec![] };
    let show = |tag: Tag| exif.get_field(tag, In::PRIMARY).map(|f| f.display_value().with_unit(&exif).to_string()).map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty());
    let mut out = vec![];
    for (label, tag) in [("Lens", Tag::LensModel), ("Exposure", Tag::ExposureTime), ("Aperture", Tag::FNumber), ("ISO", Tag::PhotographicSensitivity), ("Focal length", Tag::FocalLength)] {
        if let Some(v) = show(tag) { out.push((label.to_string(), v)); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_extension() {
        assert_eq!(kind_of(Path::new("a/B.JPG")), Some(Kind::Photo));
        assert_eq!(kind_of(Path::new("clip.MOV")), Some(Kind::Video));
        assert_eq!(kind_of(Path::new("notes.txt")), None);
        assert_eq!(kind_of(Path::new("noext")), None);
    }

    #[test]
    fn iso6709() {
        assert_eq!(parse_iso6709("+51.5074-000.1278/"), Some((51.5074, -0.1278)));
        assert_eq!(parse_iso6709("-33.8688+151.2093+012.000/"), Some((-33.8688, 151.2093)));
        assert_eq!(parse_iso6709("garbage"), None);
    }
}
