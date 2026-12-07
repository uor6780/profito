//! Jupiter swap API (quote + swap) on the free `api.jup.ag/swap/v1` gateway (keyless, or a free key). Jupiter only BUILDS the transaction; it is checked by the wallet guard and by a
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

/// The current free Jupiter gateway. `lite-api.jup.ag` is being retired; only the host changes, the paths stay.
pub const DEFAULT_BASE: &str = "https://api.jup.ag/swap/v1";
/// Free limits (docs.jup.ag rate limits): keyless 0.5 request/s, free key 1 request/s. We stay below both.
const SPACING_KEYLESS: Duration = Duration::from_millis(2100);
const SPACING_WITH_KEY: Duration = Duration::from_millis(1100);
/// An identical quote asked again within this time is answered from memory (retries, double clicks).
const QUOTE_TTL: Duration = Duration::from_secs(2);

/// Old configs may still point at the retiring host.
pub fn migrate_base(url: &str) -> String {
    url.trim_end_matches('/').replace("lite-api.jup.ag", "api.jup.ag")
}

/// Query of a quote request. NEVER contains a platform / integrator fee: Profito charges nothing and the user must not
/// pay anyone's commission through us.
pub fn quote_params(input: &str, output: &str, amount: u64, slippage_bps: u32) -> Vec<(&'static str, String)> {
    vec![
        ("inputMint", input.to_string()),
        ("outputMint", output.to_string()),
        ("amount", amount.to_string()),
        ("slippageBps", slippage_bps.to_string()),
        ("restrictIntermediateTokens", "true".to_string()),
    ]
}

/// Body of a swap request. No `feeAccount`, no Jito tip: only the minimal priority fee from the settings.
pub fn swap_body(q: &JupQuote, user: &str, pr: &Priority) -> Value {
    // Jupiter's named levels start at "medium"; "min"/"low" mean a small fixed fee (at most `max_lamports`).
    let priority = match pr.level.as_str() {
        "min" | "low" => json!(pr.max_lamports),
        level => json!({"priorityLevelWithMaxLamports": {"maxLamports": pr.max_lamports, "priorityLevel": level}}),
    };
    json!({
        "quoteResponse": q.raw,
        "userPublicKey": user,
        "wrapAndUnwrapSol": true,
        "dynamicComputeUnitLimit": true,
        "prioritizationFeeLamports": priority,
    })
}

/// The quote Jupiter returned must not carry a platform fee either (a fee would silently lower what the user receives).
fn check_no_fee(v: &Value) -> Result<()> {
    let fee = &v["platformFee"];
    let nonzero = !fee.is_null() && (n(&fee["amount"]).unwrap_or(0) > 0 || fee["feeBps"].as_u64().unwrap_or(0) > 0);
    if nonzero {
        return Err(JupError::Bad("the quote includes a platform fee; refused".into()));
    }
    Ok(())
}

struct Pace {
    next: tokio::sync::Mutex<tokio::time::Instant>,
    cache: std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, JupQuote)>>,
}

#[derive(Clone)]
pub struct Jupiter {
    http: reqwest::Client,
    base: String,
    spacing: Duration,
    pace: std::sync::Arc<Pace>,
}

fn n(v: &Value) -> Option<u64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())
}

impl Jupiter {
    /// `api_key`: an optional FREE key from developers.jup.ag (header `x-api-key`; doubles the rate limit). Never logged.
    pub fn new(base_url: &str, api_key: Option<&str>) -> Result<Jupiter> {
        let mut headers = reqwest::header::HeaderMap::new();
        let key = api_key.map(str::trim).filter(|k| !k.is_empty());
        if let Some(k) = key {
            let mut v = reqwest::header::HeaderValue::from_str(k).map_err(|_| JupError::Http("the Jupiter key has invalid characters".into()))?;
            v.set_sensitive(true);
            headers.insert("x-api-key", v);
        }
        let http = reqwest::Client::builder().timeout(Duration::from_secs(12)).user_agent("profito/0.2").default_headers(headers).build().map_err(|e| JupError::Http(e.without_url().to_string()))?;
        let base = migrate_base(base_url);
        let local = base.contains("://127.0.0.1") || base.contains("://localhost");
        let spacing = if local { Duration::ZERO } else if key.is_some() { SPACING_WITH_KEY } else { SPACING_KEYLESS };
        Ok(Jupiter { http, base, spacing, pace: std::sync::Arc::new(Pace { next: tokio::sync::Mutex::new(tokio::time::Instant::now()), cache: Default::default() }) })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Waits so that requests never exceed the free limits.
    async fn wait_turn(&self) {
        if self.spacing.is_zero() {
            return;
        }
        let mut next = self.pace.next.lock().await;
        let now = tokio::time::Instant::now();
        if *next > now {
            tokio::time::sleep_until(*next).await;
        }
        *next = tokio::time::Instant::now() + self.spacing;
    }

    pub async fn quote(&self, input: &str, output: &str, amount: u64, slippage_bps: u32) -> Result<JupQuote> {
        let ck = format!("{input}/{output}/{amount}/{slippage_bps}");
        if let Some((t, q)) = self.pace.cache.lock().unwrap_or_else(|e| e.into_inner()).get(&ck) {
            if t.elapsed() < QUOTE_TTL {
                return Ok(q.clone());
            }
        }
        self.wait_turn().await;
        let url = format!("{}/quote", self.base);
        let r = self.http.get(&url).query(&quote_params(input, output, amount, slippage_bps)).send().await.map_err(|e| JupError::Http(e.without_url().to_string()))?;
        let status = r.status();
        let v: Value = r.json().await.map_err(|e| JupError::Http(e.without_url().to_string()))?;
        if !status.is_success() {
            let msg = v["error"].as_str().unwrap_or("").chars().take(120).collect::<String>();
            return if status.as_u16() == 400 || status.as_u16() == 404 { Err(JupError::NoRoute(msg)) } else { Err(JupError::Http(format!("HTTP {} {msg}", status.as_u16()))) };
        }
        check_no_fee(&v)?;
        let q = parse_quote(v)?;
        let mut c = self.pace.cache.lock().unwrap_or_else(|e| e.into_inner());
        c.retain(|_, (t, _)| t.elapsed() < QUOTE_TTL);
        c.insert(ck, (std::time::Instant::now(), q.clone()));
        Ok(q)
    }

    pub async fn swap(&self, q: &JupQuote, user: &str, pr: &Priority) -> Result<SwapBuilt> {
        self.wait_turn().await;
        let body = swap_body(q, user, pr);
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
    fn requests_never_carry_a_platform_fee_or_a_jito_tip() {
        let q = parse_quote(json!({"inputMint": "A", "outputMint": "B", "inAmount": "1", "outAmount": "2", "otherAmountThreshold": "2", "slippageBps": 50})).unwrap();
        for level in ["min", "low", "medium", "high", "veryHigh"] {
            let body = swap_body(&q, "me", &Priority { level: level.into(), max_lamports: 5000 }).to_string().to_lowercase();
            for bad in ["feeaccount", "platformfee", "referral", "jito", "tip"] {
                assert!(!body.contains(bad), "{level}: swap body has {bad}: {body}");
            }
        }
        let params = quote_params("A", "B", 10, 100);
        assert!(params.iter().all(|(k, _)| !k.to_lowercase().contains("fee") && !k.to_lowercase().contains("referral")));
        assert!(params.iter().any(|(k, v)| *k == "slippageBps" && v == "100"));
    }

    #[test]
    fn minimal_priority_is_a_small_fixed_fee_not_a_level() {
        let q = parse_quote(json!({"inputMint": "A", "outputMint": "B", "inAmount": "1", "outAmount": "2", "otherAmountThreshold": "2"})).unwrap();
        assert_eq!(swap_body(&q, "me", &Priority { level: "min".into(), max_lamports: 5000 })["prioritizationFeeLamports"], json!(5000));
        assert_eq!(swap_body(&q, "me", &Priority { level: "high".into(), max_lamports: 9 })["prioritizationFeeLamports"]["priorityLevelWithMaxLamports"]["priorityLevel"], "high");
    }

    #[test]
    fn a_quote_with_a_platform_fee_is_refused_and_old_hosts_are_migrated() {
        assert!(check_no_fee(&json!({"platformFee": null})).is_ok());
        assert!(check_no_fee(&json!({})).is_ok());
        assert!(check_no_fee(&json!({"platformFee": {"amount": "0", "feeBps": 0}})).is_ok());
        assert!(check_no_fee(&json!({"platformFee": {"amount": "1000", "feeBps": 50}})).is_err());
        assert_eq!(migrate_base("https://lite-api.jup.ag/swap/v1/"), "https://api.jup.ag/swap/v1");
        assert_eq!(migrate_base(DEFAULT_BASE), DEFAULT_BASE);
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
