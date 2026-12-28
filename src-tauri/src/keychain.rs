//! The system keychain (GNOME Keyring or KWallet through Secret Service, macOS Keychain, Windows Credential Manager): the place for
//! a WhatsApp backup key when no password manager is used. Encrypted by the system and unlocked with the login.
//! Calls can wait for an unlock prompt, so never make them on the main thread or while holding a lock.
use crate::secrets::{KeyError, KeyProblem};
use zeroize::Zeroizing;

#[cfg(not(test))]
mod store {
    const SERVICE: &str = "Photo Archive Syncer";
    fn entry(account: &str) -> keyring::Result<keyring::Entry> { keyring::Entry::new(SERVICE, account) }
    pub fn set(account: &str, key: &str) -> keyring::Result<()> { entry(account)?.set_password(key) }
    pub fn get(account: &str) -> keyring::Result<Option<String>> {
        match entry(account)?.get_password() { Ok(k) => Ok(Some(k)), Err(keyring::Error::NoEntry) => Ok(None), Err(e) => Err(e) }
    }
    pub fn delete(account: &str) -> keyring::Result<()> {
        match entry(account)?.delete_credential() { Ok(()) | Err(keyring::Error::NoEntry) => Ok(()), Err(e) => Err(e) }
    }
}

/// Tests never touch the keychain of the person running them. An account containing "locked" stands for one that cannot be opened.
#[cfg(test)]
mod store {
    use std::{cell::RefCell, collections::HashMap};
    thread_local!(static KEYS: RefCell<HashMap<String, String>> = RefCell::default());
    fn open(account: &str) -> Result<(), String> { if account.contains("locked") { Err("locked".into()) } else { Ok(()) } }
    pub fn set(account: &str, key: &str) -> Result<(), String> { open(account)?; KEYS.with(|k| k.borrow_mut().insert(account.into(), key.into())); Ok(()) }
    pub fn get(account: &str) -> Result<Option<String>, String> { open(account)?; Ok(KEYS.with(|k| k.borrow().get(account).cloned())) }
    pub fn delete(account: &str) -> Result<(), String> { open(account)?; KEYS.with(|k| k.borrow_mut().remove(account)); Ok(()) }
}

fn failed(e: impl std::fmt::Display) -> KeyError {
    KeyError { problem: KeyProblem::Keychain, message: format!("The system keychain could not be used: {e}. Unlock it and try again, or keep the key in 1Password.") }
}

/// Save a key and read it back: some systems accept a password they do not keep.
pub fn save(account: &str, key: &str) -> Result<(), KeyError> {
    store::set(account, key).map_err(failed)?;
    match load(account)? {
        Some(k) if *k == key => Ok(()),
        _ => Err(failed("it did not keep the key")),
    }
}

pub fn load(account: &str) -> Result<Option<Zeroizing<String>>, KeyError> {
    Ok(store::get(account).map_err(failed)?.map(Zeroizing::new))
}

pub fn delete(account: &str) -> Result<(), KeyError> {
    store::delete(account).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_replaces_and_forgets() {
        assert!(load("a").unwrap().is_none());
        save("a", "one").unwrap();
        save("a", "two").unwrap();
        assert_eq!(load("a").unwrap().unwrap().as_str(), "two");
        delete("a").unwrap();
        delete("a").unwrap();
        assert!(load("a").unwrap().is_none());
        assert_eq!(save("locked", "x").unwrap_err().problem, KeyProblem::Keychain);
    }
}
