//! Minimal Solana JSON-RPC client (only what Profito needs). The URL may contain an API key, so it is never
//! put in an error message or a log line.
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, thiserror::Error)]
pub enum RpcError {
    #[error("network: {0}")]
    Http(String),
    #[error("rpc error {code}: {message}")]
    Rpc { code: i64, message: String },
    #[error("unexpected response: {0}")]
    Bad(String),
}
pub type Result<T> = std::result::Result<T, RpcError>;

#[derive(Debug, Clone, PartialEq)]
pub struct TokenAccount {
    pub address: String,
    pub mint: String,
    pub amount_raw: u64,
    pub decimals: u8,
    pub ui_amount: f64,
    pub program: String,
}

#[derive(Debug, Clone)]
pub struct SimResult {
    pub err: Option<Value>,
    pub logs: Vec<String>,
    pub units: u64,
    /// One entry per requested account: the post-simulation token amount (raw), or None if the account does not exist / is not a token account.
    pub token_amounts: Vec<Option<u64>>,
    /// One entry per requested account: its post-simulation lamports.
    pub lamports: Vec<Option<u64>>,
}

#[derive(Debug, Clone)]
pub struct SigStatus {
    /// "processed" | "confirmed" | "finalized"
    pub confirmation: String,
    pub err: Option<Value>,
}
impl SigStatus {
    pub fn is_confirmed(&self) -> bool {
        self.confirmation == "confirmed" || self.confirmation == "finalized"
    }
}

#[derive(Clone)]
pub struct Rpc {
    http: reqwest::Client,
    url: String,
    /// Every request sent through this client (or its clones), for the usage meter.
    calls: Arc<AtomicU64>,
    /// First pause between retries of a read (doubles each time). Shortened in tests.
    retry_base: Duration,
}

impl RpcError {
    /// Worth trying again after a pause: rate limit, overloaded node, network blip.
    pub fn is_transient(&self) -> bool {
        match self {
            RpcError::Http(m) => m.contains("429") || m.contains("HTTP 5") || m.contains("timed out") || m.contains("timeout") || m.contains("connect") || m.contains("error sending request") || m.contains("rate"),
            RpcError::Rpc { code, message } => *code == 429 || *code == -32005 || *code == -32009 || message.to_ascii_lowercase().contains("too many") || message.to_ascii_lowercase().contains("rate limit"),
            RpcError::Bad(_) => false,
        }
    }
}

/// One entry of `getSignaturesForAddress`.
#[derive(Debug, Clone, PartialEq)]
pub struct SigInfo {
    pub signature: String,
    pub failed: bool,
    pub block_time: Option<i64>,
}

pub const TOKEN_PROGRAMS: [&str; 2] = ["TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA", "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"];

impl Rpc {
    pub fn new(url: &str) -> Result<Rpc> {
        Self::with_counter(url, Arc::new(AtomicU64::new(0)))
    }
    /// Shares a call counter between several clients (the app swaps the client when you change the endpoint).
    pub fn with_counter(url: &str, calls: Arc<AtomicU64>) -> Result<Rpc> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(15)).user_agent("profito/0.3").build().map_err(|e| RpcError::Http(e.without_url().to_string()))?;
        Ok(Rpc { http, url: url.to_string(), calls, retry_base: Duration::from_millis(500) })
    }
    pub fn with_retry_base(mut self, d: Duration) -> Rpc {
        self.retry_base = d;
        self
    }
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::Relaxed)
    }
    /// Is this the free public endpoint (rate limited) rather than the user's own?
    pub fn is_public(&self) -> bool {
        self.host() == "api.mainnet-beta.solana.com"
    }
    /// The matching WebSocket URL for a provider that serves both on one address (Helius, QuickNode, Alchemy...).
    pub fn ws_url(&self) -> String {
        if let Some(rest) = self.url.strip_prefix("https://") { format!("wss://{rest}") } else if let Some(rest) = self.url.strip_prefix("http://") { format!("ws://{rest}") } else { self.url.clone() }
    }
    /// Host only, safe to show (the path or query may hold a key).
    pub fn host(&self) -> String {
        self.url.split("://").nth(1).unwrap_or("").split(['/', '?']).next().unwrap_or("").to_string()
    }

    /// Read-only calls: waits and tries again (0.5 s, 1 s, 2 s, 4 s) when the free public node says "slow down".
    async fn call_retry(&self, method: &str, params: Value) -> Result<Value> {
        let mut wait = self.retry_base;
        for attempt in 0..5 {
            match self.call(method, params.clone()).await {
                Err(e) if e.is_transient() && attempt < 4 => {
                    tracing::debug!("rpc {method}: transient error, retrying in {wait:?}");
                    tokio::time::sleep(wait).await;
                    wait *= 2;
                }
                r => return r,
            }
        }
        Err(RpcError::Http("gave up after retries".into()))
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let r = self.http.post(&self.url).json(&body).send().await.map_err(|e| RpcError::Http(e.without_url().to_string()))?;
        let status = r.status();
        let v: Value = r.json().await.map_err(|e| if status.is_success() { RpcError::Bad(e.without_url().to_string()) } else { RpcError::Http(format!("HTTP {}", status.as_u16())) })?;
        if let Some(e) = v.get("error") {
            return Err(RpcError::Rpc { code: e["code"].as_i64().unwrap_or(0), message: e["message"].as_str().unwrap_or("").chars().take(300).collect() });
        }
        if !status.is_success() {
            return Err(RpcError::Http(format!("HTTP {}", status.as_u16())));
        }
        Ok(v["result"].clone())
    }

    pub async fn balance_lamports(&self, addr: &str) -> Result<u64> {
        let v = self.call("getBalance", json!([addr, {"commitment": "confirmed"}])).await?;
        v["value"].as_u64().ok_or_else(|| RpcError::Bad("getBalance".into()))
    }

    /// Every token account of `owner` (Token and Token-2022), amounts as the chain reports them.
    pub async fn token_accounts(&self, owner: &str) -> Result<Vec<TokenAccount>> {
        let mut out = vec![];
        for prog in TOKEN_PROGRAMS {
            let v = self.call("getTokenAccountsByOwner", json!([owner, {"programId": prog}, {"encoding": "jsonParsed", "commitment": "confirmed"}])).await?;
            out.extend(parse_token_accounts(&v, prog));
        }
        Ok(out)
    }
    /// Balance of one mint: the sum over the owner's accounts for that mint (normally one).
    pub async fn token_balance(&self, owner: &str, mint: &str) -> Result<Option<TokenAccount>> {
        let mut best: Option<TokenAccount> = None;
        for prog in TOKEN_PROGRAMS {
            let v = self.call("getTokenAccountsByOwner", json!([owner, {"mint": mint}, {"encoding": "jsonParsed", "commitment": "confirmed"}])).await;
            // an owner may have no account under one of the programs: that is an empty list, not an error
            let v = match v {
                Ok(v) => v,
                Err(RpcError::Rpc { .. }) => continue,
                Err(e) => return Err(e),
            };
            for a in parse_token_accounts(&v, prog) {
                if best.as_ref().is_none_or(|b| a.amount_raw > b.amount_raw) {
                    best = Some(a);
                }
            }
        }
        Ok(best)
    }
    /// (owner program, decimals) of a mint account.
    pub async fn mint_info(&self, mint: &str) -> Result<(String, u8)> {
        let v = self.call("getAccountInfo", json!([mint, {"encoding": "jsonParsed", "commitment": "confirmed"}])).await?;
        let val = &v["value"];
        if val.is_null() {
            return Err(RpcError::Bad("mint account not found".into()));
        }
        let owner = val["owner"].as_str().ok_or_else(|| RpcError::Bad("mint owner".into()))?.to_string();
        let dec = val["data"]["parsed"]["info"]["decimals"].as_u64().ok_or_else(|| RpcError::Bad("mint decimals".into()))? as u8;
        Ok((owner, dec))
    }
    /// The program that owns an account (`None` = the account does not exist).
    pub async fn account_owner(&self, addr: &str) -> Result<Option<String>> {
        let v = self.call("getAccountInfo", json!([addr, {"encoding": "base64", "commitment": "confirmed", "dataSlice": {"offset": 0, "length": 0}}])).await?;
        Ok(v["value"]["owner"].as_str().map(String::from))
    }
    /// True if the account exists on chain.
    pub async fn account_exists(&self, addr: &str) -> Result<bool> {
        let v = self.call("getAccountInfo", json!([addr, {"encoding": "base64", "commitment": "confirmed", "dataSlice": {"offset": 0, "length": 0}}])).await?;
        Ok(!v["value"].is_null())
    }

    // ───────── read-only calls for wallet tracking and the anti-rug checks (M3) ─────────

    /// Newest first. `until` stops at a signature already seen.
    pub async fn signatures_for_address(&self, addr: &str, until: Option<&str>, limit: usize) -> Result<Vec<SigInfo>> {
        let mut cfg = json!({"limit": limit, "commitment": "confirmed"});
        if let Some(u) = until {
            cfg["until"] = json!(u);
        }
        let v = self.call_retry("getSignaturesForAddress", json!([addr, cfg])).await?;
        Ok(v.as_array().into_iter().flatten().filter_map(|e| Some(SigInfo { signature: e["signature"].as_str()?.to_string(), failed: !e["err"].is_null(), block_time: e["blockTime"].as_i64() })).collect())
    }
    /// The parsed transaction (`None` = not found yet).
    pub async fn transaction(&self, sig: &str) -> Result<Option<Value>> {
        let v = self.call_retry("getTransaction", json!([sig, {"encoding": "jsonParsed", "maxSupportedTransactionVersion": 0, "commitment": "confirmed"}])).await?;
        Ok(if v.is_null() { None } else { Some(v) })
    }
    /// `value` of `getAccountInfo` with parsed data (null = no such account).
    pub async fn account_parsed(&self, addr: &str) -> Result<Value> {
        let v = self.call_retry("getAccountInfo", json!([addr, {"encoding": "jsonParsed", "commitment": "confirmed"}])).await?;
        Ok(v["value"].clone())
    }
    /// `getMultipleAccounts`, in the order asked (null for missing accounts). Max 100 per call.
    pub async fn multiple_accounts(&self, addrs: &[String], parsed: bool) -> Result<Vec<Value>> {
        let cfg = if parsed { json!({"encoding": "jsonParsed", "commitment": "confirmed"}) } else { json!({"encoding": "base64", "commitment": "confirmed", "dataSlice": {"offset": 0, "length": 0}}) };
        let v = self.call_retry("getMultipleAccounts", json!([addrs, cfg])).await?;
        Ok(v["value"].as_array().cloned().unwrap_or_default())
    }
    /// The 20 biggest token accounts of a mint: (token account, raw amount).
    pub async fn largest_token_accounts(&self, mint: &str) -> Result<Vec<(String, u128)>> {
        let v = self.call_retry("getTokenLargestAccounts", json!([mint, {"commitment": "confirmed"}])).await?;
        Ok(v["value"].as_array().into_iter().flatten().filter_map(|a| Some((a["address"].as_str()?.to_string(), a["amount"].as_str()?.parse().ok()?))).collect())
    }

    pub async fn latest_blockhash(&self) -> Result<([u8; 32], u64)> {
        let v = self.call("getLatestBlockhash", json!([{"commitment": "confirmed"}])).await?;
        let h = v["value"]["blockhash"].as_str().ok_or_else(|| RpcError::Bad("blockhash".into()))?;
        let bytes: [u8; 32] = decode_b58_32(h)?;
        Ok((bytes, v["value"]["lastValidBlockHeight"].as_u64().unwrap_or(0)))
    }
    pub async fn block_height(&self) -> Result<u64> {
        let v = self.call("getBlockHeight", json!([{"commitment": "confirmed"}])).await?;
        v.as_u64().ok_or_else(|| RpcError::Bad("getBlockHeight".into()))
    }

    /// Sends a signed transaction (already base64). Runs the node's own preflight simulation.
    pub async fn send(&self, tx: &[u8]) -> Result<String> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(tx);
        let v = self.call("sendTransaction", json!([b64, {"encoding": "base64", "skipPreflight": false, "preflightCommitment": "confirmed", "maxRetries": 0}])).await?;
        v.as_str().map(String::from).ok_or_else(|| RpcError::Bad("sendTransaction".into()))
    }

    /// Simulates without sending, without checking signatures, and reports the post-state of `accounts`.
    pub async fn simulate(&self, tx: &[u8], accounts: &[String]) -> Result<SimResult> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(tx);
        let mut cfg = json!({"encoding": "base64", "sigVerify": false, "replaceRecentBlockhash": true, "commitment": "confirmed"});
        if !accounts.is_empty() {
            cfg["accounts"] = json!({"encoding": "jsonParsed", "addresses": accounts});
        }
        let v = self.call("simulateTransaction", json!([b64, cfg])).await?;
        Ok(parse_simulation(&v["value"], accounts.len()))
    }

    pub async fn signature_status(&self, sig: &str) -> Result<Option<SigStatus>> {
        let v = self.call("getSignatureStatuses", json!([[sig], {"searchTransactionHistory": true}])).await?;
        let s = &v["value"][0];
        if s.is_null() {
            return Ok(None);
        }
        Ok(Some(SigStatus { confirmation: s["confirmationStatus"].as_str().unwrap_or("processed").to_string(), err: if s["err"].is_null() { None } else { Some(s["err"].clone()) } }))
    }

    /// Devnet / local validator only (mainnet refuses it).
    pub async fn airdrop(&self, addr: &str, lamports: u64) -> Result<String> {
        let v = self.call("requestAirdrop", json!([addr, lamports])).await?;
        v.as_str().map(String::from).ok_or_else(|| RpcError::Bad("requestAirdrop".into()))
    }
}

fn decode_b58_32(s: &str) -> Result<[u8; 32]> {
    // Tiny base58 decoder to avoid another dependency here.
    const A: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let mut bytes: Vec<u8> = vec![0];
    for c in s.bytes() {
        let mut carry = A.iter().position(|a| *a == c).ok_or_else(|| RpcError::Bad("blockhash is not base58".into()))? as u32;
        for b in bytes.iter_mut() {
            carry += *b as u32 * 58;
            *b = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    for c in s.bytes() {
        if c == b'1' { bytes.push(0) } else { break }
    }
    bytes.reverse();
    // strip the leading zero we started with when the number has fewer bytes
    while bytes.len() > 32 && bytes[0] == 0 {
        bytes.remove(0);
    }
    while bytes.len() < 32 {
        bytes.insert(0, 0);
    }
    bytes.try_into().map_err(|_| RpcError::Bad("blockhash length".into()))
}

pub fn parse_token_accounts(v: &Value, program: &str) -> Vec<TokenAccount> {
    v["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let info = &a["account"]["data"]["parsed"]["info"];
            let ta = &info["tokenAmount"];
            Some(TokenAccount {
                address: a["pubkey"].as_str()?.to_string(),
                mint: info["mint"].as_str()?.to_string(),
                amount_raw: ta["amount"].as_str()?.parse().ok()?,
                decimals: ta["decimals"].as_u64()? as u8,
                ui_amount: ta["uiAmount"].as_f64().unwrap_or(0.0),
                program: program.to_string(),
            })
        })
        .collect()
}

pub fn parse_simulation(v: &Value, n_accounts: usize) -> SimResult {
    let accounts = v["accounts"].as_array().cloned().unwrap_or_default();
    let token_amounts = (0..n_accounts)
        .map(|i| accounts.get(i).and_then(|a| a["data"]["parsed"]["info"]["tokenAmount"]["amount"].as_str()).and_then(|s| s.parse().ok()))
        .collect();
    let lamports = (0..n_accounts).map(|i| accounts.get(i).and_then(|a| a["lamports"].as_u64())).collect();
    SimResult {
        lamports,
        err: if v["err"].is_null() { None } else { Some(v["err"].clone()) },
        logs: v["logs"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(String::from)).collect(),
        units: v["unitsConsumed"].as_u64().unwrap_or(0),
        token_amounts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_token_accounts_and_simulations() {
        let v = json!({"value": [{"pubkey": "ACC1", "account": {"data": {"parsed": {"info": {"mint": "MINT1", "tokenAmount": {"amount": "1500000", "decimals": 6, "uiAmount": 1.5}}}}}}, {"pubkey": "bad"}]});
        let a = parse_token_accounts(&v, "Prog");
        assert_eq!(a, vec![TokenAccount { address: "ACC1".into(), mint: "MINT1".into(), amount_raw: 1_500_000, decimals: 6, ui_amount: 1.5, program: "Prog".into() }]);
        let sim = json!({"err": null, "logs": ["a", "b"], "unitsConsumed": 4000, "accounts": [{"lamports": 7, "data": {"parsed": {"info": {"tokenAmount": {"amount": "42"}}}}}, null]});
        let r = parse_simulation(&sim, 3);
        assert!(r.err.is_none());
        assert_eq!(r.token_amounts, vec![Some(42), None, None]);
        assert_eq!(r.lamports, vec![Some(7), None, None]);
        assert_eq!(r.units, 4000);
        let failed = parse_simulation(&json!({"err": {"InstructionError": [2, {"Custom": 1}]}}), 0);
        assert!(failed.err.is_some());
    }

    #[test]
    fn base58_blockhash_decodes_to_32_bytes() {
        // 32 zero bytes are 32 "1"s
        assert_eq!(decode_b58_32(&"1".repeat(32)).unwrap(), [0u8; 32]);
        let h = decode_b58_32("4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi").unwrap();
        assert_eq!(h.len(), 32);
        assert!(decode_b58_32("0OIl").is_err());
    }

    #[test]
    fn the_host_never_includes_a_key() {
        let r = Rpc::new("https://mainnet.helius-rpc.com/?api-key=SECRET").unwrap();
        assert_eq!(r.host(), "mainnet.helius-rpc.com");
        let r = Rpc::new("https://example.quiknode.pro/SECRETTOKEN/").unwrap();
        assert_eq!(r.host(), "example.quiknode.pro");
    }
}
