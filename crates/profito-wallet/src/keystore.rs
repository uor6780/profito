//! Where the recovery phrase lives. The OS keychain is the default; headless machines (no keychain, VPS, Docker)
//! use an encrypted file: Argon2id (64 MiB, t=3) -> XChaCha20-Poly1305, written with owner-only permissions.
use crate::{Error, Result, Secret};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const SERVICE: &str = "fun.profito.wallet";
const ACCOUNT: &str = "recovery-phrase";
const AAD: &[u8] = b"profito-wallet-v1";
const MIN_PASS: usize = 8;

pub trait KeyStore: Send + Sync {
    /// "keychain" | "file" | "memory"
    fn kind(&self) -> &'static str;
    /// The file store needs a passphrase to save and to load; the keychain protects the phrase itself.
    fn needs_passphrase(&self) -> bool;
    fn exists(&self) -> Result<bool>;
    fn save(&self, phrase: &Secret, passphrase: Option<&str>) -> Result<()>;
    fn load(&self, passphrase: Option<&str>) -> Result<Secret>;
    fn delete(&self) -> Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    /// Keychain if it works on this machine, otherwise the encrypted file.
    Auto,
    Keychain,
    File,
}

/// Picks the store. `dir` holds `wallet.enc` for the file store.
pub fn open_store(kind: Storage, dir: &Path) -> Arc<dyn KeyStore> {
    open_named_store(kind, dir, KeychainStore::wallet(), "wallet.enc")
}

/// Same choice for any other small secret (the AI key): its own keychain entry and its own encrypted file.
pub fn open_named_store(kind: Storage, dir: &Path, keychain: KeychainStore, file_name: &str) -> Arc<dyn KeyStore> {
    let file = || -> Arc<dyn KeyStore> { Arc::new(FileStore::new(dir.join(file_name))) };
    match kind {
        Storage::File => file(),
        Storage::Keychain => Arc::new(keychain),
        Storage::Auto => {
            // An existing encrypted file wins (the user already chose it), then a working keychain, then the file.
            if dir.join(file_name).is_file() {
                return file();
            }
            if keychain.usable() {
                Arc::new(keychain)
            } else {
                file()
            }
        }
    }
}

// ───────────────────────── OS keychain ─────────────────────────
#[derive(Clone, Copy)]
pub struct KeychainStore {
    account: &'static str,
}
impl KeychainStore {
    /// The recovery phrase.
    pub const fn wallet() -> Self {
        Self { account: ACCOUNT }
    }
    /// Another secret of the app, under its own keychain entry (e.g. "typesafe-api-key").
    pub const fn named(account: &'static str) -> Self {
        Self { account }
    }
    fn entry(&self) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, self.account).map_err(|e| Error::Store(format!("keychain: {e}")))
    }
    /// True when the keychain answers (found or "no entry yet"); false on "no secret service", sandbox, etc.
    pub fn usable(&self) -> bool {
        matches!(self.entry().map(|e| e.get_password()), Ok(Ok(_)) | Ok(Err(keyring::Error::NoEntry)))
    }
}
impl KeyStore for KeychainStore {
    fn kind(&self) -> &'static str {
        "keychain"
    }
    fn needs_passphrase(&self) -> bool {
        false
    }
    fn exists(&self) -> Result<bool> {
        match self.entry()?.get_password() {
            Ok(_) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(e) => Err(Error::Store(format!("keychain: {e}"))),
        }
    }
    fn save(&self, phrase: &Secret, _: Option<&str>) -> Result<()> {
        self.entry()?.set_password(phrase.expose()).map_err(|e| Error::Store(format!("keychain: {e}")))
    }
    fn load(&self, _: Option<&str>) -> Result<Secret> {
        match self.entry()?.get_password() {
            Ok(p) => Ok(Secret::new(p)),
            Err(keyring::Error::NoEntry) => Err(Error::NoWallet),
            Err(e) => Err(Error::Store(format!("keychain: {e}"))),
        }
    }
    fn delete(&self) -> Result<()> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::Store(format!("keychain: {e}"))),
        }
    }
}

// ───────────────────────── encrypted file ─────────────────────────
#[derive(Serialize, Deserialize)]
struct FileBlob {
    v: u8,
    kdf: String,
    m_kib: u32,
    t: u32,
    p: u32,
    salt: String,
    nonce: String,
    ct: String,
}

pub struct FileStore {
    path: PathBuf,
    m_kib: u32,
    t: u32,
}
impl FileStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path, m_kib: 64 * 1024, t: 3 }
    }
    /// Cheap parameters so unit tests are fast. Never used by the daemon.
    pub fn with_test_params(path: PathBuf) -> Self {
        Self { path, m_kib: 8, t: 1 }
    }
    fn derive(pass: &str, salt: &[u8], m_kib: u32, t: u32, p: u32) -> Result<Zeroizing<[u8; 32]>> {
        let params = Params::new(m_kib, t, p, Some(32)).map_err(|e| Error::Store(format!("kdf: {e}")))?;
        let mut key = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(pass.as_bytes(), salt, key.as_mut())
            .map_err(|e| Error::Store(format!("kdf: {e}")))?;
        Ok(key)
    }
}
impl KeyStore for FileStore {
    fn kind(&self) -> &'static str {
        "file"
    }
    fn needs_passphrase(&self) -> bool {
        true
    }
    fn exists(&self) -> Result<bool> {
        Ok(self.path.is_file())
    }
    fn save(&self, phrase: &Secret, passphrase: Option<&str>) -> Result<()> {
        let pass = passphrase.filter(|p| p.chars().count() >= MIN_PASS).ok_or(Error::WeakPassphrase)?;
        let (mut salt, mut nonce) = ([0u8; 16], [0u8; 24]);
        rand::rngs::OsRng.fill_bytes(&mut salt);
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let key = Self::derive(pass, &salt, self.m_kib, self.t, 1)?;
        let cipher = XChaCha20Poly1305::new(key.as_ref().into());
        let ct = cipher
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: phrase.expose().as_bytes(), aad: AAD })
            .map_err(|_| Error::Store("encryption failed".into()))?;
        let blob = FileBlob { v: 1, kdf: "argon2id".into(), m_kib: self.m_kib, t: self.t, p: 1, salt: B64.encode(salt), nonce: B64.encode(nonce), ct: B64.encode(ct) };
        let text = serde_json::to_string_pretty(&blob).map_err(|e| Error::Store(e.to_string()))?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::Store(format!("cannot create {}: {e}", dir.display())))?;
        }
        let tmp = self.path.with_extension("enc.tmp");
        write_private(&tmp, text.as_bytes())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| Error::Store(format!("cannot write wallet file: {e}")))
    }
    fn load(&self, passphrase: Option<&str>) -> Result<Secret> {
        let pass = passphrase.ok_or(Error::BadPassphrase)?;
        let text = std::fs::read_to_string(&self.path).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Error::NoWallet } else { Error::Store(format!("cannot read wallet file: {e}")) })?;
        let b: FileBlob = serde_json::from_str(&text).map_err(|_| Error::Store("wallet file is damaged".into()))?;
        if b.v != 1 || b.kdf != "argon2id" || b.m_kib > 1024 * 1024 || b.t > 20 {
            return Err(Error::Store("unsupported wallet file".into()));
        }
        let dec = |s: &str| B64.decode(s).map_err(|_| Error::Store("wallet file is damaged".into()));
        let (salt, nonce, ct) = (dec(&b.salt)?, dec(&b.nonce)?, dec(&b.ct)?);
        if nonce.len() != 24 {
            return Err(Error::Store("wallet file is damaged".into()));
        }
        let key = Self::derive(pass, &salt, b.m_kib, b.t, b.p)?;
        let cipher = XChaCha20Poly1305::new(key.as_ref().into());
        let pt = cipher.decrypt(XNonce::from_slice(&nonce), Payload { msg: &ct, aad: AAD }).map_err(|_| Error::BadPassphrase)?;
        let pt = Zeroizing::new(pt);
        let s = std::str::from_utf8(&pt).map_err(|_| Error::Store("wallet file is damaged".into()))?;
        Ok(Secret::new(s))
    }
    fn delete(&self) -> Result<()> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::Store(e.to_string())),
        }
    }
}

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(|e| Error::Store(format!("cannot write wallet file: {e}")))?;
    f.write_all(data).map_err(|e| Error::Store(e.to_string()))
}

// ───────────────────────── memory (tests, devnet experiments) ─────────────────────────
#[derive(Default)]
pub struct MemoryStore(Mutex<Option<Secret>>);
impl KeyStore for MemoryStore {
    fn kind(&self) -> &'static str {
        "memory"
    }
    fn needs_passphrase(&self) -> bool {
        false
    }
    fn exists(&self) -> Result<bool> {
        Ok(self.0.lock().unwrap_or_else(|e| e.into_inner()).is_some())
    }
    fn save(&self, phrase: &Secret, _: Option<&str>) -> Result<()> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(phrase.clone());
        Ok(())
    }
    fn load(&self, _: Option<&str>) -> Result<Secret> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or(Error::NoWallet)
    }
    fn delete(&self) -> Result<()> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_store_round_trip_wrong_pass_and_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let st = FileStore::with_test_params(dir.path().join("wallet.enc"));
        assert!(!st.exists().unwrap());
        let phrase = Secret::new("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about");
        assert!(matches!(st.save(&phrase, Some("short")), Err(Error::WeakPassphrase)));
        assert!(matches!(st.save(&phrase, None), Err(Error::WeakPassphrase)));
        st.save(&phrase, Some("correct horse battery")).unwrap();
        assert!(st.exists().unwrap());
        assert_eq!(st.load(Some("correct horse battery")).unwrap().expose(), phrase.expose());
        assert!(matches!(st.load(Some("wrong horse battery")), Err(Error::BadPassphrase)));
        assert!(matches!(st.load(None), Err(Error::BadPassphrase)));
        // the file never contains the words
        let raw = std::fs::read_to_string(dir.path().join("wallet.enc")).unwrap();
        assert!(!raw.contains("abandon"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("wallet.enc")).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "wallet file must be owner-only");
        }
        // tampering is detected
        let mut v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let ct = v["ct"].as_str().unwrap().to_string();
        let mut bytes = B64.decode(ct).unwrap();
        bytes[0] ^= 1;
        v["ct"] = B64.encode(bytes).into();
        std::fs::write(dir.path().join("wallet.enc"), v.to_string()).unwrap();
        assert!(matches!(st.load(Some("correct horse battery")), Err(Error::BadPassphrase)));
        st.delete().unwrap();
        assert!(!st.exists().unwrap());
    }

    #[test]
    fn memory_store_works_and_auto_prefers_existing_file() {
        let m = MemoryStore::default();
        assert!(matches!(m.load(None), Err(Error::NoWallet)));
        m.save(&Secret::new("x"), None).unwrap();
        assert_eq!(m.load(None).unwrap().expose(), "x");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("wallet.enc"), "{}").unwrap();
        assert_eq!(open_store(Storage::Auto, dir.path()).kind(), "file");
    }
}
