//! Local image understanding with CLIP (ViT-B/32, int8): every photo gets a 512-number "embedding", and a text
//! phrase can be embedded into the same space. Close = similar. That gives automatic tags ("beach", "dog") and
//! free-text search. Everything runs on this computer; the model files live in the app's data folder.

use anyhow::{bail, Context, Result};
use image::imageops::FilterType;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tract_onnx::prelude::*;

type Plan = std::sync::Arc<TypedRunnableModel>;

pub const DIM: usize = 512;
const CTX: usize = 77;
pub const FILES: [&str; 3] = ["vision_model_int8.onnx", "text_model_int8.onnx", "tokenizer.json"];

pub fn model_dir(data_dir: &Path) -> PathBuf { data_dir.join("models").join("clip") }
pub fn installed(data_dir: &Path) -> bool { FILES.iter().all(|f| model_dir(data_dir).join(f).is_file()) }

pub struct Clip {
    vision: Plan,
    text: Plan,
    tok: Tokenizer,
}

impl Clip {
    pub fn load(dir: &Path) -> Result<Self> {
        let vision = tract_onnx::onnx().with_ignore_value_info(true)
            .model_for_path(dir.join(FILES[0]))?
            .with_input_fact(0, f32::fact([1, 3, 224, 224]).into())?
            .into_optimized()?
            .into_runnable()?;
        let text = tract_onnx::onnx().with_ignore_value_info(true)
            .model_for_path(dir.join(FILES[1]))?
            .with_input_fact(0, i64::fact([1, CTX]).into())?
            .into_optimized()?
            .into_runnable()?;
        Ok(Self { vision, text, tok: Tokenizer::load(&dir.join(FILES[2]))? })
    }

    /// Unit-length embedding of a picture.
    pub fn embed_image(&self, img: &image::DynamicImage) -> Result<Vec<f32>> {
        let (w, h) = (img.width(), img.height());
        let s = 224.0 / w.min(h) as f32;
        let (nw, nh) = (((w as f32 * s).round() as u32).max(224), ((h as f32 * s).round() as u32).max(224));
        let r = img.resize_exact(nw, nh, FilterType::CatmullRom).to_rgb8();
        let (x0, y0) = ((nw - 224) / 2, (nh - 224) / 2);
        const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
        const STD: [f32; 3] = [0.268_629_54, 0.261_302_6, 0.275_777_1];
        let mut t = tract_ndarray::Array4::<f32>::zeros((1, 3, 224, 224));
        for y in 0..224 {
            for x in 0..224 {
                let p = r.get_pixel(x0 + x, y0 + y);
                for c in 0..3 { t[[0, c, y as usize, x as usize]] = (p[c] as f32 / 255.0 - MEAN[c]) / STD[c]; }
            }
        }
        let out = self.vision.run(tvec!(Tensor::from(t).into()))?;
        pick_embedding(&out)
    }

    /// Unit-length embedding of a phrase.
    pub fn embed_text(&self, text: &str) -> Result<Vec<f32>> {
        let ids = self.tok.encode(text);
        let t = tract_ndarray::Array2::from_shape_vec((1, CTX), ids)?;
        let out = self.text.run(tvec!(Tensor::from(t).into()))?;
        pick_embedding(&out)
    }
}

/// The model has several outputs (hidden states, pooled output, final embedding); the embedding is the 512-wide one.
fn pick_embedding(out: &TVec<TValue>) -> Result<Vec<f32>> {
    for o in out.iter().rev() {
        let v = o.to_plain_array_view::<f32>()?;
        if v.len() == DIM {
            return Ok(normalise(v.iter().copied().collect()));
        }
    }
    bail!("the model returned no {DIM}-number embedding")
}

pub fn normalise(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x /= n);
    v
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() }

pub fn to_blob(v: &[f32]) -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() }
pub fn from_blob(b: &[u8]) -> Vec<f32> { b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() }

// ---- tokenizer: CLIP's byte-level BPE, read from the model's tokenizer.json ----

struct Tokenizer {
    vocab: HashMap<String, i64>,
    ranks: HashMap<(String, String), usize>,
    byte_char: Vec<char>,
}

impl Tokenizer {
    fn load(path: &Path) -> Result<Self> {
        let j: serde_json::Value = serde_json::from_slice(&std::fs::read(path).context("tokenizer.json")?)?;
        let m = &j["model"];
        let vocab = m["vocab"].as_object().context("vocab")?.iter().filter_map(|(k, v)| Some((k.clone(), v.as_i64()?))).collect();
        let ranks = m["merges"].as_array().context("merges")?.iter().enumerate()
            .filter_map(|(i, v)| {
                let (a, b) = match v { serde_json::Value::String(s) => s.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string()))?, serde_json::Value::Array(p) => (p.first()?.as_str()?.to_string(), p.get(1)?.as_str()?.to_string()), _ => return None };
                Some(((a, b), i))
            })
            .collect();
        // GPT-2's reversible byte -> printable character table.
        let mut keep: Vec<u32> = (b'!' as u32..=b'~' as u32).chain(0xA1..=0xAC).chain(0xAE..=0xFF).collect();
        let mut byte_char = vec!['\0'; 256];
        for &b in &keep { byte_char[b as usize] = char::from_u32(b).unwrap(); }
        let mut extra = 0;
        for b in 0..256u32 {
            if !keep.contains(&b) { byte_char[b as usize] = char::from_u32(256 + extra).unwrap(); extra += 1; keep.push(b); }
        }
        Ok(Self { vocab, ranks, byte_char })
    }

    fn words(text: &str) -> Vec<String> {
        // lowercase, collapse whitespace; split into letter runs, single digits, and runs of anything else
        let t: String = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let (mut out, mut cur, mut kind) = (vec![], String::new(), 0u8);
        for c in t.chars() {
            let k = if c.is_alphabetic() { 1 } else if c.is_numeric() { 2 } else if c.is_whitespace() { 0 } else { 3 };
            if (k == 0 || k == 2 || k != kind) && !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
            if k != 0 { cur.push(c); }
            kind = k;
        }
        if !cur.is_empty() { out.push(cur); }
        out
    }

    fn bpe(&self, word: &str) -> Vec<i64> {
        let mut parts: Vec<String> = word.bytes().map(|b| self.byte_char[b as usize].to_string()).collect();
        if let Some(l) = parts.last_mut() { l.push_str("</w>"); }
        while parts.len() > 1 {
            let best = (0..parts.len() - 1).filter_map(|i| self.ranks.get(&(parts[i].clone(), parts[i + 1].clone())).map(|r| (*r, i))).min();
            let Some((_, i)) = best else { break };
            let merged = format!("{}{}", parts[i], parts[i + 1]);
            parts.splice(i..=i + 1, [merged]);
        }
        parts.iter().filter_map(|p| self.vocab.get(p).copied()).collect()
    }

    fn encode(&self, text: &str) -> Vec<i64> {
        let mut ids = vec![49406];
        for w in Self::words(text) { ids.extend(self.bpe(&w)); }
        ids.truncate(CTX - 1);
        ids.push(49407);
        ids.resize(CTX, 0);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the model files: CLIP_DIR=<folder with the three files> cargo test --lib clip_probe -- --ignored --nocapture
    #[test]
    #[ignore]
    fn clip_probe() {
        let dir = PathBuf::from(std::env::var("CLIP_DIR").unwrap());
        let t = std::time::Instant::now();
        let clip = Clip::load(&dir).unwrap();
        println!("load {:?}", t.elapsed());
        let img = image::open(std::env::var("CLIP_IMG").unwrap()).unwrap();
        let t = std::time::Instant::now();
        let e = clip.embed_image(&img).unwrap();
        println!("image {:?}", t.elapsed());
        for q in ["a photo of a beach", "a photo of a dog", "a photo of food", "a photo of a mountain", "a photo of people at a party", "a screenshot of a phone"] {
            println!("{q}: {:.3}", dot(&e, &clip.embed_text(q).unwrap()) * 100.0);
        }
    }
}
