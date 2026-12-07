//! Offline market with FICTIONAL coins. Each coin follows a seeded random walk with pump / dump regimes
//! and the occasional rug pull (price and liquidity collapse), so the whole pipeline can be exercised
//! without network access. Prices are advanced in 500 ms steps.
use crate::rng::Rng;
use async_trait::async_trait;
use profito_core::{now_ms, Coin, MarketData, Quote, Result};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

const STEP_MS: u64 = 500;
pub const SIM_COINS: [&str; 10] = ["MOCHI", "GLORP", "ZAPO", "KIWI", "NIMBO", "TACO", "BLORT", "YETI", "RAMEN", "HOPPY"];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Regime {
    Pump,
    Flat,
    Dump,
    Dead,
}

struct SimCoin {
    symbol: &'static str,
    price: f64,
    liq: f64,
    regime: Regime,
    left: u32,
    born_step: u64,
    hist: VecDeque<f64>,
}

struct Inner {
    rng: Rng,
    coins: Vec<SimCoin>,
    step: u64,
}

pub struct SimulatedMarket {
    inner: Mutex<Inner>,
    start: Instant,
    /// Probability per step that a live coin is rugged.
    pub rug_prob: f64,
}

impl SimulatedMarket {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let coins = SIM_COINS.iter().map(|s| fresh(&mut rng, s, 0)).collect();
        Self { inner: Mutex::new(Inner { rng, coins, step: 0 }), start: Instant::now(), rug_prob: 0.0012 }
    }
    /// Advance the world `n` steps (tests use this; the live market advances with the wall clock).
    pub fn advance(&self, n: u64) {
        let mut i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..n {
            step_once(&mut i, self.rug_prob);
        }
    }
    fn catch_up(&self) {
        let target = self.start.elapsed().as_millis() as u64 / STEP_MS;
        let mut i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        while i.step < target {
            step_once(&mut i, self.rug_prob);
        }
    }
    fn quote_of(c: &SimCoin, step: u64) -> Quote {
        let ago = |n: usize| c.hist.iter().rev().nth(n).copied().unwrap_or(c.price);
        let chg = |n: usize| (c.price / ago(n) - 1.0) * 100.0;
        Quote {
            coin: Coin { mint: format!("SIM_{}", c.symbol), symbol: c.symbol.into(), name: format!("{} (simulada)", c.symbol), logo: format!("vendor/logos/{}.svg", c.symbol.to_lowercase()) },
            price_usd: c.price,
            liquidity_usd: c.liq,
            mcap_usd: c.price * 1e9,
            volume_5m_usd: c.liq * 0.4,
            change_5m_pct: chg(600),
            change_1h_pct: chg(7200),
            buys_5m: if c.regime == Regime::Pump { 220 } else { 90 },
            sells_5m: if c.regime == Regime::Dump || c.regime == Regime::Dead { 260 } else { 80 },
            age_secs: Some((step - c.born_step) * STEP_MS / 1000 + 600),
            ts_ms: now_ms(),
        }
    }
}

fn fresh(rng: &mut Rng, symbol: &'static str, step: u64) -> SimCoin {
    let mcap = (rng.range(38_000f64.ln(), 950_000f64.ln())).exp();
    SimCoin { symbol, price: mcap / 1e9, liq: rng.range(18_000.0, 90_000.0), regime: Regime::Flat, left: 20, born_step: step, hist: VecDeque::new() }
}

fn step_once(i: &mut Inner, rug_prob: f64) {
    i.step += 1;
    let step = i.step;
    let Inner { rng, coins, .. } = i;
    for c in coins.iter_mut() {
        c.hist.push_back(c.price);
        if c.hist.len() > 7300 {
            c.hist.pop_front();
        }
        if c.left == 0 {
            c.regime = match c.regime {
                Regime::Dead => {
                    *c = fresh(rng, c.symbol, step); // relaunch as a new coin
                    Regime::Flat
                }
                _ => match rng.f64() {
                    x if x < 0.38 => Regime::Pump,
                    x if x < 0.80 => Regime::Flat,
                    _ => Regime::Dump,
                },
            };
            c.left = rng.range(20.0, 90.0) as u32;
            if c.regime == Regime::Dead {
                c.left = 240;
            }
        }
        c.left = c.left.saturating_sub(1);
        let drift = match c.regime {
            Regime::Pump => 0.0035,
            Regime::Flat => 0.0,
            Regime::Dump => -0.0030,
            Regime::Dead => 0.0,
        };
        if c.regime != Regime::Dead {
            if rng.f64() < rug_prob {
                // Rug pull: price and liquidity collapse within a few seconds.
                c.price *= rng.range(0.45, 0.70);
                c.liq *= 0.12;
                c.regime = Regime::Dead;
                c.left = 240;
                continue;
            }
            c.price = (c.price * (1.0 + drift + 0.004 * rng.gauss())).max(1e-12);
        } else {
            c.price = (c.price * (1.0 - 0.01 + 0.002 * rng.gauss())).max(1e-12);
        }
    }
}

#[async_trait]
impl MarketData for SimulatedMarket {
    fn name(&self) -> &str {
        "Simulated"
    }
    async fn quotes(&self, mints: &[String]) -> Result<Vec<Quote>> {
        self.catch_up();
        let i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Ok(i.coins.iter().filter(|c| mints.iter().any(|m| *m == format!("SIM_{}", c.symbol))).map(|c| Self::quote_of(c, i.step)).collect())
    }
    async fn discover(&self, limit: usize) -> Result<Vec<Quote>> {
        self.catch_up();
        let i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Ok(i.coins.iter().filter(|c| c.regime != Regime::Dead).take(limit).map(|c| Self::quote_of(c, i.step)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_world() {
        let (a, b) = (SimulatedMarket::new(7), SimulatedMarket::new(7));
        a.advance(500);
        b.advance(500);
        let pa: Vec<f64> = a.inner.lock().unwrap().coins.iter().map(|c| c.price).collect();
        let pb: Vec<f64> = b.inner.lock().unwrap().coins.iter().map(|c| c.price).collect();
        assert_eq!(pa, pb);
    }

    #[test]
    fn rugs_collapse_price_and_liquidity() {
        let m = SimulatedMarket::new(3);
        // Rug every step so we are sure to see one.
        let m = SimulatedMarket { rug_prob: 1.0, ..m };
        let before: Vec<f64> = m.inner.lock().unwrap().coins.iter().map(|c| c.liq).collect();
        m.advance(1);
        let i = m.inner.lock().unwrap();
        assert!(i.coins.iter().zip(&before).all(|(c, b)| c.liq < b * 0.2 && c.regime == Regime::Dead));
    }

    #[test]
    fn prices_stay_positive_and_move() {
        let m = SimulatedMarket::new(11);
        let p0: Vec<f64> = m.inner.lock().unwrap().coins.iter().map(|c| c.price).collect();
        m.advance(2000);
        let i = m.inner.lock().unwrap();
        assert!(i.coins.iter().all(|c| c.price > 0.0));
        assert!(i.coins.iter().zip(&p0).any(|(c, p)| (c.price / p - 1.0).abs() > 0.01));
    }
}
