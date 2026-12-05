//! Capture-date resolution. Precedence (plan §4.3): EXIF → video metadata → filename → file mtime.

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateSource {
    Exif,
    VideoMeta,
    Filename,
    Mtime,
}

impl DateSource {
    pub fn as_str(self) -> &'static str {
        match self {
            DateSource::Exif => "exif",
            DateSource::VideoMeta => "video_meta",
            DateSource::Filename => "filename",
            DateSource::Mtime => "mtime",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedDate {
    pub utc: i64,
    pub offset_min: i32,
    pub source: DateSource,
}

/// A wall-clock time with an optional known UTC offset (minutes).
#[derive(Debug, Clone, Copy)]
pub struct Stamp {
    pub local: NaiveDateTime,
    pub offset_min: Option<i32>,
}

pub fn resolve(exif: Option<Stamp>, video: Option<Stamp>, filename: &str, mtime_utc: i64) -> ResolvedDate {
    if let Some(s) = exif {
        return from_stamp(s, DateSource::Exif);
    }
    if let Some(s) = video {
        return from_stamp(s, DateSource::VideoMeta);
    }
    if let Some(local) = parse_filename_date(filename) {
        return from_stamp(Stamp { local, offset_min: None }, DateSource::Filename);
    }
    ResolvedDate { utc: mtime_utc, offset_min: system_offset_at(mtime_utc), source: DateSource::Mtime }
}

fn from_stamp(s: Stamp, source: DateSource) -> ResolvedDate {
    match s.offset_min {
        Some(off) => ResolvedDate { utc: s.local.and_utc().timestamp() - off as i64 * 60, offset_min: off, source },
        None => {
            // Unknown offset: assume the system zone at that moment.
            let utc = match Local.from_local_datetime(&s.local) {
                chrono::LocalResult::Single(t) => t.timestamp(),
                chrono::LocalResult::Ambiguous(t, _) => t.timestamp(),
                chrono::LocalResult::None => s.local.and_utc().timestamp(),
            };
            ResolvedDate { utc, offset_min: system_offset_at(utc), source }
        }
    }
}

pub fn system_offset_at(utc: i64) -> i32 {
    Local
        .timestamp_opt(utc, 0)
        .single()
        .map(|t| t.offset().fix().local_minus_utc() / 60)
        .unwrap_or(0)
}

/// Local calendar day key (`YYYY-MM-DD`) for an asset: UTC + offset, so a night photo doesn't slip a day.
pub fn local_day(utc: i64, offset_min: i32) -> String {
    chrono::DateTime::from_timestamp(utc + offset_min as i64 * 60, 0)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Parse `IMG-20240131-WA0007`, `PXL_20240131_101500123`, `IMG_20240131_101500`, `20240131_101500`, `VID-20240131-WA0001`.
/// Date-only names (WhatsApp) resolve to 12:00 so the day is stable across zones.
pub fn parse_filename_date(name: &str) -> Option<NaiveDateTime> {
    let b = name.as_bytes();
    let mut i = 0;
    while i + 8 <= b.len() {
        let boundary_ok = i == 0 || !b[i - 1].is_ascii_digit();
        if boundary_ok && b[i..i + 8].iter().all(u8::is_ascii_digit) {
            let n = |r: std::ops::Range<usize>| name[r].parse::<u32>().ok();
            let (y, m, d) = (n(i..i + 4)? as i32, n(i + 4..i + 6)?, n(i + 6..i + 8)?);
            if (1990..=2100).contains(&y) {
                if let Some(date) = NaiveDate::from_ymd_opt(y, m, d) {
                    // optional separator + HHMMSS
                    let mut j = i + 8;
                    if j < b.len() && (b[j] == b'_' || b[j] == b'-') {
                        j += 1;
                    }
                    if j + 6 <= b.len() && b[j..j + 6].iter().all(u8::is_ascii_digit) {
                        let (hh, mm, ss) = (n(j..j + 2)?, n(j + 2..j + 4)?, n(j + 4..j + 6)?);
                        if let Some(t) = NaiveTime::from_hms_opt(hh, mm, ss) {
                            return Some(date.and_time(t));
                        }
                    }
                    return Some(date.and_hms_opt(12, 0, 0)?);
                }
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, mi, s).unwrap()
    }

    #[test]
    fn filename_patterns() {
        assert_eq!(parse_filename_date("IMG-20240131-WA0007.jpg"), Some(dt(2024, 1, 31, 12, 0, 0)));
        assert_eq!(parse_filename_date("PXL_20240131_101500123.jpg"), Some(dt(2024, 1, 31, 10, 15, 0)));
        assert_eq!(parse_filename_date("IMG_20240131_235959.jpg"), Some(dt(2024, 1, 31, 23, 59, 59)));
        assert_eq!(parse_filename_date("20240131_101500.mp4"), Some(dt(2024, 1, 31, 10, 15, 0)));
        assert_eq!(parse_filename_date("VID-20240131-WA0001.mp4"), Some(dt(2024, 1, 31, 12, 0, 0)));
    }

    #[test]
    fn filename_rejects_garbage() {
        assert_eq!(parse_filename_date("IMG_1234.jpg"), None);
        assert_eq!(parse_filename_date("20241345_000000.jpg"), None); // month 13
        assert_eq!(parse_filename_date("12345678901.jpg"), None); // digit run, no boundary
        assert_eq!(parse_filename_date("18500101.jpg"), None); // implausible year
    }

    #[test]
    fn precedence() {
        let exif = Stamp { local: dt(2020, 5, 1, 8, 0, 0), offset_min: Some(120) };
        let vid = Stamp { local: dt(2021, 1, 1, 0, 0, 0), offset_min: Some(0) };
        let r = resolve(Some(exif), Some(vid), "IMG_20230101_000000.jpg", 5);
        assert_eq!((r.source, r.offset_min), (DateSource::Exif, 120));
        assert_eq!(r.utc, dt(2020, 5, 1, 6, 0, 0).and_utc().timestamp());
        assert_eq!(resolve(None, Some(vid), "x.mp4", 5).source, DateSource::VideoMeta);
        assert_eq!(resolve(None, None, "IMG_20230101_000000.jpg", 5).source, DateSource::Filename);
        let m = resolve(None, None, "random.jpg", 1_700_000_000);
        assert_eq!((m.source, m.utc), (DateSource::Mtime, 1_700_000_000));
    }

    #[test]
    fn local_day_uses_offset() {
        let utc = dt(2024, 3, 4, 23, 30, 0).and_utc().timestamp();
        assert_eq!(local_day(utc, 0), "2024-03-04");
        assert_eq!(local_day(utc, 120), "2024-03-05");
    }
}
