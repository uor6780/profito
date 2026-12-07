//! Everything live mode and the wallet sheets share: config, database, wallet, RPC, Jupiter.
use profito_config::Config;
use profito_core::Mode;
use profito_solana::{Jupiter, Rpc, TokenAccount};
use profito_store::Store;
use profito_wallet::WalletManager;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

use crate::limits::{raw_to_usd, USDC_MINT};
use crate::money::Prepared;

pub const SETTING_MODE: &str = "mode";
pub const SETTING_RPC: &str = "rpc_url";
pub const SETTING_WS: &str = "ws_url";

/// What the wallet holds on chain right now.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Balances {
    pub address: String,
    pub sol: f64,
    pub sol_lamports: u64,
    pub usdc: f64,
    pub usdc_raw: u64,
    /// Everything else the wallet holds (memecoins), amount > 0.
    pub tokens: Vec<TokenBalance>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenBalance {
    pub mint: String,
    pub amount: f64,
}

pub struct Services {
    pub cfg: Arc<Config>,
    pub store: Arc<Store>,
    pub wallet: Arc<WalletManager>,
    pub jup: Jupiter,
    /// One chain operation at a time (a swap, a withdrawal, a balance sync) so the cash figure is never read mid-trade.
    pub tx_lock: tokio::sync::Mutex<()>,
    /// Pinged when the daemon must restart its engine (mode switch).
    pub restart: Notify,
    rpc: RwLock<Rpc>,
    /// Every RPC call made through `rpc()`, whichever endpoint is in use (feeds the usage meter).
    rpc_calls: Arc<AtomicU64>,
    pub(crate) prepared: Mutex<HashMap<String, Prepared>>,
    cache: Mutex<Option<(Instant, Balances)>>,
    /// Polling interval while waiting for confirmations (shortened in tests).
    pub poll: Duration,
}

impl Services {
    pub fn new(cfg: Arc<Config>, store: Arc<Store>, wallet: Arc<WalletManager>) -> Result<Arc<Services>, String> {
        let url = store.get_setting(SETTING_RPC).ok().flatten().filter(|u| valid_rpc_url(u)).unwrap_or_else(|| cfg.solana.rpc_url.clone());
        let rpc_calls = Arc::new(AtomicU64::new(0));
        let rpc = Rpc::with_counter(&url, rpc_calls.clone()).map_err(|e| e.to_string())?;
        let jup_key = std::env::var(&cfg.solana.jupiter_api_key_env).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let jup = Jupiter::new(&cfg.solana.jupiter_url, jup_key.as_deref()).map_err(|e| e.to_string())?;
        Ok(Arc::new(Services { cfg, store, wallet, jup, tx_lock: tokio::sync::Mutex::new(()), restart: Notify::new(), rpc: RwLock::new(rpc), rpc_calls, prepared: Mutex::new(HashMap::new()), cache: Mutex::new(None), poll: Duration::from_secs(1) }))
    }
    /// For tests: faster polling.
    pub fn with_poll(self: Arc<Self>, poll: Duration) -> Arc<Services> {
        match Arc::try_unwrap(self) {
            Ok(mut s) => {
                s.poll = poll;
                Arc::new(s)
            }
            Err(a) => a,
        }
    }

    pub fn rpc(&self) -> Rpc {
        self.rpc.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn rpc_host(&self) -> String {
        self.rpc().host()
    }
    pub fn is_default_rpc(&self) -> bool {
        self.store.get_setting(SETTING_RPC).ok().flatten().is_none()
    }
    /// An empty string goes back to the configured default.
    pub fn set_rpc_url(&self, url: &str) -> Result<(), String> {
        let url = url.trim();
        let effective = if url.is_empty() {
            self.store.del_setting(SETTING_RPC).map_err(|e| e.to_string())?;
            self.cfg.solana.rpc_url.clone()
        } else {
            if !valid_rpc_url(url) {
                return Err("La dirección debe empezar por https:// (o ser un servidor local)".into());
            }
            self.store.set_setting(SETTING_RPC, url).map_err(|e| e.to_string())?;
            url.to_string()
        };
        *self.rpc.write().unwrap_or_else(|e| e.into_inner()) = Rpc::with_counter(&effective, self.rpc_calls.clone()).map_err(|e| e.to_string())?;
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }

    /// Total RPC calls made since the app started.
    pub fn rpc_calls_total(&self) -> u64 {
        self.rpc_calls.load(Ordering::Relaxed)
    }
    /// Your own provider (not the free public node): the one whose calls may cost money.
    pub fn rpc_is_custom(&self) -> bool {
        !self.rpc().is_public()
    }
    /// The WebSocket for instant wallet tracking: the one you saved, the one in `profito.toml`, or (with your own RPC)
    /// the same address as the RPC over `wss://`. `None` = the free public node: polling only.
    pub fn ws_url(&self) -> Option<String> {
        if let Some(u) = self.store.get_setting(SETTING_WS).ok().flatten().filter(|u| valid_ws_url(u)) {
            return Some(u);
        }
        if let Some(u) = self.cfg.solana.ws_url.clone() {
            return Some(u);
        }
        let rpc = self.rpc();
        (!rpc.is_public() && rpc.ws_url().starts_with("wss://")).then(|| rpc.ws_url())
    }
    pub fn has_custom_ws(&self) -> bool {
        self.store.get_setting(SETTING_WS).ok().flatten().is_some()
    }
    /// An empty string forgets the saved WebSocket (back to the automatic choice).
    pub fn set_ws_url(&self, url: &str) -> Result<(), String> {
        let url = url.trim();
        if url.is_empty() {
            return self.store.del_setting(SETTING_WS).map_err(|e| e.to_string());
        }
        if !valid_ws_url(url) {
            return Err("La dirección debe empezar por wss:// (o ser un servidor local)".into());
        }
        self.store.set_setting(SETTING_WS, url).map_err(|e| e.to_string())
    }

    /// The saved mode. Anything unexpected means paper: live must be chosen explicitly.
    pub fn mode(&self) -> Mode {
        self.store.get_setting(SETTING_MODE).ok().flatten().and_then(|m| Mode::from_key(&m)).unwrap_or(Mode::Paper)
    }
    pub fn save_mode(&self, m: Mode) -> Result<(), String> {
        self.store.set_setting(SETTING_MODE, m.key()).map_err(|e| e.to_string())
    }

    /// On-chain balances of the unlocked wallet, cached for a few seconds.
    pub async fn balances(&self, fresh: bool) -> Result<Balances, String> {
        if !fresh {
            if let Some((t, b)) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                if t.elapsed() < Duration::from_secs(8) {
                    return Ok(b.clone());
                }
            }
        }
        let w = self.wallet.require().map_err(|e| e.to_string())?;
        let addr = w.address();
        let rpc = self.rpc();
        let lamports = rpc.balance_lamports(&addr).await.map_err(|e| e.to_string())?;
        let toks = rpc.token_accounts(&addr).await.map_err(|e| e.to_string())?;
        let b = balances_from(&addr, lamports, &toks);
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), b.clone()));
        Ok(b)
    }
    pub fn forget_cache(&self) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

pub fn valid_ws_url(u: &str) -> bool {
    u.starts_with("wss://") || u.starts_with("ws://127.0.0.1") || u.starts_with("ws://localhost")
}

impl profito_solana::Endpoints for Services {
    fn rpc(&self) -> Rpc {
        Services::rpc(self)
    }
    fn ws_url(&self) -> Option<String> {
        Services::ws_url(self)
    }
}

pub fn valid_rpc_url(u: &str) -> bool {
    u.starts_with("https://") || u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost")
}

pub fn balances_from(addr: &str, lamports: u64, toks: &[TokenAccount]) -> Balances {
    let usdc_raw: u64 = toks.iter().filter(|t| t.mint == USDC_MINT).map(|t| t.amount_raw).sum();
    let mut by_mint: HashMap<&str, f64> = HashMap::new();
    for t in toks.iter().filter(|t| t.mint != USDC_MINT && t.amount_raw > 0) {
        *by_mint.entry(t.mint.as_str()).or_default() += t.ui_amount;
    }
    let mut tokens: Vec<TokenBalance> = by_mint.into_iter().map(|(mint, amount)| TokenBalance { mint: mint.to_string(), amount }).collect();
    tokens.sort_by(|a, b| a.mint.cmp(&b.mint));
    Balances { address: addr.to_string(), sol: lamports as f64 / 1e9, sol_lamports: lamports, usdc: raw_to_usd(usdc_raw), usdc_raw, tokens }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balances_sum_usdc_and_list_other_tokens() {
        let t = |mint: &str, raw: u64, ui: f64| TokenAccount { address: "a".into(), mint: mint.into(), amount_raw: raw, decimals: 6, ui_amount: ui, program: "p".into() };
        let b = balances_from("ADDR", 2_500_000_000, &[t(USDC_MINT, 12_340_000, 12.34), t("MEME", 5_000, 0.005), t("DUST", 0, 0.0)]);
        assert_eq!((b.sol, b.usdc, b.usdc_raw), (2.5, 12.34, 12_340_000));
        assert_eq!(b.tokens.len(), 1);
        assert_eq!(b.tokens[0].mint, "MEME");
    }

    #[test]
    fn rpc_urls_must_be_https_or_local_and_mode_defaults_to_paper() {
        assert!(valid_rpc_url("https://api.mainnet-beta.solana.com"));
        assert!(valid_rpc_url("http://127.0.0.1:8899"));
        assert!(!valid_rpc_url("http://rpc.example.com"));
        assert!(!valid_rpc_url("file:///etc/passwd"));
        let store = Arc::new(Store::open_memory().unwrap());
        let wallet = WalletManager::new(Arc::new(profito_wallet::MemoryStore::default()));
        let s = Services::new(Arc::new(Config::default()), store.clone(), wallet).unwrap();
        assert_eq!(s.mode(), Mode::Paper, "live is OFF by default");
        store.set_setting(SETTING_MODE, "garbage").unwrap();
        assert_eq!(s.mode(), Mode::Paper);
        s.save_mode(Mode::Live).unwrap();
        assert_eq!(s.mode(), Mode::Live);
        assert!(s.set_rpc_url("http://evil.example").is_err());
        s.set_rpc_url("https://my.rpc.example/KEY123").unwrap();
        assert_eq!(s.rpc_host(), "my.rpc.example");
        assert!(!s.is_default_rpc());
        assert_eq!(s.ws_url().as_deref(), Some("wss://my.rpc.example/KEY123"), "with your own RPC the WebSocket follows it");
        s.set_ws_url("wss://ws.other.example/?k=1").unwrap();
        assert_eq!(s.ws_url().as_deref(), Some("wss://ws.other.example/?k=1"));
        assert!(s.set_ws_url("https://nope").is_err());
        s.set_ws_url("").unwrap();
        s.set_rpc_url("").unwrap();
        assert!(s.is_default_rpc());
        assert_eq!(s.ws_url(), None, "the free public node: polling only");
        assert!(!s.rpc_is_custom());
    }
}
