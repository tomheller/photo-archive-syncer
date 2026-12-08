//! Thumbnail generation. Deviation from the plan: JPEG, not WebP — the `image` crate only encodes lossless
//! WebP, which is several times larger. Files are keyed by content hash, so they survive moves and dedupe.

use anyhow::{Context, Result};
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, metadata::Orientation, DynamicImage};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SIZES: [u32; 2] = [256, 1024];

pub fn thumb_path(library: &Path, size: u32, hash_hex: &str) -> PathBuf {
    library.join(".thumbs").join(size.to_string()).join(&hash_hex[..2]).join(format!("{hash_hex}.jpg"))
}

/// Generate all sizes for a photo. Decodes once, derives the smaller size from the larger.
pub fn generate_photo(src: &Path, library: &Path, hash_hex: &str, orientation: Option<u8>) -> Result<()> {
    let img = image::ImageReader::open(src)?.with_guessed_format()?.decode().context("decode")?;
    write_sizes(img, library, hash_hex, orientation)
}

/// Poster frame via ffmpeg (optional dependency), then the same pipeline.
pub fn generate_video(src: &Path, library: &Path, hash_hex: &str) -> Result<()> {
    let tmp = library.join(".staging").join(format!("{hash_hex}.poster.jpg"));
    fs::create_dir_all(tmp.parent().unwrap())?;
    let ok = |args: &[&str]| {
        Command::new("ffmpeg")
            .args(["-v", "error", "-y"])
            .args(args)
            .arg("-i")
            .arg(src)
            .args(["-frames:v", "1", "-vf", "scale='min(1024,iw)':-2"])
            .arg(&tmp)
            .status()
            .map(|s| s.success() && tmp.exists())
            .unwrap_or(false)
    };
    // Try 1 s in (avoids black first frames); fall back to the first frame for very short clips.
    if !ok(&["-ss", "1"]) && !ok(&[]) {
        anyhow::bail!("ffmpeg could not extract a poster frame");
    }
    let r = image::open(&tmp).context("decode poster").and_then(|img| write_sizes(img, library, hash_hex, None));
    let _ = fs::remove_file(&tmp);
    r
}

fn write_sizes(mut img: DynamicImage, library: &Path, hash_hex: &str, orientation: Option<u8>) -> Result<()> {
    if let Some(o) = orientation.and_then(Orientation::from_exif) {
        img.apply_orientation(o);
    }
    let mut cur = img;
    for &size in SIZES.iter().rev() {
        if cur.width() > size || cur.height() > size {
            cur = cur.resize(size, size, FilterType::Triangle);
        }
        let dest = thumb_path(library, size, hash_hex);
        fs::create_dir_all(dest.parent().unwrap())?;
        let tmp = dest.with_extension("jpg.tmp");
        let rgb = cur.to_rgb8();
        let mut f = fs::File::create(&tmp)?;
        JpegEncoder::new_with_quality(&mut f, 82).encode_image(&rgb)?;
        fs::rename(&tmp, &dest)?; // no fsync: a thumbnail is cheap to cut again
    }
    Ok(())
}
