use crate::{Error, Pubkey, Result, Secret};
use bip39::{Language, Mnemonic};
use ed25519_dalek::{Signer, SigningKey};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::Sha512;

type HmacSha512 = Hmac<Sha512>;

/// Solana's usual path m/44'/501'/0'/0' (all hardened).
pub const SOLANA_PATH: [u32; 4] = [44, 501, 0, 0];

/// SLIP-0010 ed25519 derivation (hardened only).
pub fn slip10_ed25519(seed: &[u8], path: &[u32]) -> [u8; 32] {
    let mut mac = HmacSha512::new_from_slice(b"ed25519 seed").expect("hmac key");
    mac.update(seed);
    let out = mac.finalize().into_bytes();
    let (mut key, mut chain) = ([0u8; 32], [0u8; 32]);
    key.copy_from_slice(&out[..32]);
    chain.copy_from_slice(&out[32..]);
    for idx in path {
        let mut mac = HmacSha512::new_from_slice(&chain).expect("hmac key");
        mac.update(&[0u8]);
        mac.update(&key);
        mac.update(&(idx | 0x8000_0000).to_be_bytes());
        let out = mac.finalize().into_bytes();
        key.copy_from_slice(&out[..32]);
        chain.copy_from_slice(&out[32..]);
    }
    key
}

/// A fresh 12-word English phrase from the OS random generator.
pub fn new_phrase() -> Secret {
    let mut entropy = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut entropy);
    let m = Mnemonic::from_entropy_in(Language::English, &entropy).expect("16 bytes is valid entropy");
    Secret::new(m.to_string())
}

/// Normalises (lowercase, single spaces) and validates a phrase (12 or 24 words, checksum included).
pub fn normalize_phrase(input: &str) -> Result<Secret> {
    let words: Vec<String> = input.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.len() != 12 && words.len() != 24 {
        return Err(Error::BadPhrase(format!("expected 12 or 24 words, got {}", words.len())));
    }
    let joined = words.join(" ");
    Mnemonic::parse_in_normalized(Language::English, &joined).map_err(|e| Error::BadPhrase(e.to_string()))?;
    Ok(Secret::new(joined))
}

/// The wallet key. `Debug` shows the address only; the key bytes are zeroized on drop.
pub struct Wallet {
    key: SigningKey,
}
impl std::fmt::Debug for Wallet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Wallet({})", self.address())
    }
}
impl Wallet {
    pub fn from_phrase(phrase: &Secret) -> Result<Wallet> {
        let m = Mnemonic::parse_in_normalized(Language::English, phrase.expose()).map_err(|e| Error::BadPhrase(e.to_string()))?;
        let seed = m.to_seed("");
        let sk = slip10_ed25519(&seed, &SOLANA_PATH);
        Ok(Wallet { key: SigningKey::from_bytes(&sk) })
    }
    /// A random key with no phrase. Only for tests and devnet experiments.
    pub fn throwaway() -> Wallet {
        let mut b = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut b);
        Wallet { key: SigningKey::from_bytes(&b) }
    }
    pub fn pubkey(&self) -> Pubkey {
        self.key.verifying_key().to_bytes()
    }
    pub fn address(&self) -> String {
        bs58::encode(self.pubkey()).into_string()
    }
    pub(crate) fn sign(&self, msg: &[u8]) -> [u8; 64] {
        self.key.sign(msg).to_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn slip10_official_vector_1() {
        // https://github.com/satoshilabs/slips/blob/master/slip-0010.md (ed25519, test vector 1)
        let seed = h("000102030405060708090a0b0c0d0e0f");
        assert_eq!(slip10_ed25519(&seed, &[]).to_vec(), h("2b4be7f19ee27bbf30c667b642d5f4aa69fd169872f8fc3059c08ebae2eb19e7"));
        assert_eq!(slip10_ed25519(&seed, &[0]).to_vec(), h("68e0fe46dfb67e368c75379acec591dad19df3cde26e63b93a8e704f1dade7a3"));
        assert_eq!(slip10_ed25519(&seed, &[0, 1]).to_vec(), h("b1d0bad404bf35da785a64ca1ac54b2617211d2777696fbffaf208f746ae84f2"));
    }

    #[test]
    fn phrase_round_trip_and_determinism() {
        let p = new_phrase();
        assert_eq!(p.expose().split(' ').count(), 12);
        let a = Wallet::from_phrase(&p).unwrap();
        let b = Wallet::from_phrase(&normalize_phrase(&format!("  {}  ", p.expose().to_uppercase())).unwrap()).unwrap();
        assert_eq!(a.address(), b.address());
        assert!(a.address().len() >= 32 && a.address().len() <= 44);
        assert_ne!(Wallet::from_phrase(&new_phrase()).unwrap().address(), a.address());
    }

    #[test]
    fn bad_phrases_are_rejected() {
        assert!(normalize_phrase("one two three").is_err());
        assert!(normalize_phrase("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon").is_err()); // bad checksum
        assert!(normalize_phrase("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").is_ok());
    }

    #[test]
    fn secrets_and_wallets_never_print_the_key() {
        let p = Secret::new("super secret words");
        assert!(!format!("{p:?}").contains("super"));
        let w = Wallet::throwaway();
        let dbg = format!("{w:?}");
        assert!(dbg.contains(&w.address()) && dbg.len() < 80);
    }
}
