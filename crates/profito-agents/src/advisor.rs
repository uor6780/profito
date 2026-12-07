use crate::rules::pre_buy_check;
use async_trait::async_trait;
use profito_config::{Caller, Config};
use profito_core::{Quote, Usage};
use profito_typesafe::{Client, Error as TsError, Question, SystemOneRequest};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone)]
pub struct Verdict {
    pub buy: bool,
    /// One line, shown in the feed.
    pub reason: String,
    pub confidence: f64,
}

/// "Should we buy this called coin?" The AI proposes; hard limits (profito_core::risk) still decide.
#[async_trait]
pub trait Advisor: Send + Sync {
    fn name(&self) -> String;
    async fn judge(&self, cfg: &Config, q: &Quote, caller: &Caller) -> Verdict;
}

/// Deterministic fallback: liquidity, age, momentum and order-flow checks (rules::pre_buy_check).
pub struct RuleAdvisor;

fn rule_verdict(cfg: &Config, q: &Quote) -> Verdict {
    match pre_buy_check(q, cfg) {
        Ok(()) => Verdict {
            buy: true,
            reason: format!("liquidez {} k $ · {} compras vs {} ventas en 5 min", (q.liquidity_usd / 1000.0).round(), q.buys_5m, q.sells_5m),
            confidence: 0.6,
        },
        Err(why) => Verdict { buy: false, reason: why, confidence: 0.0 },
    }
}

#[async_trait]
impl Advisor for RuleAdvisor {
    fn name(&self) -> String {
        "regla fija".into()
    }
    async fn judge(&self, cfg: &Config, q: &Quote, _caller: &Caller) -> Verdict {
        rule_verdict(cfg, q)
    }
}

/// Asks Typesafe two typed questions ("scam?" yes/no, "momentum" 0..3) and combines them in code.
/// Cheap rule filters run first (saves tokens). Any AI failure falls back to the rule verdict.
pub struct TypesafeAdvisor {
    client: Client,
    model: String,
    broken: AtomicBool,
    usage: Option<Arc<Usage>>,
}

impl TypesafeAdvisor {
    pub fn new(client: Client, model: &str) -> Self {
        Self { client, model: model.into(), broken: AtomicBool::new(false), usage: None }
    }
    /// Meter every call, and stop calling the AI once the monthly spending cap is reached.
    pub fn with_usage(mut self, usage: Arc<Usage>) -> Self {
        self.usage = Some(usage);
        self
    }
    fn request(&self, q: &Quote, caller: &Caller) -> SystemOneRequest {
        let state = json!({
            "token": {
                "symbol": q.coin.symbol, "name": q.coin.name,
                "age_minutes": q.age_secs.map(|a| a / 60),
                "market_cap_usd": q.mcap_usd.round(), "liquidity_usd": q.liquidity_usd.round(),
                "volume_5m_usd": q.volume_5m_usd.round(),
                "price_change_5m_pct": q.change_5m_pct, "price_change_1h_pct": q.change_1h_pct,
                "buys_5m": q.buys_5m, "sells_5m": q.sells_5m,
            },
            "signal": "a big trader just bought this token",
            "trader_credential": caller.crit
        });
        let questions = BTreeMap::from([
            ("rug".to_string(), Question::yes_no("Judging only from these market statistics, is this memecoin likely a rug pull or scam (pool can be drained, wash trading, dump already under way)?")),
            ("momentum".to_string(), Question::score("How strong is the short-term upward momentum of this memecoin for the next few minutes?", &["Falling: sellers dominate", "Flat or unclear", "Healthy rising momentum", "Strong, broad-based momentum"])),
        ]);
        SystemOneRequest { model: self.model.clone(), state, questions }
    }
}

#[async_trait]
impl Advisor for TypesafeAdvisor {
    fn name(&self) -> String {
        if self.usage.as_ref().is_some_and(|u| u.ai_blocked()) { "regla fija (tope de gasto)".into() } else { "Typesafe".into() }
    }
    async fn judge(&self, cfg: &Config, q: &Quote, caller: &Caller) -> Verdict {
        let rule = rule_verdict(cfg, q);
        if !rule.buy || self.broken.load(Ordering::Relaxed) {
            return rule;
        }
        if self.usage.as_ref().is_some_and(|u| u.ai_blocked()) {
            return Verdict { reason: format!("{} (tope de gasto de IA alcanzado: regla fija)", rule.reason), ..rule };
        }
        let req = self.request(q, caller);
        match self.client.system_one(&req).await {
            Ok(r) => {
                if let Some(u) = &self.usage {
                    // The API reports the tokens it billed; if it ever stops doing so, estimate from the request size.
                    let tokens = if r.usage.input_tokens > 0 { r.usage.input_tokens } else { (serde_json::to_string(&req).map(|s| s.len()).unwrap_or(0) / 4) as u64 };
                    u.record_ai(tokens, r.usage.output_tokens);
                }
                let (Some(p_rug), Some(score)) = (r.yes_prob("rug"), r.score("momentum")) else {
                    return Verdict { reason: format!("{} (IA sin respuesta clara: regla fija)", rule.reason), ..rule };
                };
                let momentum = (score / 3.0).clamp(0.0, 1.0);
                let buy = p_rug <= cfg.typesafe.max_rug_prob && momentum >= cfg.typesafe.min_momentum;
                let summary = format!("IA: {} % de estafa · impulso {}/3", (p_rug * 100.0).round(), format!("{score:.1}").replace('.', ","));
                Verdict { buy, reason: if buy { format!("{summary} · {}", rule.reason) } else { summary }, confidence: momentum * (1.0 - p_rug) }
            }
            Err(e) => {
                if matches!(e, TsError::Http(401 | 403, _)) {
                    self.broken.store(true, Ordering::Relaxed);
                    tracing::warn!("Typesafe rejected the API key; using the fixed rule from now on");
                } else {
                    tracing::warn!("Typesafe call failed: {e}");
                }
                Verdict { reason: format!("{} (IA no disponible: regla fija)", rule.reason), ..rule }
            }
        }
    }
}

/// An advisor that can be replaced while the app runs (new API key, other model, key removed) without a restart.
pub struct DynamicAdvisor {
    inner: RwLock<Arc<dyn Advisor>>,
}
impl DynamicAdvisor {
    pub fn new(first: Arc<dyn Advisor>) -> Arc<Self> {
        Arc::new(Self { inner: RwLock::new(first) })
    }
    pub fn set(&self, next: Arc<dyn Advisor>) {
        *self.inner.write().unwrap_or_else(|e| e.into_inner()) = next;
    }
    fn current(&self) -> Arc<dyn Advisor> {
        self.inner.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
#[async_trait]
impl Advisor for DynamicAdvisor {
    fn name(&self) -> String {
        self.current().name()
    }
    async fn judge(&self, cfg: &Config, q: &Quote, caller: &Caller) -> Verdict {
        self.current().judge(cfg, q, caller).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use profito_core::Coin;
    use std::time::Duration;

    fn quote() -> Quote {
        Quote { coin: Coin { mint: "M".into(), symbol: "ZAPO".into(), name: "Zapo".into(), logo: "".into() }, price_usd: 0.01, liquidity_usd: 60_000.0, mcap_usd: 1e5, volume_5m_usd: 5_000.0, change_5m_pct: 12.0, change_1h_pct: 30.0, buys_5m: 100, sells_5m: 80, age_secs: Some(3600), ts_ms: 0 }
    }

    #[tokio::test]
    async fn rule_advisor_buys_good_and_explains_rejections() {
        let cfg = Config::default();
        let v = RuleAdvisor.judge(&cfg, &quote(), &Caller::default()).await;
        assert!(v.buy && v.reason.contains("liquidez"));
        let bad = RuleAdvisor.judge(&cfg, &Quote { liquidity_usd: 1_000.0, ..quote() }, &Caller::default()).await;
        assert!(!bad.buy && bad.reason.contains("Liquidez"));
    }

    #[test]
    fn ai_request_has_both_questions_and_no_user_data() {
        let c = Client::new("https://api.typesafe.ai", profito_typesafe::Secret::new("k"), Duration::from_secs(1)).unwrap();
        let a = TypesafeAdvisor::new(c, "jev-latest");
        let v = serde_json::to_value(a.request(&quote(), &Caller { crit: "482 k seguidores".into(), address: "SECRET_ADDR".into(), ..Default::default() })).unwrap();
        assert_eq!(v["questions"]["rug"]["type"], "noul");
        assert_eq!(v["questions"]["momentum"]["type"], "score");
        assert!(!v.to_string().contains("SECRET_ADDR"));
    }

    #[tokio::test]
    async fn dynamic_advisor_swaps_without_restart() {
        struct Always(bool);
        #[async_trait]
        impl Advisor for Always {
            fn name(&self) -> String { format!("always {}", self.0) }
            async fn judge(&self, _: &Config, _: &Quote, _: &Caller) -> Verdict { Verdict { buy: self.0, reason: "x".into(), confidence: 1.0 } }
        }
        let d = DynamicAdvisor::new(Arc::new(Always(true)));
        let (cfg, c) = (Config::default(), Caller::default());
        assert!(d.judge(&cfg, &quote(), &c).await.buy);
        d.set(Arc::new(Always(false)));
        assert!(!d.judge(&cfg, &quote(), &c).await.buy);
        assert_eq!(d.name(), "always false");
    }

    #[tokio::test]
    async fn at_the_spending_cap_the_ai_is_not_called_and_the_rule_decides() {
        // The key is bogus and the URL unreachable: if the AI were called we would see "IA no disponible"; with the cap reached it must not even try.
        let c = Client::new("http://127.0.0.1:1", profito_typesafe::Secret::new("k"), Duration::from_millis(200)).unwrap();
        let usage = Usage::in_memory();
        usage.set_cap(Some(0.01));
        usage.record_ai(1_000_000, 0); // 0.042 $ >= 0.01 $
        let a = TypesafeAdvisor::new(c, "jev-latest").with_usage(usage.clone());
        let v = a.judge(&Config::default(), &quote(), &Caller::default()).await;
        assert!(v.buy, "the fixed rule still buys a healthy coin");
        assert!(v.reason.contains("tope de gasto"), "{}", v.reason);
        assert_eq!(a.name(), "regla fija (tope de gasto)");
        usage.set_cap(None);
        let v = a.judge(&Config::default(), &quote(), &Caller::default()).await;
        assert!(v.reason.contains("IA no disponible"), "without a cap it tries the AI: {}", v.reason);
    }
}
