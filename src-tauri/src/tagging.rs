//! Automatic tags and content search, on top of `clip`.

use crate::clip::{self, Clip};
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Plain words people look for in their own photos. (tag, what to ask the model).
pub const VOCAB: &[(&str, &str)] = &[
    ("beach", "a beach"), ("sea", "the sea"), ("lake", "a lake"), ("river", "a river"), ("waterfall", "a waterfall"), ("mountain", "mountains"), ("forest", "a forest"),
    ("snow", "snow"), ("skiing", "people skiing"), ("sunset", "a sunset"), ("sunrise", "a sunrise"), ("night", "a night scene"), ("sky", "a blue sky with clouds"),
    ("flower", "flowers"), ("tree", "a tree"), ("garden", "a garden"), ("field", "a meadow or field"), ("desert", "a desert"), ("city", "a city street"), ("skyline", "a city skyline"),
    ("village", "a small village"), ("church", "a church"), ("castle", "a castle"), ("bridge", "a bridge"), ("building", "a building"), ("monument", "a monument or statue"), ("museum", "a museum"),
    ("road", "a road"), ("train", "a train"), ("airplane", "an airplane"), ("boat", "a boat"), ("car", "a car"), ("bicycle", "a bicycle"), ("motorcycle", "a motorcycle"),
    ("dog", "a dog"), ("cat", "a cat"), ("horse", "a horse"), ("cow", "a cow"), ("bird", "a bird"), ("fish", "a fish"), ("insect", "an insect"), ("animal", "a wild animal"), ("zoo", "animals in a zoo"),
    ("baby", "a baby"), ("child", "a child"), ("family", "a family together"), ("group", "a group of friends"), ("selfie", "a selfie"), ("portrait", "a portrait of a person"), ("couple", "a couple"), ("wedding", "a wedding"),
    ("birthday", "a birthday party"), ("party", "a party"), ("christmas", "christmas decorations"), ("fireworks", "fireworks"), ("concert", "a concert"), ("festival", "a festival"), ("playground", "a playground"),
    ("food", "food on a plate"), ("cake", "a cake"), ("pizza", "a pizza"), ("coffee", "a cup of coffee"), ("drink", "a drink"), ("restaurant", "a restaurant"), ("market", "a market"), ("fruit", "fruit"), ("barbecue", "a barbecue"),
    ("swimming", "people swimming"), ("hiking", "people hiking"), ("sport", "a sports game"), ("football", "a football match"), ("running", "a runner"), ("camping", "camping"), ("yoga", "a person doing yoga"),
    ("home", "a living room"), ("kitchen", "a kitchen"), ("bedroom", "a bedroom"), ("bathroom", "a bathroom"), ("office", "an office desk"), ("school", "a school classroom"), ("toy", "toys"), ("book", "a book"),
    ("computer", "a computer screen"), ("phone", "a smartphone"), ("tv", "a television"), ("clothes", "clothes"), ("shoes", "shoes"), ("jewelry", "jewelry"), ("art", "a painting or artwork"), ("drawing", "a drawing"),
    ("sign", "a street sign"), ("map", "a map"), ("document", "a printed document"), ("receipt", "a receipt"), ("whiteboard", "a whiteboard or slide"), ("screenshot", "a screenshot of an app"), ("meme", "a meme with text"),
    ("fog", "fog or mist"), ("rain", "rain"), ("rainbow", "a rainbow"), ("indoor", "an indoor scene"), ("close-up", "a close-up"), ("landscape", "a landscape"), ("panorama", "a wide panorama"), ("dinner", "people having dinner together"),
    ("hospital", "a hospital"), ("construction", "a construction site"), ("tools", "tools"), ("plants", "houseplants"), ("pool", "a swimming pool"), ("cemetery", "a cemetery"), ("farm", "a farm"), ("vineyard", "a vineyard"),
];

const THRESHOLD: f32 = 0.25; // softmax share a tag needs
const MAX_TAGS: usize = 4;

static ENGINE: Mutex<Option<Arc<Clip>>> = Mutex::new(None);

pub fn engine(data_dir: &Path) -> Result<Arc<Clip>> {
    let mut g = ENGINE.lock().unwrap();
    if let Some(e) = g.as_ref() { return Ok(e.clone()); }
    if !clip::installed(data_dir) { anyhow::bail!("The tagging model is not installed. Install it in Settings."); }
    let e = Arc::new(Clip::load(&clip::model_dir(data_dir))?);
    *g = Some(e.clone());
    Ok(e)
}

fn vocab_vectors(conn: &Connection, clip: &Clip) -> Result<Vec<(String, Vec<f32>)>> {
    let have: usize = conn.query_row("SELECT count(*) FROM tag_vocab", [], |r| r.get::<_, i64>(0))? as usize;
    if have != VOCAB.len() {
        conn.execute("DELETE FROM tag_vocab", [])?;
        for (tag, what) in VOCAB {
            let v = clip.embed_text(&format!("a photo of {what}"))?;
            conn.execute("INSERT INTO tag_vocab (tag, vec) VALUES (?1, ?2)", params![tag, clip::to_blob(&v)])?;
        }
    }
    let mut st = conn.prepare("SELECT tag, vec FROM tag_vocab ORDER BY tag")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, clip::from_blob(&r.get::<_, Vec<u8>>(1)?))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The tags for one picture: the words whose share of the softmax (logit scale 100, as CLIP is trained) is large enough.
pub fn pick_tags(emb: &[f32], vocab: &[(String, Vec<f32>)]) -> Vec<(String, f32)> {
    let logits: Vec<f32> = vocab.iter().map(|(_, v)| 100.0 * clip::dot(emb, v)).collect();
    let max = logits.iter().cloned().fold(f32::MIN, f32::max);
    let exp: Vec<f32> = logits.iter().map(|l| (l - max).exp()).collect();
    let sum: f32 = exp.iter().sum();
    let mut all: Vec<(String, f32)> = vocab.iter().zip(&exp).map(|((t, _), e)| (t.clone(), e / sum)).filter(|(_, p)| *p >= THRESHOLD).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all.truncate(MAX_TAGS);
    all
}

#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary { pub tagged: usize, pub failed: usize, pub cancelled: bool }

pub fn scan(conn: &mut Connection, library: &Path, data_dir: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(usize, usize)) -> Result<ScanSummary> {
    let clip = engine(data_dir)?;
    let vocab = vocab_vectors(conn, &clip)?;
    let todo: Vec<(i64, Vec<u8>)> = conn
        .prepare("SELECT id, content_hash FROM assets WHERE has_thumb = 1 AND trashed_at IS NULL AND id NOT IN (SELECT asset_id FROM image_embeddings) ORDER BY taken_at_utc DESC")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let pool = rayon::ThreadPoolBuilder::new().num_threads((std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 2).clamp(1, 6)).build()?;
    let mut s = ScanSummary::default();
    for (i, chunk) in todo.chunks(24).enumerate() {
        if cancel.load(Ordering::Relaxed) { s.cancelled = true; break; }
        progress(i * 24, todo.len());
        let out: Vec<(i64, Result<Vec<f32>>)> = pool.install(|| {
            chunk.par_iter().map(|(id, hash)| {
                let path = crate::thumbs::thumb_path(library, 1024, &crate::ingest::hex(hash));
                let r = image::open(&path).with_context(|| path.display().to_string()).and_then(|img| clip.embed_image(&img));
                (*id, r)
            }).collect()
        });
        let tx = conn.transaction()?;
        for (id, r) in out {
            match r {
                Ok(e) => {
                    tx.execute("INSERT OR REPLACE INTO image_embeddings (asset_id, vec) VALUES (?1, ?2)", params![id, clip::to_blob(&e)])?;
                    for (tag, p) in pick_tags(&e, &vocab) { tx.execute("INSERT OR REPLACE INTO asset_tags (asset_id, tag, score) VALUES (?1, ?2, ?3)", params![id, tag, p])?; }
                    s.tagged += 1;
                }
                Err(_) => s.failed += 1,
            }
        }
        tx.commit()?;
    }
    progress(todo.len(), todo.len());
    Ok(s)
}

/// The pictures that look most like a phrase (cosine similarity), best first, with a floor so nonsense finds nothing.
pub fn semantic_ids(conn: &Connection, clip: &Clip, phrase: &str, limit: usize) -> Result<Vec<i64>> {
    let q = clip.embed_text(phrase)?;
    let mut st = conn.prepare("SELECT e.asset_id, e.vec FROM image_embeddings e JOIN assets a ON a.id = e.asset_id WHERE a.trashed_at IS NULL")?;
    let mut scored: Vec<(f32, i64)> = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?
        .filter_map(|r| r.ok()).map(|(id, b)| (clip::dot(&q, &clip::from_blob(&b)), id)).collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(scored.into_iter().take(limit).filter(|(s, _)| *s >= 0.2).map(|(_, id)| id).collect())
}

/// For a picture with no confident tag: the few words it is closest to anyway, best first. Empty if it has no embedding yet.
pub fn closest(conn: &Connection, asset: i64, n: usize) -> Result<Vec<String>> {
    let Ok(blob) = conn.query_row("SELECT vec FROM image_embeddings WHERE asset_id = ?1", [asset], |r| r.get::<_, Vec<u8>>(0)) else { return Ok(vec![]) };
    let emb = clip::from_blob(&blob);
    let mut st = conn.prepare("SELECT tag, vec FROM tag_vocab")?;
    let mut all: Vec<(f32, String)> = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))?
        .filter_map(|r| r.ok()).map(|(t, b)| (clip::dot(&emb, &clip::from_blob(&b)), t)).collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(all.into_iter().take(n).map(|(_, t)| t).collect())
}

/// The tag a search word means ("dogs" → dog), if any.
pub fn tag_for_word(w: &str) -> Option<&'static str> {
    let w = w.to_lowercase();
    let w = if w == "children" || w == "kids" || w == "kid" { "child".to_string() } else { w };
    let singular = w.strip_suffix("ies").map(|s| format!("{s}y")).or_else(|| w.strip_suffix("es").map(String::from)).or_else(|| w.strip_suffix('s').map(String::from));
    VOCAB.iter().map(|(t, _)| *t).find(|t| *t == w || singular.as_deref() == Some(*t) || (*t == "plants" && w == "plant") || (*t == "tools" && w == "tool"))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status { pub installed: bool, pub embedded: i64, pub total: i64, pub dir: String, pub auto: bool }

pub fn status(conn: &Connection, data_dir: &Path) -> Result<Status> {
    Ok(Status {
        installed: clip::installed(data_dir),
        embedded: conn.query_row("SELECT count(*) FROM image_embeddings", [], |r| r.get(0))?,
        total: conn.query_row("SELECT count(*) FROM assets WHERE has_thumb = 1 AND trashed_at IS NULL", [], |r| r.get(0))?,
        dir: clip::model_dir(data_dir).to_string_lossy().into_owned(),
        auto: crate::db::get_setting(conn, "tags_auto")?.map(|v| v == "1").unwrap_or(true),
    })
}

/// One exact revision of the model, so the sizes and checksums below always belong to what is served.
const BASE: &str = "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/6b7c523703ae26e39be4b03774966f8571c7f523/";
/// (address, size, SHA-256), in the order of `clip::FILES`.
const REMOTE: [(&str, u64, &str); 3] = [
    ("onnx/vision_model_int8.onnx", 88_648_877, "0ab0c1b3ace708e539633af1744d5a95247fe4e14d3e08ff197ef82a6cb9bd93"),
    ("onnx/text_model_int8.onnx", 64_070_791, "18845f2ccc35223bb7fec403383a131154b11ac0918df25cf51986df5efd3a21"),
    ("tokenizer.json", 2_224_119, "f7f3b7af117d467b58374797691a6438d3e6b9e9cef800dfd5dced7f697a90cd"),
];
const MB: u64 = 1_000_000;

/// Download the model files. Only runs when the user asks. Progress is in megabytes. True when it was cancelled.
pub fn install(data_dir: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(usize, usize)) -> Result<bool> {
    let dir = clip::model_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    let total = (REMOTE.iter().map(|r| r.1).sum::<u64>() / MB) as usize;
    let (mut before, mut shown) = (0, usize::MAX);
    for ((remote, size, sha), local) in REMOTE.iter().zip(clip::FILES) {
        let dest = dir.join(local);
        if !dest.is_file() {
            let mut step = |got: u64| {
                let mb = ((before + got) / MB) as usize;
                if mb != shown { shown = mb; progress(mb.min(total), total); }
            };
            if !fetch(&format!("{BASE}{remote}"), *size, sha, &dest, cancel, &mut step)? { return Ok(true); }
        }
        before += size;
    }
    progress(total, total);
    Ok(false)
}

/// Download one file and put it in place only when it is whole and exactly the expected one. False when cancelled.
fn fetch(url: &str, size: u64, sha: &str, dest: &Path, cancel: &AtomicBool, step: &mut dyn FnMut(u64)) -> Result<bool> {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    #[allow(deprecated)] // for lacking post-quantum key exchange; the updater uses this one too, and the checksum guards the file
    let _ = rustls::crypto::ring::default_provider().install_default(); // already set is fine
    let part = dest.with_extension("part");
    let mut out = std::fs::File::create(&part)?;
    let mut hash = Sha256::new();
    let done: Result<bool> = tauri::async_runtime::block_on(async {
        let wait = std::time::Duration::from_secs(30); // without an answer or new data, not for the whole file
        let client = reqwest::Client::builder().connect_timeout(wait).read_timeout(wait).build()?;
        let offline = "The download stopped. Check the internet connection and try again.";
        let mut res = client.get(url).send().await.and_then(|r| r.error_for_status()).context(offline)?;
        let mut got = 0;
        loop {
            step(got);
            if cancel.load(Ordering::Relaxed) { return Ok(false); }
            let Some(chunk) = res.chunk().await.context(offline)? else { break };
            got += chunk.len() as u64;
            anyhow::ensure!(got <= size, "The downloaded file is not the expected one, so it was not kept.");
            hash.update(&chunk);
            out.write_all(&chunk).context("The model could not be saved. Is the disk full?")?;
        }
        let have: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        anyhow::ensure!(have == sha, "The downloaded file is not the expected one, so it was not kept.");
        Ok(true)
    });
    drop(out);
    if !matches!(done, Ok(true)) {
        let _ = std::fs::remove_file(&part);
        return done;
    }
    std::fs::rename(&part, dest)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_is_kept_only_when_it_is_the_right_file() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let mut c = c.unwrap();
                let _ = c.read(&mut [0; 2048]);
                let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
            }
        });
        let dir = tempfile::TempDir::new().unwrap();
        let (dest, sha) = (dir.path().join("m.onnx"), "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
        let files = || std::fs::read_dir(dir.path()).unwrap().count();
        let (go, stop) = (AtomicBool::new(false), AtomicBool::new(true));
        assert!(fetch(&url, 5, &"0".repeat(64), &dest, &go, &mut |_| {}).is_err(), "wrong checksum");
        assert!(fetch(&url, 4, sha, &dest, &go, &mut |_| {}).is_err(), "longer than announced");
        assert!(!fetch(&url, 5, sha, &dest, &stop, &mut |_| {}).unwrap(), "cancelled");
        assert_eq!(files(), 0, "nothing half-finished stays");
        let mut seen = 0;
        assert!(fetch(&url, 5, sha, &dest, &go, &mut |n| seen = n).unwrap());
        assert_eq!((std::fs::read(&dest).unwrap().as_slice(), seen, files()), (&b"hello"[..], 5, 1));
    }

    /// The real download, about 155 MB: `cargo test real_model_download -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_model_download() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut last = (0, 0);
        assert!(!install(dir.path(), &AtomicBool::new(false), &mut |a, b| last = (a, b)).unwrap());
        println!("{last:?}");
        assert!(clip::installed(dir.path()) && last.0 == last.1);
        Clip::load(&clip::model_dir(dir.path())).unwrap();
    }

    #[test]
    fn words_map_to_tags() {
        assert_eq!(tag_for_word("Dogs"), Some("dog"));
        assert_eq!(tag_for_word("beach"), Some("beach"));
        assert_eq!(tag_for_word("parties"), Some("party"));
        assert_eq!(tag_for_word("Nora"), None);
    }

    #[test]
    fn tags_need_a_clear_winner() {
        let a = clip::normalise(vec![1.0; clip::DIM]);
        let mut b = vec![0.0; clip::DIM];
        b[0] = 1.0;
        let vocab = vec![("same".to_string(), a.clone()), ("other".to_string(), clip::normalise(b))];
        let t = pick_tags(&a, &vocab);
        assert_eq!(t[0].0, "same");
        assert!(t[0].1 > 0.9);
    }
}
