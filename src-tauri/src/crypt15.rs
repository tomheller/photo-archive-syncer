//! WhatsApp `msgstore.db.crypt15` decryption (plan 4.2).
//!
//! Layout, confirmed against a real backup: `[len][0x01]` + `len` bytes of protobuf (which hold the 16-byte IV),
//! then AES-256-GCM ciphertext, then a 16-byte tag and a 16-byte MD5. The plaintext is a zlib stream holding the SQLite file.
//! The AES key comes from the 64-hex-digit backup key: HKDF-style, `HMAC(HMAC(0x00*32, root), "backup encryption" || 0x01)`.
//!
//! The whole file is read into memory (backups are tens to a few hundred MB) and the result is streamed to disk.
use aes_gcm::aead::consts::U16;
use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::aes::Aes256;
use aes_gcm::AesGcm;
use hmac::{Hmac, KeyInit as HmacInit, Mac};
use sha2::Sha256;
use std::fs;
use std::io::{self, BufWriter};
use std::path::Path;
use zeroize::Zeroize;

type Gcm = AesGcm<Aes256, U16>;

#[derive(Debug, thiserror::Error)]
pub enum Crypt15Error {
    #[error("The backup key must be 64 hexadecimal digits.")]
    BadKey,
    #[error("This is not a WhatsApp crypt15 backup.")]
    NotCrypt15,
    #[error("The key does not open this backup (wrong key, or the file is damaged).")]
    WrongKey,
    #[error("The backup decrypted, but its contents are damaged.")]
    Damaged,
    #[error("Could not read or write the file: {0}")]
    Io(#[from] io::Error),
}

const MAX_BYTES: u64 = 3 * 1024 * 1024 * 1024;

pub fn parse_key(hex: &str) -> Result<[u8; 32], Crypt15Error> {
    let h = hex.trim();
    if h.len() != 64 || !h.is_ascii() { return Err(Crypt15Error::BadKey); }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).map_err(|_| Crypt15Error::BadKey)?;
    }
    Ok(out)
}

fn hmac(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as HmacInit>::new_from_slice(key).expect("HMAC takes any key length");
    m.update(msg);
    m.finalize().into_bytes().into()
}

fn aes_key(root: &[u8; 32]) -> [u8; 32] {
    let mut prk = hmac(&[0u8; 32], root);
    let mut msg = b"backup encryption".to_vec();
    msg.push(1);
    let key = hmac(&prk, &msg);
    prk.zeroize();
    key
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let x = *b.get(*i)?;
        *i += 1;
        v |= u64::from(x & 0x7f) << shift;
        if x & 0x80 == 0 { return Some(v); }
        shift += 7;
        if shift > 63 { return None; }
    }
}

/// Fields of one protobuf message: (number, wire type, bytes for length-delimited / value for varint as 8 LE bytes).
fn fields(b: &[u8]) -> Option<Vec<(u64, Vec<u8>)>> {
    let (mut i, mut out) = (0, Vec::new());
    while i < b.len() {
        let tag = varint(b, &mut i)?;
        match tag & 7 {
            0 => { let v = varint(b, &mut i)?; out.push((tag >> 3, v.to_le_bytes().to_vec())); }
            2 => { let n = varint(b, &mut i)? as usize; let end = i.checked_add(n)?; out.push((tag >> 3, b.get(i..end)?.to_vec())); i = end; }
            1 => i = i.checked_add(8)?,
            5 => i = i.checked_add(4)?,
            _ => return None,
        }
    }
    Some(out)
}

/// The IV sits in the header: field 3 of the prefix message holds a message whose field 1 is the 16 IV bytes.
fn read_iv(proto: &[u8]) -> Option<[u8; 16]> {
    let inner = fields(proto)?.into_iter().find(|(n, v)| *n == 3 && v.len() > 16)?.1;
    let iv = fields(&inner)?.into_iter().find(|(n, v)| *n == 1 && v.len() == 16)?.1;
    iv.try_into().ok()
}

/// Decrypt `src` into `dest` (a SQLite file). Returns its size. `dest` is removed again on failure.
pub fn decrypt_file(src: &Path, key_hex: &str, dest: &Path) -> Result<u64, Crypt15Error> {
    let mut root = parse_key(key_hex)?;
    let size = fs::metadata(src)?.len();
    if size > MAX_BYTES { return Err(Crypt15Error::Io(io::Error::other("The backup is larger than 3 GB, which is not supported yet."))); }
    let mut data = fs::read(src)?;
    let result = (|| {
        let plen = *data.first().ok_or(Crypt15Error::NotCrypt15)? as usize;
        let start = 1 + usize::from(data.get(1) == Some(&1)) + plen;
        if plen == 0 || data.len() < start + 32 + 16 { return Err(Crypt15Error::NotCrypt15); }
        let hdr_start = start - plen;
        let iv = read_iv(&data[hdr_start..start]).ok_or(Crypt15Error::NotCrypt15)?;
        let end = data.len() - 16; // drop the trailing MD5, keep the GCM tag
        let (ct, tag) = data[start..end].split_at_mut(end - start - 16);
        let tag: [u8; 16] = (&*tag).try_into().map_err(|_| Crypt15Error::NotCrypt15)?;
        let mut key = aes_key(&root);
        let cipher = Gcm::new((&key).into());
        key.zeroize();
        cipher.decrypt_inout_detached((&iv).into(), b"", (&mut *ct).into(), (&tag).into()).map_err(|_| Crypt15Error::WrongKey)?;
        let mut z = flate2::read::ZlibDecoder::new(&*ct);
        let mut w = BufWriter::new(fs::File::create(dest)?);
        let n = io::copy(&mut z, &mut w).map_err(|_| Crypt15Error::Damaged)?;
        io::Write::flush(&mut w)?;
        Ok(n)
    })();
    root.zeroize();
    data.zeroize();
    if result.is_err() { let _ = fs::remove_file(dest); }
    let n = result?;
    // Cheap sanity check: a SQLite file starts with this.
    let mut head = [0u8; 16];
    io::Read::read_exact(&mut fs::File::open(dest)?, &mut head).map_err(|_| Crypt15Error::Damaged)?;
    if &head != b"SQLite format 3\0" { let _ = fs::remove_file(dest); return Err(Crypt15Error::Damaged); }
    Ok(n)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    const ROOT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// Builds a file the way WhatsApp lays it out, so the test does not need a real backup.
    pub(crate) fn make(root_hex: &str, plain: &[u8]) -> Vec<u8> {
        let iv = [7u8; 16];
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(plain).unwrap();
        let mut ct = z.finish().unwrap();
        let key = aes_key(&parse_key(root_hex).unwrap());
        let tag = Gcm::new((&key).into()).encrypt_inout_detached((&iv).into(), b"", (&mut ct[..]).into()).unwrap();
        // field 3 { field 1: iv }, with a version field first like the real header
        let mut inner = vec![0x0a, 16];
        inner.extend_from_slice(&iv);
        let mut proto = vec![0x08, 0x01, 0x1a, inner.len() as u8];
        proto.extend_from_slice(&inner);
        let mut out = vec![proto.len() as u8, 1];
        out.extend_from_slice(&proto);
        out.extend_from_slice(&ct);
        out.extend_from_slice(&tag);
        out.extend_from_slice(&[0u8; 16]);
        out
    }

    #[test]
    fn round_trip_and_wrong_key() {
        let dir = tempfile::tempdir().unwrap();
        let mut plain = b"SQLite format 3\0".to_vec();
        plain.extend((0..5000u32).flat_map(|i| i.to_le_bytes()));
        let src = dir.path().join("m.crypt15");
        fs::write(&src, make(ROOT, &plain)).unwrap();
        let out = dir.path().join("m.db");
        assert_eq!(decrypt_file(&src, ROOT, &out).unwrap(), plain.len() as u64);
        assert_eq!(fs::read(&out).unwrap(), plain);

        let wrong = "ff".repeat(32);
        let out2 = dir.path().join("w.db");
        assert!(matches!(decrypt_file(&src, &wrong, &out2), Err(Crypt15Error::WrongKey)));
        assert!(!out2.exists(), "nothing is left behind on failure");
        assert!(matches!(decrypt_file(&src, "not a key", &out2), Err(Crypt15Error::BadKey)));
    }

    #[test]
    fn not_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("x");
        fs::write(&src, b"SQLite format 3\0 plain database, not encrypted at all.....").unwrap();
        assert!(matches!(decrypt_file(&src, ROOT, &dir.path().join("o")), Err(Crypt15Error::NotCrypt15)));
    }

    /// Against a real backup, when one is provided: PAS_TEST_CRYPT15 and PAS_TEST_KEY (never printed).
    #[test]
    #[ignore]
    fn real_backup() {
        let (Ok(f), Ok(k)) = (std::env::var("PAS_TEST_CRYPT15"), std::env::var("PAS_TEST_KEY")) else { return };
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("real.db");
        let n = decrypt_file(Path::new(&f), &k, &out).unwrap();
        assert!(n > 1_000_000);
        let c = rusqlite::Connection::open(&out).unwrap();
        let chats: i64 = c.query_row("SELECT count(*) FROM chat", [], |r| r.get(0)).unwrap();
        assert!(chats > 0);
    }
}
