use crate::rng::Rng;
use async_trait::async_trait;
use profito_config::{Caller, CalloutsCfg};
use profito_core::{now_ms, Callout, CalloutSource, Coin, MarketData};
use serde::Deserialize;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ReplayItem {
    pub after_secs: f64,
    pub mint: String,
    /// Caller id from callers.toml; random when absent or unknown.
    pub caller: Option<String>,
}

/// Parses a JSON-lines replay file (blank lines and `#` comments are skipped).
pub fn parse_replay(text: &str) -> Result<Vec<ReplayItem>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|(n, l)| serde_json::from_str(l).map_err(|e| format!("line {}: {e}", n + 1)))
        .collect()
}

/// Simulated callouts: a random caller "calls" a random coin from the market universe every few seconds.
/// With `replay_file` set it replays that script instead (relative delays, in order).
pub struct ReplayCalloutSource {
    market: Arc<dyn MarketData>,
    callers: Vec<Caller>,
    cfg: CalloutsCfg,
    rng: Rng,
    universe: Vec<Coin>,
    refreshed: Option<Instant>,
    recent: VecDeque<String>,
    script: Option<VecDeque<ReplayItem>>,
    first: bool,
}

impl ReplayCalloutSource {
    pub fn new(market: Arc<dyn MarketData>, callers: Vec<Caller>, cfg: CalloutsCfg, script: Option<Vec<ReplayItem>>) -> Self {
        Self { market, callers, cfg, rng: Rng::from_time(), universe: vec![], refreshed: None, recent: VecDeque::new(), script: script.map(Into::into), first: true }
    }
    fn caller(&mut self, id: Option<&str>) -> Caller {
        if let Some(c) = id.and_then(|id| self.callers.iter().find(|c| c.id == id)) {
            return c.clone();
        }
        let i = self.rng.below(self.callers.len());
        self.callers[i].clone()
    }
    async fn refresh_universe(&mut self) {
        let stale = self.refreshed.is_none_or(|t| t.elapsed() > Duration::from_secs(300));
        if self.universe.is_empty() || stale {
            match self.market.discover(30).await {
                Ok(q) if !q.is_empty() => {
                    self.universe = q.into_iter().map(|q| q.coin).collect();
                    self.refreshed = Some(Instant::now());
                }
                Ok(_) => tracing::warn!("callouts: market returned no coins"),
                Err(e) => tracing::warn!("callouts: cannot list coins: {e}"),
            }
        }
    }
}

#[async_trait]
impl CalloutSource for ReplayCalloutSource {
    fn name(&self) -> &str {
        if self.script.is_some() { "Repetición" } else { "Simulados" }
    }
    async fn next(&mut self) -> Option<Callout> {
        if self.callers.is_empty() {
            return None;
        }
        if self.script.is_some() {
            loop {
                let item = self.script.as_mut()?.pop_front()?;
                tokio::time::sleep(Duration::from_secs_f64(item.after_secs.max(0.0))).await;
                match self.market.quotes(std::slice::from_ref(&item.mint)).await {
                    Ok(q) if !q.is_empty() => {
                        let caller = self.caller(item.caller.as_deref());
                        return Some(Callout { coin: q[0].coin.clone(), caller, ts_ms: now_ms() });
                    }
                    _ => tracing::warn!("replay: no quote for {}, skipping", item.mint),
                }
            }
        }
        loop {
            let wait = if self.first { 3.0 } else { self.rng.range(self.cfg.min_interval_secs, self.cfg.max_interval_secs) };
            self.first = false;
            tokio::time::sleep(Duration::from_secs_f64(wait)).await;
            self.refresh_universe().await;
            let pool: Vec<Coin> = self.universe.iter().filter(|c| !self.recent.contains(&c.mint)).cloned().collect();
            if pool.is_empty() {
                self.recent.clear();
                if self.universe.is_empty() {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                continue;
            }
            let coin = pool[self.rng.below(pool.len())].clone();
            self.recent.push_back(coin.mint.clone());
            while self.recent.len() > 6 {
                self.recent.pop_front();
            }
            let caller = self.caller(None);
            return Some(Callout { coin, caller, ts_ms: now_ms() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SimulatedMarket;

    fn callers() -> Vec<Caller> {
        vec![Caller { id: "kofi-mensah".into(), handle: "@kofi".into(), ..Default::default() }, Caller { id: "mina-park".into(), handle: "@mina".into(), ..Default::default() }]
    }

    #[test]
    fn replay_file_parses_and_skips_comments() {
        let items = parse_replay("# demo\n{\"after_secs\":1.5,\"mint\":\"SIM_MOCHI\",\"caller\":\"mina-park\"}\n\n{\"after_secs\":0,\"mint\":\"SIM_TACO\"}\n").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].caller.as_deref(), Some("mina-park"));
        assert!(parse_replay("{oops").is_err());
    }

    #[tokio::test]
    async fn replay_yields_script_in_order_then_ends() {
        let m: Arc<dyn MarketData> = Arc::new(SimulatedMarket::new(1));
        let script = parse_replay("{\"after_secs\":0,\"mint\":\"SIM_MOCHI\",\"caller\":\"mina-park\"}\n{\"after_secs\":0,\"mint\":\"SIM_TACO\"}\n{\"after_secs\":0,\"mint\":\"NOT_A_COIN\"}").unwrap();
        let mut s = ReplayCalloutSource::new(m, callers(), CalloutsCfg::default(), Some(script));
        let a = s.next().await.unwrap();
        assert_eq!((a.coin.symbol.as_str(), a.caller.id.as_str()), ("MOCHI", "mina-park"));
        assert_eq!(s.next().await.unwrap().coin.symbol, "TACO");
        assert!(s.next().await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn simulated_callouts_use_market_universe_and_avoid_repeats() {
        let m: Arc<dyn MarketData> = Arc::new(SimulatedMarket::new(2));
        let mut s = ReplayCalloutSource::new(m, callers(), CalloutsCfg::default(), None);
        let mut seen = vec![];
        for _ in 0..5 {
            let c = s.next().await.unwrap();
            assert!(c.coin.mint.starts_with("SIM_"));
            assert!(!seen.contains(&c.coin.mint), "repeated {}", c.coin.mint);
            seen.push(c.coin.mint);
        }
    }
}
