//! The WhatsApp backup key: fetching it from 1Password through the `op` command line tool (plan 4.2), and holding it in memory.
//!
//! The key is never logged or sent to the frontend, and the only place it is ever saved is the system keychain (`keychain.rs`).
//! The settings table holds just the 1Password *reference* (e.g. `op://Personal/WhatsApp key/notesPlain`).
use serde::Serialize;
use std::io::Read;
use std::process::{Command, Stdio};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The key stays in memory for this long after it was fetched, so 1Password is not asked again for every match.
const CACHE_FOR: Duration = Duration::from_secs(12 * 3600);
/// By 1Password reference, or by keychain account for a key that was typed in.
static CACHE: LazyLock<Mutex<HashMap<String, (Zeroizing<String>, Instant)>>> = LazyLock::new(Default::default);

pub fn cached(reference: &str) -> Option<Zeroizing<String>> {
    let c = CACHE.lock().ok()?;
    c.get(reference.trim()).filter(|(_, at)| at.elapsed() < CACHE_FOR).map(|(k, _)| k.clone())
}
pub fn remember_for_a_while(reference: &str, key: &Zeroizing<String>) {
    if let Ok(mut c) = CACHE.lock() { c.insert(reference.trim().to_string(), (key.clone(), Instant::now())); }
}
pub fn forget_cached() {
    if let Ok(mut c) = CACHE.lock() { c.clear(); }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum KeyProblem {
    /// `op` is not installed.
    NotInstalled,
    /// 1Password is locked or the CLI is not signed in / not approved yet.
    Locked,
    /// The reference points at nothing.
    NotFound,
    /// The item was found but does not hold a 64-digit hexadecimal key.
    NotAKey,
    /// The system keychain is locked or missing.
    Keychain,
    /// There is no copy of the phone's backup to try the key on.
    NoBackup,
    /// The key is fine as such but does not open the backup.
    WrongKey,
    Other,
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct KeyError {
    pub problem: KeyProblem,
    pub message: String,
}

fn fail(problem: KeyProblem, message: &str) -> KeyError {
    KeyError { problem, message: message.to_string() }
}

fn find_op() -> Option<std::path::PathBuf> {
    let on_path = std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>());
    on_path.chain(["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin", "/snap/bin"].map(std::path::PathBuf::from)).map(|d| d.join("op")).find(|p| p.is_file())
}

/// `op://vault/item/field` is read as is. Anything else is taken to be an item id or title and its notes are read.
fn args_for(reference: &str) -> Vec<String> {
    let r = reference.trim();
    if r.starts_with("op://") {
        vec!["read".into(), "--no-newline".into(), r.into()]
    } else {
        vec!["item".into(), "get".into(), r.into(), "--fields".into(), "notesPlain".into(), "--reveal".into()]
    }
}

/// Find the 64 hex digits in whatever the item holds: the bare key, or a note that has the key on a line of its own or in groups.
pub fn extract_key(text: &str) -> Option<Zeroizing<String>> {
    let cleaned = text.trim().trim_matches('"');
    let is_hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    if let Some(t) = cleaned.split_whitespace().find(|t| t.len() == 64 && is_hex(t)) {
        return Some(Zeroizing::new(t.to_ascii_lowercase()));
    }
    let joined: String = cleaned.split_whitespace().collect();
    (joined.len() == 64 && is_hex(&joined)).then(|| Zeroizing::new(joined.to_ascii_lowercase()))
}

fn classify(stderr: &str) -> KeyError {
    let s = stderr.to_ascii_lowercase();
    if s.contains("authorization") || s.contains("not currently signed in") || s.contains("locked") || s.contains("no accounts configured") || s.contains("sign in") || s.contains("signin") {
        fail(KeyProblem::Locked, "1Password is locked or has not approved this app. Unlock 1Password, approve the prompt if one appears, and try again.")
    } else if s.contains("isn't an item") || s.contains("could not be found") || s.contains("not found") || s.contains("no item") || s.contains("isn't a vault") || s.contains("doesn't exist") {
        fail(KeyProblem::NotFound, "1Password has nothing at that reference. Check the vault, item and field names.")
    } else {
        // `op` messages never contain the secret, but keep this short and single-line anyway.
        let line = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("unknown error");
        fail(KeyProblem::Other, &format!("1Password could not read it: {}", line.trim().chars().take(160).collect::<String>()))
    }
}

/// Read the key. Gives up after `wait`, because `op` waits for a prompt in the 1Password app that nobody may be looking at.
pub fn read_key(reference: &str, wait: Duration) -> Result<Zeroizing<String>, KeyError> {
    let key = fetch(reference, wait)?;
    remember_for_a_while(reference, &key);
    Ok(key)
}

fn fetch(reference: &str, wait: Duration) -> Result<Zeroizing<String>, KeyError> {
    if reference.trim().is_empty() {
        return Err(fail(KeyProblem::NotFound, "No 1Password reference is set for this phone."));
    }
    let bin = find_op().ok_or_else(|| fail(KeyProblem::NotInstalled, "The 1Password command line tool (op) is not installed."))?;
    let mut child = Command::new(bin)
        .args(args_for(reference))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| fail(KeyProblem::Other, &format!("Could not start op: {e}")))?;
    let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    // Drain both pipes on threads so a full pipe never stalls `op`.
    let t_out = std::thread::spawn(move || { let mut v = Vec::new(); let _ = out.read_to_end(&mut v); Zeroizing::new(v) });
    let t_err = std::thread::spawn(move || { let mut v = String::new(); let _ = err.read_to_string(&mut v); v });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > wait => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail(KeyProblem::Locked, "1Password did not answer in time. Unlock it, approve the prompt if one appears, and try again."));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(fail(KeyProblem::Other, &format!("Could not wait for op: {e}"))),
        }
    };
    let stdout = t_out.join().unwrap_or_default();
    let stderr = t_err.join().unwrap_or_default();
    if !status.success() {
        return Err(classify(&stderr));
    }
    let text = Zeroizing::new(String::from_utf8_lossy(&stdout).into_owned());
    extract_key(&text).ok_or_else(|| fail(KeyProblem::NotAKey, "That item does not hold a 64-digit hexadecimal backup key."))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyCheck {
    pub ok: bool,
    pub problem: Option<KeyProblem>,
    pub message: String,
}

/// For the Test button: says whether a usable key is there, and nothing about its value.
pub fn check(reference: &str) -> (KeyCheck, Option<Zeroizing<String>>) {
    match read_key(reference, Duration::from_secs(45)) {
        Ok(k) => (KeyCheck { ok: true, problem: None, message: "Found a backup key.".into() }, Some(k)),
        Err(e) => (KeyCheck { ok: false, problem: Some(e.problem), message: e.message }, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn finds_the_key_in_common_shapes() {
        assert_eq!(&**extract_key(KEY).unwrap(), KEY);
        assert_eq!(&**extract_key(&format!("  {KEY}\n")).unwrap(), KEY);
        assert_eq!(&**extract_key(&format!("\"{KEY}\"")).unwrap(), KEY);
        assert_eq!(&**extract_key(&format!("WhatsApp key for Pixel:\n{}\n", KEY.to_uppercase())).unwrap(), KEY);
        let grouped: Vec<&str> = (0..8).map(|i| &KEY[i * 8..i * 8 + 8]).collect();
        assert_eq!(&**extract_key(&grouped.join(" ")).unwrap(), KEY);
        assert!(extract_key("hunter2").is_none());
        assert!(extract_key(&KEY[..63]).is_none());
    }

    #[test]
    fn explains_op_failures_without_echoing_secrets() {
        assert_eq!(classify("[ERROR] could not read secret 'op://V/I/f': error initializing client: authorization timeout").problem, KeyProblem::Locked);
        assert_eq!(classify("[ERROR] \"x\" isn't an item in the \"Personal\" vault").problem, KeyProblem::NotFound);
        assert_eq!(classify("[ERROR] something odd").problem, KeyProblem::Other);
    }

    #[test]
    fn references_map_to_the_right_command() {
        assert_eq!(args_for("op://Personal/Key/notesPlain")[0], "read");
        assert_eq!(args_for("abc123")[..2], ["item".to_string(), "get".to_string()]);
    }
}
