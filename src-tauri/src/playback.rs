//! Playback fallback: a phone video the viewer's engine cannot decode (often HEVC) gets an H.264/AAC copy, made on first
//! need and kept under `<library>/.cache/playback`. The original is never touched.

use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn cache_path(library: &Path, hash_hex: &str) -> PathBuf {
    library.join(".cache").join("playback").join(format!("{hash_hex}.mp4"))
}

/// The compatible copy of `src`, converting it first if there is none yet. Capped at 1080 p: it is for watching, not archiving.
pub fn ensure(library: &Path, hash_hex: &str, src: &Path) -> Result<PathBuf> {
    let out = cache_path(library, hash_hex);
    if out.exists() {
        return Ok(out);
    }
    // One conversion at a time: two viewers asking for the same clip must not write the same file, and ffmpeg uses every core anyway.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if out.exists() {
        return Ok(out); // the one before us made it
    }
    std::fs::create_dir_all(out.parent().unwrap())?;
    let tmp = out.with_extension("part.mp4");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(src)
        .args(["-map", "0:v:0", "-map", "0:a:0?", "-c:v", "libx264", "-preset", "veryfast", "-crf", "26", "-pix_fmt", "yuv420p",
               "-vf", "scale=-2:'min(1080,ih)'", "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart", "-f", "mp4"])
        .arg(&tmp)
        .status();
    match status {
        Ok(s) if s.success() && tmp.exists() => {
            std::fs::rename(&tmp, &out)?;
            Ok(out)
        }
        Ok(_) => {
            let _ = std::fs::remove_file(&tmp);
            bail!("ffmpeg could not convert this video")
        }
        Err(_) => bail!("ffmpeg is not installed, so this video cannot be converted"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cache_lives_under_the_library_cache() {
        let p = super::cache_path(std::path::Path::new("/lib"), "ab12");
        assert_eq!(p, std::path::PathBuf::from("/lib/.cache/playback/ab12.mp4"));
    }
}
