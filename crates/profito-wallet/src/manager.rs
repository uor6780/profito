//! Create / import / unlock flow. One wallet per installation; the key lives in memory only while unlocked.
use crate::keys::{new_phrase, normalize_phrase, Wallet};
use crate::keystore::KeyStore;
use crate::{Error, Result, Secret};
use bip39::Language;
use rand::seq::SliceRandom;
use rand::Rng;
use serde::Serialize;
use std::sync::{Arc, Mutex, RwLock};

/// A phrase that was shown to the user but not yet confirmed. It is not saved anywhere until the quiz is passed.
pub struct Pending {
    phrase: Secret,
    /// (word index, correct word) the user must pick.
    quiz: Vec<(usize, String)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuizQuestion {
    /// 0-based index of the word in the phrase.
    pub i: usize,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletStatus {
    pub exists: bool,
    pub unlocked: bool,
    pub address: Option<String>,
    /// "keychain" | "file" | "memory"
    pub storage: String,
    pub needs_passphrase: bool,
}

pub struct WalletManager {
    store: Arc<dyn KeyStore>,
    active: RwLock<Option<Arc<Wallet>>>,
    pending: Mutex<Option<Pending>>,
}

impl WalletManager {
    pub fn new(store: Arc<dyn KeyStore>) -> Arc<WalletManager> {
        Arc::new(WalletManager { store, active: RwLock::new(None), pending: Mutex::new(None) })
    }

    pub fn status(&self) -> WalletStatus {
        let a = self.active();
        WalletStatus {
            exists: a.is_some() || self.store.exists().unwrap_or(false),
            unlocked: a.is_some(),
            address: a.map(|w| w.address()),
            storage: self.store.kind().into(),
            needs_passphrase: self.store.needs_passphrase(),
        }
    }
    /// The unlocked wallet, if any.
    pub fn active(&self) -> Option<Arc<Wallet>> {
        self.active.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn require(&self) -> Result<Arc<Wallet>> {
        self.active().ok_or(Error::Locked)
    }
    fn set_active(&self, w: Wallet) -> String {
        let addr = w.address();
        *self.active.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(w));
        addr
    }
    pub fn lock(&self) {
        *self.active.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Step 1 of "Crear wallet": a new phrase, shown once. Returns the words and the confirmation quiz.
    /// Nothing is saved yet. Calling it again discards the previous pending phrase.
    pub fn begin_create(&self) -> Result<(Vec<String>, Vec<QuizQuestion>)> {
        if self.store.exists()? || self.active().is_some() {
            return Err(Error::AlreadyExists);
        }
        let phrase = new_phrase();
        let words: Vec<String> = phrase.expose().split(' ').map(String::from).collect();
        let mut rng = rand::thread_rng();
        let mut idx: Vec<usize> = (0..words.len()).collect();
        idx.shuffle(&mut rng);
        idx.truncate(3);
        idx.sort_unstable();
        let list = Language::English.word_list();
        let mut quiz = vec![];
        let mut questions = vec![];
        for i in idx {
            let mut options = vec![words[i].clone()];
            while options.len() < 3 {
                let w = list[rng.gen_range(0..list.len())].to_string();
                if !words.contains(&w) && !options.contains(&w) {
                    options.push(w);
                }
            }
            options.shuffle(&mut rng);
            questions.push(QuizQuestion { i, options });
            quiz.push((i, words[i].clone()));
        }
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending { phrase, quiz });
        Ok((words, questions))
    }

    /// Step 2: the user picked a word for each question. On success the phrase is saved and the wallet unlocked.
    pub fn confirm_create(&self, answers: &[(usize, String)], passphrase: Option<&str>) -> Result<String> {
        let mut g = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let p = g.as_ref().ok_or_else(|| Error::Other("start again: there is no phrase waiting for confirmation".into()))?;
        let ok = p.quiz.iter().all(|(i, w)| answers.iter().any(|(ai, aw)| ai == i && aw.eq_ignore_ascii_case(w)));
        if !ok {
            return Err(Error::Other("those words do not match your phrase".into()));
        }
        let wallet = Wallet::from_phrase(&p.phrase)?;
        self.store.save(&p.phrase, passphrase)?;
        *g = None; // zeroized on drop
        Ok(self.set_active(wallet))
    }

    pub fn import(&self, phrase: &str, passphrase: Option<&str>) -> Result<String> {
        if self.store.exists()? {
            return Err(Error::AlreadyExists);
        }
        let phrase = normalize_phrase(phrase)?;
        let wallet = Wallet::from_phrase(&phrase)?;
        self.store.save(&phrase, passphrase)?;
        Ok(self.set_active(wallet))
    }

    /// Loads the key into memory (keychain: no passphrase; file: the passphrase).
    pub fn unlock(&self, passphrase: Option<&str>) -> Result<String> {
        if let Some(w) = self.active() {
            return Ok(w.address());
        }
        let phrase = self.store.load(passphrase)?;
        Ok(self.set_active(Wallet::from_phrase(&phrase)?))
    }

    /// The guarded export of the phrase. The caller must have collected the user's explicit confirmation;
    /// the file store re-checks the passphrase. The returned words must never be logged.
    pub fn reveal(&self, passphrase: Option<&str>) -> Result<Secret> {
        self.store.load(passphrase)
    }

    /// Forget the wallet on this computer (the phrase is gone unless the user wrote it down).
    pub fn delete(&self, passphrase: Option<&str>) -> Result<()> {
        if self.store.needs_passphrase() {
            self.store.load(passphrase)?; // must prove the passphrase first
        }
        self.store.delete()?;
        self.lock();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::{FileStore, MemoryStore};

    fn mgr() -> Arc<WalletManager> {
        WalletManager::new(Arc::new(MemoryStore::default()))
    }

    fn pass_quiz(m: &WalletManager, words: &[String], q: &[QuizQuestion]) -> String {
        let answers: Vec<_> = q.iter().map(|x| (x.i, words[x.i].clone())).collect();
        m.confirm_create(&answers, None).unwrap()
    }

    #[test]
    fn create_needs_the_quiz_and_then_persists() {
        let m = mgr();
        assert!(!m.status().exists);
        let (words, quiz) = m.begin_create().unwrap();
        assert_eq!(words.len(), 12);
        assert_eq!(quiz.len(), 3);
        assert!(quiz.iter().all(|q| q.options.len() == 3 && q.options.contains(&words[q.i])));
        assert!(!m.status().exists, "nothing is saved before the quiz is passed");
        // wrong answers do not save
        let wrong: Vec<_> = quiz.iter().map(|q| (q.i, "zzzz".to_string())).collect();
        assert!(m.confirm_create(&wrong, None).is_err());
        assert!(!m.status().exists);
        let addr = pass_quiz(&m, &words, &quiz);
        let st = m.status();
        assert!(st.exists && st.unlocked);
        assert_eq!(st.address.as_deref(), Some(addr.as_str()));
        // the phrase can be revealed on request and gives the same wallet
        let again = Wallet::from_phrase(&m.reveal(None).unwrap()).unwrap();
        assert_eq!(again.address(), addr);
        assert!(matches!(m.begin_create(), Err(Error::AlreadyExists)));
    }

    #[test]
    fn import_lock_unlock_with_encrypted_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(FileStore::with_test_params(dir.path().join("wallet.enc")));
        let m = WalletManager::new(store.clone());
        let phrase = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        assert!(matches!(m.import(phrase, None), Err(Error::WeakPassphrase)));
        let addr = m.import(phrase, Some("a long passphrase")).unwrap();
        assert!(matches!(m.import(phrase, Some("a long passphrase")), Err(Error::AlreadyExists)));
        m.lock();
        assert!(m.status().exists && !m.status().unlocked && m.status().needs_passphrase);
        assert!(matches!(m.require(), Err(Error::Locked)));
        assert!(matches!(m.unlock(Some("wrong passphrase")), Err(Error::BadPassphrase)));
        assert_eq!(m.unlock(Some("a long passphrase")).unwrap(), addr);
        assert!(m.require().is_ok());
        // a second manager over the same file (a restart) unlocks to the same address
        let m2 = WalletManager::new(store);
        assert_eq!(m2.unlock(Some("a long passphrase")).unwrap(), addr);
        assert!(matches!(m2.reveal(Some("nope nope nope")), Err(Error::BadPassphrase)));
    }

    #[test]
    fn bad_import_is_rejected() {
        assert!(mgr().import("not a phrase", None).is_err());
    }
}
