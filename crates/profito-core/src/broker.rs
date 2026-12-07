//! The `Broker` trait (paper | live) and the paper broker: simulated fills where every swap pays a fee and
//! slippage (a base part plus a size-vs-liquidity impact part).
use crate::types::Coin;
use async_trait::async_trait;
use profito_config::PaperCfg;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Paper,
    Live,
}
impl Mode {
    pub fn key(self) -> &'static str {
        match self {
            Mode::Paper => "paper",
            Mode::Live => "live",
        }
    }
    pub fn from_key(s: &str) -> Option<Mode> {
        match s {
            "paper" => Some(Mode::Paper),
            "live" => Some(Mode::Live),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BuyOrder {
    pub coin: Coin,
    /// USD to spend (already limited by the risk rules).
    pub usd: f64,
    /// Market price at the decision (mid) and pool liquidity, from the data source.
    pub price_usd: f64,
    pub liquidity_usd: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Normal,
    /// Rug, stale coin or "Vender todo": accept more slippage rather than stay stuck.
    Exit,
}

#[derive(Debug, Clone)]
pub struct SellOrder {
    pub coin: Coin,
    /// Tokens we think we hold (live sells the real on-chain balance).
    pub qty: f64,
    pub price_usd: f64,
    pub liquidity_usd: f64,
    pub urgency: Urgency,
}

/// The result of a swap. `usd` = spent (buy, includes fees) or received (sell). `qty` = tokens bought / sold.
#[derive(Debug, Clone, Default)]
pub struct Fill {
    pub qty: f64,
    pub usd: f64,
    pub fee_usd: f64,
    pub tx: Option<String>,
    /// Live: the real cash balance after the swap (the hub adopts it). Paper: `None`.
    pub cash_after: Option<f64>,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum BrokerError {
    /// A hard limit or a missing precondition stopped it before anything was signed. Shown to the user as is.
    #[error("{0}")]
    Blocked(String),
    /// It was tried and did not happen (rejected, expired, no route). Nothing was lost unless the text says so.
    #[error("{0}")]
    Failed(String),
}

#[async_trait]
pub trait Broker: Send + Sync {
    fn mode(&self) -> Mode;
    async fn buy(&self, o: &BuyOrder) -> Result<Fill, BrokerError>;
    async fn sell(&self, o: &SellOrder) -> Result<Fill, BrokerError>;
}

/// Paper mode as a `Broker`: instant simulated fills.
pub struct PaperExec(pub PaperBroker);

#[async_trait]
impl Broker for PaperExec {
    fn mode(&self) -> Mode {
        Mode::Paper
    }
    async fn buy(&self, o: &BuyOrder) -> Result<Fill, BrokerError> {
        let f = self.0.buy(o.usd, o.price_usd, o.liquidity_usd);
        Ok(Fill { qty: f.qty, usd: o.usd, fee_usd: f.fee_usd, tx: None, cash_after: None })
    }
    async fn sell(&self, o: &SellOrder) -> Result<Fill, BrokerError> {
        let f = self.0.sell(o.qty, o.price_usd, o.liquidity_usd);
        Ok(Fill { qty: o.qty, usd: f.proceeds, fee_usd: f.fee_usd, tx: None, cash_after: None })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PaperBroker {
    fee: f64,
    base_slip: f64,
    impact: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuyFill {
    pub qty: f64,
    /// Price actually paid per token (after slippage).
    pub fill_price: f64,
    pub fee_usd: f64,
    pub slippage: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SellFill {
    pub proceeds: f64,
    pub fill_price: f64,
    pub fee_usd: f64,
    pub slippage: f64,
}

const MAX_SLIPPAGE: f64 = 0.5;

impl PaperBroker {
    pub fn new(c: &PaperCfg) -> Self {
        Self { fee: c.fee_bps / 1e4, base_slip: c.slippage_bps / 1e4, impact: c.impact_factor }
    }
    /// Fraction of price lost to slippage for an order of `usd` in a pool with `liquidity_usd`.
    pub fn slippage(&self, usd: f64, liquidity_usd: f64) -> f64 {
        let impact = if liquidity_usd > 0.0 { self.impact * usd / liquidity_usd } else { MAX_SLIPPAGE };
        (self.base_slip + impact).min(MAX_SLIPPAGE)
    }
    pub fn buy(&self, usd: f64, price: f64, liquidity_usd: f64) -> BuyFill {
        let slippage = self.slippage(usd, liquidity_usd);
        let fee_usd = usd * self.fee;
        let fill_price = price * (1.0 + slippage);
        BuyFill { qty: (usd - fee_usd) / fill_price, fill_price, fee_usd, slippage }
    }
    pub fn sell(&self, qty: f64, price: f64, liquidity_usd: f64) -> SellFill {
        let gross_mid = qty * price;
        let slippage = self.slippage(gross_mid, liquidity_usd);
        let fill_price = price * (1.0 - slippage);
        let gross = qty * fill_price;
        let fee_usd = gross * self.fee;
        SellFill { proceeds: gross - fee_usd, fill_price, fee_usd, slippage }
    }
    /// What selling right now would pay. Used to mark open positions honestly.
    pub fn exit_value(&self, qty: f64, price: f64, liquidity_usd: f64) -> f64 {
        self.sell(qty, price, liquidity_usd).proceeds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b() -> PaperBroker {
        PaperBroker::new(&PaperCfg { starting_cash_usd: 1000.0, fee_bps: 100.0, slippage_bps: 100.0, impact_factor: 1.0, ..Default::default() })
    }

    #[test]
    fn buy_pays_fee_and_slippage() {
        // $200 into a $100k pool: slippage = 1 % + 0.2 % = 1.2 %, fee 1 % = $2.
        let f = b().buy(200.0, 0.01, 100_000.0);
        assert!((f.slippage - 0.012).abs() < 1e-12);
        assert!((f.fee_usd - 2.0).abs() < 1e-9);
        assert!((f.fill_price - 0.01012).abs() < 1e-12);
        assert!((f.qty - 198.0 / 0.01012).abs() < 1e-6);
    }

    #[test]
    fn round_trip_at_same_price_loses_the_friction() {
        let br = b();
        let buy = br.buy(200.0, 0.01, 100_000.0);
        let sell = br.sell(buy.qty, 0.01, 100_000.0);
        let loss = 1.0 - sell.proceeds / 200.0;
        assert!(loss > 0.04 && loss < 0.06, "round trip friction was {loss}");
    }

    #[test]
    fn thin_pools_cap_slippage_and_zero_liquidity_is_worst_case() {
        let br = b();
        assert_eq!(br.slippage(10_000.0, 1_000.0), 0.5);
        assert_eq!(br.slippage(10.0, 0.0), 0.5);
    }

    #[test]
    fn exit_value_matches_sell() {
        let br = b();
        assert_eq!(br.exit_value(1000.0, 0.02, 50_000.0), br.sell(1000.0, 0.02, 50_000.0).proceeds);
    }
}
