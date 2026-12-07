//! DexScreener public API client. Docs: https://docs.dexscreener.com/api/reference
//! No key needed. Limits: 300 req/min on pair lookups, 60 req/min on profile/boost lists.
//! Prices refresh server-side every few seconds, so this is "near real time", not tick-by-tick:
//! fine for paper mode, replaced by a streaming source (Helius WebSocket) for live trading.
use crate::GENERIC_LOGO;
use async_trait::async_trait;
use profito_core::{now_ms, Coin, Error, MarketData, Quote, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

pub struct DexScreener {
    http: reqwest::Client,
    base: String,
}

impl DexScreener {
    pub fn new(base_url: &str) -> Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(8)).user_agent("profito/0.1 (paper mode)").build().map_err(|e| Error::Market(e.to_string()))?;
        Ok(Self { http, base: base_url.trim_end_matches('/').to_string() })
    }
    async fn get(&self, path: &str) -> Result<Value> {
        let r = self.http.get(format!("{}{}", self.base, path)).send().await.map_err(|e| Error::Market(e.without_url().to_string()))?;
        if !r.status().is_success() {
            return Err(Error::Market(format!("HTTP {}", r.status().as_u16())));
        }
        r.json().await.map_err(|e| Error::Market(e.without_url().to_string()))
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0)
}

/// Turns a `/tokens/v1/solana/{mints}` response into quotes, keeping the deepest pool per token.
pub fn parse_pairs(v: &Value, now: u64) -> Vec<Quote> {
    let mut best: HashMap<String, (f64, Quote)> = HashMap::new();
    for p in v.as_array().into_iter().flatten() {
        let mint = p["baseToken"]["address"].as_str().unwrap_or("");
        let price = num(&p["priceUsd"]);
        if mint.is_empty() || price <= 0.0 {
            continue;
        }
        let liq = num(&p["liquidity"]["usd"]);
        let mcap = if p["marketCap"].is_null() { num(&p["fdv"]) } else { num(&p["marketCap"]) };
        let logo = p["info"]["imageUrl"].as_str().filter(|s| s.starts_with("https://")).unwrap_or(GENERIC_LOGO).to_string();
        let symbol = p["baseToken"]["symbol"].as_str().unwrap_or("?").chars().take(12).collect::<String>();
        let q = Quote {
            coin: Coin { mint: mint.into(), symbol, name: p["baseToken"]["name"].as_str().unwrap_or("").chars().take(40).collect(), logo },
            price_usd: price,
            liquidity_usd: liq,
            mcap_usd: mcap,
            volume_5m_usd: num(&p["volume"]["m5"]),
            change_5m_pct: num(&p["priceChange"]["m5"]),
            change_1h_pct: num(&p["priceChange"]["h1"]),
            buys_5m: num(&p["txns"]["m5"]["buys"]) as u32,
            sells_5m: num(&p["txns"]["m5"]["sells"]) as u32,
            age_secs: p["pairCreatedAt"].as_u64().map(|c| now.saturating_sub(c) / 1000),
            ts_ms: now,
        };
        match best.get(mint) {
            Some((l, _)) if *l >= liq => {}
            _ => {
                best.insert(mint.to_string(), (liq, q));
            }
        }
    }
    best.into_values().map(|(_, q)| q).collect()
}

/// Solana token addresses from a boosts/profiles list, in order, de-duplicated.
pub fn solana_mints(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in v.as_array().into_iter().flatten() {
        if t["chainId"] == "solana" {
            if let Some(a) = t["tokenAddress"].as_str() {
                if !out.iter().any(|x| x == a) {
                    out.push(a.to_string());
                }
            }
        }
    }
    out
}

#[async_trait]
impl MarketData for DexScreener {
    fn name(&self) -> &str {
        "DexScreener"
    }

    async fn quotes(&self, mints: &[String]) -> Result<Vec<Quote>> {
        let mut out = vec![];
        for chunk in mints.chunks(30) {
            let v = self.get(&format!("/tokens/v1/solana/{}", chunk.join(","))).await?;
            out.extend(parse_pairs(&v, now_ms()));
        }
        Ok(out)
    }

    async fn discover(&self, limit: usize) -> Result<Vec<Quote>> {
        let mut mints = vec![];
        for path in ["/token-boosts/latest/v1", "/token-profiles/latest/v1", "/token-boosts/top/v1"] {
            if let Ok(v) = self.get(path).await {
                for m in solana_mints(&v) {
                    if !mints.contains(&m) {
                        mints.push(m);
                    }
                }
            }
        }
        if mints.is_empty() {
            return Err(Error::Market("no tokens listed".into()));
        }
        mints.truncate(60);
        let mut q = self.quotes(&mints).await?;
        q.retain(|q| q.liquidity_usd > 0.0);
        q.truncate(limit.max(1));
        Ok(q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_a_real_shaped_response_and_keeps_deepest_pool() {
        let v = json!([
            {"baseToken": {"address": "MINT1", "symbol": "LAURA", "name": "Forever Laura"}, "priceUsd": "0.007137",
             "txns": {"m5": {"buys": 1436, "sells": 719}}, "volume": {"m5": 83157.7}, "priceChange": {"m5": 14.42, "h1": 94.5},
             "liquidity": {"usd": 187345.9}, "marketCap": 7136827, "pairCreatedAt": 1_000_000, "info": {"imageUrl": "https://cdn.dexscreener.com/x.png"}},
            {"baseToken": {"address": "MINT1", "symbol": "LAURA", "name": "Forever Laura"}, "priceUsd": "0.0071", "liquidity": {"usd": 500.0}},
            {"baseToken": {"address": "MINT2", "symbol": "NOPRICE"}, "priceUsd": null}
        ]);
        let q = parse_pairs(&v, 1_000_000 + 3_600_000);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].coin.symbol, "LAURA");
        assert_eq!(q[0].liquidity_usd, 187345.9);
        assert_eq!(q[0].age_secs, Some(3600));
        assert_eq!(q[0].buys_5m, 1436);
        assert!(q[0].coin.logo.starts_with("https://"));
    }

    #[test]
    fn untrusted_logo_urls_fall_back_to_the_generic_one() {
        let v = json!([{"baseToken": {"address": "M", "symbol": "X"}, "priceUsd": "1", "liquidity": {"usd": 1}, "info": {"imageUrl": "javascript:alert(1)"}}]);
        assert_eq!(parse_pairs(&v, 0)[0].coin.logo, GENERIC_LOGO);
    }

    #[test]
    fn extracts_only_solana_mints_once() {
        let v = json!([{"chainId": "solana", "tokenAddress": "A"}, {"chainId": "base", "tokenAddress": "B"}, {"chainId": "solana", "tokenAddress": "A"}, {"chainId": "solana", "tokenAddress": "C"}]);
        assert_eq!(solana_mints(&v), vec!["A", "C"]);
    }
}
