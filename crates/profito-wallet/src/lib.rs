//! profito-wallet: the local Solana wallet. **No network code lives here** (the AI and the market never see keys).
//!
//! * `keys`     BIP39 phrase -> SLIP-0010 ed25519 key (m/44'/501'/0'/0', the Phantom/Solflare path)
//! * `keystore` where the phrase is kept: OS keychain, or an encrypted file (Argon2id + XChaCha20-Poly1305)
//! * `tx`       parse a transaction and enforce the signing guards (allowed programs, SOL out cap, no token transfers)
//! * `build`    transfers (SOL / SPL token) built locally for "Retirar"
//! * `manager`  create / import / unlock flow used by the API
//!
//! Rule: the phrase and the key are never logged, printed, serialized or sent. `Secret` and `Wallet` have
//! redacted `Debug` and zeroize their memory on drop.

pub mod build;
pub mod keys;
pub mod keystore;
pub mod manager;
pub mod secret;
pub mod tx;

pub use keys::Wallet;
pub use keystore::{open_named_store, open_store, KeyStore, KeychainStore, MemoryStore, Storage};
pub use manager::{Pending, WalletManager, WalletStatus};
pub use secret::Secret;
pub use tx::{Pubkey, SignPolicy};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid recovery phrase: {0}")]
    BadPhrase(String),
    #[error("{0}")]
    Store(String),
    #[error("wrong passphrase or damaged wallet file")]
    BadPassphrase,
    #[error("a passphrase of at least 8 characters is needed")]
    WeakPassphrase,
    #[error("wallet is locked")]
    Locked,
    #[error("no wallet yet")]
    NoWallet,
    #[error("a wallet already exists on this computer")]
    AlreadyExists,
    #[error("invalid address: {0}")]
    BadAddress(String),
    #[error("transaction refused by the signing guard: {0}")]
    Guard(String),
    #[error("malformed transaction: {0}")]
    Malformed(String),
    #[error("{0}")]
    Other(String),
}
pub type Result<T> = std::result::Result<T, Error>;
