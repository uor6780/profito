//! Reads what a tracked wallet did in one transaction, from the balances the chain itself reports
//! (`meta.preBalances/postBalances` and `meta.pre/postTokenBalances` of a `jsonParsed` transaction).
//! No DEX-specific decoding: any swap (Jupiter, Pump.fun, Raydium, Meteora...) shows up as "token X went up,
//! SOL or USDC went down". Pure functions: no network, easy to test.
use serde_json::Value;
use std::collections::HashMap;

pub const WSOL: &str = "So11111111111111111111111111111111111111112";
pub const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
pub const USDT: &str = "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB";

/// SOL and the stablecoins: what a swap is PAID with, never something to follow.
pub fn is_quote_mint(m: &str) -> bool {
    m == WSOL || m == USDC || m == USDT
}

/// One coin a wallet bought in one transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct SwapBuy {
    pub mint: String,
    /// Tokens received (UI units).
    pub tokens: f64,
    /// SOL paid (network fee excluded; wrapped SOL counted).
    pub sol_spent: f64,
    /// USDC + USDT paid.
    pub stable_spent_usd: f64,
    /// The wallet held none of this coin before the transaction.
    pub first_buy: bool,
}
impl SwapBuy {
    /// Total paid in USD at the given SOL price.
    pub fn usd(&self, sol_usd: f64) -> f64 {
        self.stable_spent_usd + self.sol_spent * sol_usd
    }
}

fn raw(v: &Value) -> i128 {
    v["uiTokenAmount"]["amount"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// Net change per mint (raw units) and the decimals seen, for the entries owned by `wallet`.
fn token_deltas(meta: &Value, wallet: &str) -> (HashMap<String, i128>, HashMap<String, u8>, HashMap<String, i128>) {
    let mut delta: HashMap<String, i128> = HashMap::new();
    let mut pre_of: HashMap<String, i128> = HashMap::new();
    let mut dec: HashMap<String, u8> = HashMap::new();
    for (key, sign) in [("preTokenBalances", -1i128), ("postTokenBalances", 1i128)] {
        for e in meta[key].as_array().into_iter().flatten() {
            if e["owner"].as_str() != Some(wallet) {
                continue;
            }
            let Some(mint) = e["mint"].as_str() else { continue };
            let a = raw(e);
            *delta.entry(mint.to_string()).or_default() += sign * a;
            if sign < 0 {
                *pre_of.entry(mint.to_string()).or_default() += a;
            }
            if let Some(d) = e["uiTokenAmount"]["decimals"].as_u64() {
                dec.insert(mint.to_string(), d as u8);
            }
        }
    }
    (delta, dec, pre_of)
}

/// Every coin `wallet` ended up with more of, and what it paid for it. Empty for failed transactions, sells,
/// transfers (nothing was paid) and transactions the wallet is not part of.
pub fn parse_buys(tx: &Value, wallet: &str) -> Vec<SwapBuy> {
    let meta = &tx["meta"];
    if meta.is_null() || !meta["err"].is_null() {
        return vec![];
    }
    let keys = tx["transaction"]["message"]["accountKeys"].as_array().cloned().unwrap_or_default();
    let idx = keys.iter().position(|k| k["pubkey"].as_str().or_else(|| k.as_str()) == Some(wallet));
    let (delta, dec, pre_of) = token_deltas(meta, wallet);

    // SOL: native balance change (the fee is paid by the first account) plus any wrapped SOL the wallet held.
    let native = idx.map(|i| {
        let pre = meta["preBalances"][i].as_i64().unwrap_or(0);
        let post = meta["postBalances"][i].as_i64().unwrap_or(0);
        let fee = if i == 0 { meta["fee"].as_i64().unwrap_or(0) } else { 0 };
        (post - pre + fee) as f64 / 1e9
    });
    let wsol = delta.get(WSOL).copied().unwrap_or(0) as f64 / 1e9;
    let sol_change = native.unwrap_or(0.0) + wsol;
    let stable_change: f64 = [USDC, USDT].iter().map(|m| delta.get(*m).copied().unwrap_or(0) as f64 / 10f64.powi(dec.get(*m).copied().unwrap_or(6) as i32)).sum();
    let sol_spent = (-sol_change).max(0.0);
    let stable_spent = (-stable_change).max(0.0);
    if sol_spent < 1e-6 && stable_spent < 1e-6 {
        return vec![]; // nothing was paid: a transfer or an airdrop, not a buy
    }
    let mut out: Vec<SwapBuy> = delta
        .iter()
        .filter(|(m, d)| !is_quote_mint(m) && **d > 0)
        .map(|(m, d)| SwapBuy {
            mint: m.clone(),
            tokens: *d as f64 / 10f64.powi(dec.get(m).copied().unwrap_or(0) as i32),
            sol_spent,
            stable_spent_usd: stable_spent,
            first_buy: pre_of.get(m).copied().unwrap_or(0) == 0,
        })
        .collect();
    out.sort_by(|a, b| a.mint.cmp(&b.mint));
    out
}

#[cfg(test)]
pub(crate) mod fixtures {
    use serde_json::{json, Value};

    pub const WALLET: &str = "5B79fMkcFeRTiwm7ehsZsFiKsC7m7n1Bgv9yLxPp9q2X";
    pub const MEME: &str = "MeMe1111111111111111111111111111111111111111";

    fn tb(idx: u64, mint: &str, owner: &str, amount: &str, dec: u8) -> Value {
        json!({"accountIndex": idx, "mint": mint, "owner": owner, "uiTokenAmount": {"amount": amount, "decimals": dec}})
    }
    /// The wallet pays `sol` SOL (plus a 5000-lamport fee) and receives `tokens` raw units of MEME.
    pub fn sol_buy(sol: f64, tokens: &str, held_before: &str) -> Value {
        let lam = (sol * 1e9) as i64;
        json!({"slot": 1, "blockTime": 1_700_000_000,
          "meta": {"err": null, "fee": 5000,
            "preBalances": [10_000_000_000i64, 0], "postBalances": [10_000_000_000i64 - lam - 5000, 0],
            "preTokenBalances": if held_before == "0" { json!([]) } else { json!([tb(1, MEME, WALLET, held_before, 6)]) },
            "postTokenBalances": [tb(1, MEME, WALLET, tokens, 6)]},
          "transaction": {"message": {"accountKeys": [{"pubkey": WALLET, "signer": true}, {"pubkey": "Ata1", "signer": false}]}}})
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use serde_json::json;

    #[test]
    fn a_sol_swap_into_a_memecoin_is_a_buy_with_its_size() {
        let b = parse_buys(&sol_buy(5.0, "123456789000", "0"), WALLET);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].mint, MEME);
        assert!((b[0].sol_spent - 5.0).abs() < 1e-9, "the 5000 lamport fee is not counted: {}", b[0].sol_spent);
        assert!((b[0].tokens - 123456.789).abs() < 1e-6);
        assert!(b[0].first_buy);
        assert!((b[0].usd(150.0) - 750.0).abs() < 1e-6);
        // adding to a position is still a buy but not a first one
        assert!(!parse_buys(&sol_buy(1.0, "300", "100"), WALLET)[0].first_buy);
    }

    #[test]
    fn usdc_buys_count_and_wrapped_sol_is_not_counted_twice() {
        let tx = json!({"meta": {"err": null, "fee": 5000, "preBalances": [1_000_000_000i64], "postBalances": [999_995_000i64],
            "preTokenBalances": [{"accountIndex": 1, "mint": USDC, "owner": WALLET, "uiTokenAmount": {"amount": "800000000", "decimals": 6}}],
            "postTokenBalances": [{"accountIndex": 1, "mint": USDC, "owner": WALLET, "uiTokenAmount": {"amount": "300000000", "decimals": 6}},
                                  {"accountIndex": 2, "mint": MEME, "owner": WALLET, "uiTokenAmount": {"amount": "5000", "decimals": 0}}]},
            "transaction": {"message": {"accountKeys": [{"pubkey": WALLET}]}}});
        let b = parse_buys(&tx, WALLET);
        assert_eq!((b.len(), b[0].stable_spent_usd, b[0].sol_spent), (1, 500.0, 0.0));
        // wSOL account closed in the same transaction: 2 SOL wrapped before, unwrapped back, 1 SOL really spent
        let tx = json!({"meta": {"err": null, "fee": 0, "preBalances": [5_000_000_000i64], "postBalances": [6_000_000_000i64],
            "preTokenBalances": [{"accountIndex": 1, "mint": WSOL, "owner": WALLET, "uiTokenAmount": {"amount": "2000000000", "decimals": 9}}],
            "postTokenBalances": [{"accountIndex": 2, "mint": MEME, "owner": WALLET, "uiTokenAmount": {"amount": "7", "decimals": 0}}]},
            "transaction": {"message": {"accountKeys": [{"pubkey": WALLET}]}}});
        let b = parse_buys(&tx, WALLET);
        assert!((b[0].sol_spent - 1.0).abs() < 1e-9, "{}", b[0].sol_spent);
    }

    #[test]
    fn sells_transfers_failures_and_strangers_are_not_buys() {
        // a sell: the coin goes down, SOL goes up
        let sell = json!({"meta": {"err": null, "fee": 5000, "preBalances": [1_000_000_000i64], "postBalances": [3_000_000_000i64],
            "preTokenBalances": [{"accountIndex": 1, "mint": MEME, "owner": WALLET, "uiTokenAmount": {"amount": "900", "decimals": 6}}], "postTokenBalances": []},
            "transaction": {"message": {"accountKeys": [{"pubkey": WALLET}]}}});
        assert!(parse_buys(&sell, WALLET).is_empty());
        // received tokens but paid nothing (airdrop / transfer in)
        let gift = json!({"meta": {"err": null, "fee": 0, "preBalances": [1_000_000_000i64], "postBalances": [1_000_000_000i64], "preTokenBalances": [],
            "postTokenBalances": [{"accountIndex": 1, "mint": MEME, "owner": WALLET, "uiTokenAmount": {"amount": "9", "decimals": 0}}]},
            "transaction": {"message": {"accountKeys": [{"pubkey": WALLET}]}}});
        assert!(parse_buys(&gift, WALLET).is_empty());
        // failed transaction
        let mut failed = sol_buy(5.0, "10", "0");
        failed["meta"]["err"] = json!({"InstructionError": [0, "Custom"]});
        assert!(parse_buys(&failed, WALLET).is_empty());
        // somebody else's tokens
        assert!(parse_buys(&sol_buy(5.0, "10", "0"), "SomeoneElse1111111111111111111111111111111").is_empty());
        // paying with SOL for SOL-side tokens only (a pure wrap) is not a buy
        let wrap = json!({"meta": {"err": null, "fee": 5000, "preBalances": [2_000_000_000i64], "postBalances": [999_995_000i64], "preTokenBalances": [],
            "postTokenBalances": [{"accountIndex": 1, "mint": WSOL, "owner": WALLET, "uiTokenAmount": {"amount": "1000000000", "decimals": 9}}]},
            "transaction": {"message": {"accountKeys": [{"pubkey": WALLET}]}}});
        assert!(parse_buys(&wrap, WALLET).is_empty());
    }
}
