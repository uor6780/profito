use profito_config::Caller;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Ms = u64;
pub fn now_ms() -> Ms {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Coin {
    pub mint: String,
    /// Shown in the UI as `t`.
    #[serde(rename = "t")]
    pub symbol: String,
    pub name: String,
    pub logo: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub coin: Coin,
    pub price_usd: f64,
    pub liquidity_usd: f64,
    pub mcap_usd: f64,
    pub volume_5m_usd: f64,
    pub change_5m_pct: f64,
    pub change_1h_pct: f64,
    pub buys_5m: u32,
    pub sells_5m: u32,
    pub age_secs: Option<u64>,
    pub ts_ms: Ms,
}

#[derive(Debug, Clone)]
pub struct Callout {
    pub coin: Coin,
    pub caller: Caller,
    pub ts_ms: Ms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SellReason {
    TakeProfit,
    TrailingStop,
    StopLoss,
    Rug,
    Timeout,
    Manual,
    /// The price stopped refreshing or the coin vanished from the data source.
    Stale,
}
impl SellReason {
    pub fn is_rug(self) -> bool {
        self == SellReason::Rug
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Sample {
    pub ts: Ms,
    pub price: f64,
    pub liquidity: f64,
}

/// An open position. `pnl` and `value` are NET of the estimated exit costs (fee + slippage).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub id: u64,
    pub coin: Coin,
    pub trader: Caller,
    /// USD that left cash to open it (includes the buy fee).
    pub cost: f64,
    pub qty: f64,
    /// Market price at the moment of the buy (mid, before slippage).
    pub entry_price: f64,
    pub peak_price: f64,
    pub last_price: f64,
    pub liquidity_usd: f64,
    /// Net value if sold right now.
    pub value: f64,
    pub pnl: f64,
    pub mc0: f64,
    pub mc: f64,
    pub born_at: Ms,
    /// 0 = not handed over yet, 1 / 2 = manager.
    pub mgr: u8,
    /// Transaction id of the buy (live mode only).
    #[serde(default)]
    pub buy_tx: Option<String>,
    #[serde(skip)]
    pub samples: VecDeque<Sample>,
    #[serde(skip)]
    pub last_watch: Ms,
    /// When a fresh price for this coin last arrived. Old = stale: the manager tries to exit.
    #[serde(skip)]
    pub seen_ms: Ms,
}
impl Position {
    /// Price move since entry (no costs). Exit rules use this.
    pub fn move_pct(&self) -> f64 {
        if self.entry_price > 0.0 { self.last_price / self.entry_price - 1.0 } else { 0.0 }
    }
    pub fn peak_move_pct(&self) -> f64 {
        if self.entry_price > 0.0 { self.peak_price / self.entry_price - 1.0 } else { 0.0 }
    }
    pub fn age_ms(&self, now: Ms) -> Ms {
        now.saturating_sub(self.born_at)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedTrade {
    pub id: u64,
    pub coin: Coin,
    pub trader: Caller,
    pub mgr: u8,
    pub cost: f64,
    pub proceeds: f64,
    pub usd: f64,
    pub pct: f64,
    pub mc0: f64,
    pub mc1: f64,
    pub opened_at: Ms,
    pub closed_at: Ms,
    pub rug: bool,
    pub manual: bool,
    pub reason: SellReason,
    /// Transaction ids (live mode only).
    #[serde(default)]
    pub buy_tx: Option<String>,
    #[serde(default)]
    pub sell_tx: Option<String>,
}

/// One row of the left-hand live feed. `sub` is the one-line reason.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FeedRow {
    pub id: u64,
    /// "buyer" | "m1" | "m2"
    pub agent: String,
    /// buy | handoff | take | transfer | watch | sell | rug | info
    pub kind: String,
    pub coin: Option<Coin>,
    pub trader: Option<Caller>,
    pub amount: Option<f64>,
    pub pnl: Option<f64>,
    pub title: Option<String>,
    pub to: Option<u8>,
    pub from: Option<u8>,
    pub sub: String,
    pub ts: Ms,
}

/// 1-minute candle of total equity: [time (s), open, high, low, close, volume].
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Candle(pub i64, pub f64, pub f64, pub f64, pub f64, pub f64);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Marker {
    pub time: f64,
    pub img: String,
    pub side: String,
    pub ring: String,
    pub text: String,
}

/// Read-only view of the state handed to strategies.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub now_ms: Ms,
    pub cfg: std::sync::Arc<profito_config::Config>,
    pub level: profito_config::RiskLevel,
    pub equity: f64,
    pub cash: f64,
    pub open_positions: usize,
    pub holds: Vec<String>,
    pub paused: bool,
    pub offline: bool,
    pub day_stopped: bool,
    /// Real money (live mode).
    pub live: bool,
}
