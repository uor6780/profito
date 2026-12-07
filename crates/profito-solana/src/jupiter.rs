//! Jupiter swap API (quote + swap). Jupiter only BUILDS the transaction; it is checked by the wallet guard and by a
//! simulation before we sign, and signed locally. Docs: https://dev.jup.ag/docs/swap-api
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, thiserror::Error)]
pub enum JupError {
    #[error("jupiter: {0}")]
    Http(String),
    #[error("jupiter: no route ({0})")]
    NoRoute(String),
    #[error("jupiter: unexpected response ({0})")]
    Bad(String),
}
pub type Result<T> = std::result::Result<T, JupError>;

#[derive(Debug, Clone)]
pub struct JupQuote {
    /// The full response, sent back as-is to /swap.
    pub raw: Value,
    pub input_mint: String,
    pub output_mint: String,
    pub in_amount: u64,
    pub out_amount: u64,
    /// The least we accept to receive (out_amount minus slippage).
    pub min_out: u64,
    /// Fraction (0.01 = 1 %).
    pub price_impact: f64,
    pub slippage_bps: u32,
}

#[derive(Debug, Clone)]
pub struct Priority {
    pub level: String,
    pub max_lamports: u64,
}

#[derive(Debug, Clone)]
pub struct SwapBuilt {
    pub tx: Vec<u8>,
    pub last_valid_block_height: u64,
    pub priority_fee_lamports: u64,
}

#[derive(Clone)]
pub struct Jupiter {
    http: reqwest::Client,
    base: String,
}

fn n(v: &Value) -> Option<u64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())
}

impl Jupiter {
    pub fn new(base_url: &str) -> Result<Jupiter> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(12)).user_agent("profito/0.2").build().map_err(|e| JupError::Http(e.without_url().to_string()))?;
        Ok(Jupiter { http, base: base_url.trim_end_matches('/').to_string() })
    }

    pub async fn quote(&self, input: &str, output: &str, amount: u64, slippage_bps: u32) -> Result<JupQuote> {
        let url = format!("{}/quote", self.base);
        let r = self
            .http
            .get(&url)
            .query(&[("inputMint", input), ("outputMint", output), ("amount", &amount.to_string()), ("slippageBps", &slippage_bps.to_string()), ("restrictIntermediateTokens", "true")])
            .send()
            .await
            .map_err(|e| JupError::Http(e.without_url().to_string()))?;
        let status = r.status();
        let v: Value = r.json().await.map_err(|e| JupError::Http(e.without_url().to_string()))?;
        if !status.is_success() {
            let msg = v["error"].as_str().unwrap_or("").chars().take(120).collect::<String>();
            return if status.as_u16() == 400 || status.as_u16() == 404 { Err(JupError::NoRoute(msg)) } else { Err(JupError::Http(format!("HTTP {} {msg}", status.as_u16()))) };
        }
        parse_quote(v)
    }

    pub async fn swap(&self, q: &JupQuote, user: &str, pr: &Priority) -> Result<SwapBuilt> {
        let body = json!({
            "quoteResponse": q.raw,
            "userPublicKey": user,
            "wrapAndUnwrapSol": true,
            "dynamicComputeUnitLimit": true,
            "prioritizationFeeLamports": {"priorityLevelWithMaxLamports": {"maxLamports": pr.max_lamports, "priorityLevel": pr.level}},
        });
        let r = self.http.post(format!("{}/swap", self.base)).json(&body).send().await.map_err(|e| JupError::Http(e.without_url().to_string()))?;
        let status = r.status();
        let v: Value = r.json().await.map_err(|e| JupError::Http(e.without_url().to_string()))?;
        if !status.is_success() {
            return Err(JupError::Http(format!("swap HTTP {} {}", status.as_u16(), v["error"].as_str().unwrap_or("").chars().take(120).collect::<String>())));
        }
        parse_swap(&v)
    }
}

pub fn parse_quote(v: Value) -> Result<JupQuote> {
    let bad = |what: &str| JupError::Bad(what.to_string());
    Ok(JupQuote {
        input_mint: v["inputMint"].as_str().ok_or_else(|| bad("inputMint"))?.to_string(),
        output_mint: v["outputMint"].as_str().ok_or_else(|| bad("outputMint"))?.to_string(),
        in_amount: n(&v["inAmount"]).ok_or_else(|| bad("inAmount"))?,
        out_amount: n(&v["outAmount"]).ok_or_else(|| bad("outAmount"))?,
        min_out: n(&v["otherAmountThreshold"]).ok_or_else(|| bad("otherAmountThreshold"))?,
        price_impact: v["priceImpactPct"].as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v["priceImpactPct"].as_f64()).unwrap_or(0.0).abs(),
        slippage_bps: v["slippageBps"].as_u64().unwrap_or(0) as u32,
        raw: v,
    })
}

pub fn parse_swap(v: &Value) -> Result<SwapBuilt> {
    use base64::Engine;
    let b64 = v["swapTransaction"].as_str().ok_or_else(|| JupError::Bad("swapTransaction".into()))?;
    let tx = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| JupError::Bad("swapTransaction is not base64".into()))?;
    Ok(SwapBuilt { tx, last_valid_block_height: v["lastValidBlockHeight"].as_u64().unwrap_or(0), priority_fee_lamports: n(&v["prioritizationFeeLamports"]).unwrap_or(0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_real_quote_shape() {
        let v = json!({"inputMint": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", "inAmount": "1000000", "outputMint": "So11111111111111111111111111111111111111112", "outAmount": "16420736", "otherAmountThreshold": "16338633", "swapMode": "ExactIn", "slippageBps": 50, "priceImpactPct": "0.0123", "routePlan": []});
        let q = parse_quote(v).unwrap();
        assert_eq!((q.in_amount, q.out_amount, q.min_out, q.slippage_bps), (1_000_000, 16_420_736, 16_338_633, 50));
        assert!((q.price_impact - 0.0123).abs() < 1e-12);
        assert!(parse_quote(json!({"inputMint": "a"})).is_err());
    }

    #[test]
    fn parses_a_swap_response() {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3]);
        let s = parse_swap(&json!({"swapTransaction": b64, "lastValidBlockHeight": 123, "prioritizationFeeLamports": 5000})).unwrap();
        assert_eq!((s.tx, s.last_valid_block_height, s.priority_fee_lamports), (vec![1, 2, 3], 123, 5000));
        assert!(parse_swap(&json!({})).is_err());
    }
}
