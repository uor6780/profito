//! Hard limits. The AI proposes; this code decides.
use profito_config::{Config, RiskLevel, CUSTOM_PCT_MAX, CUSTOM_PCT_MIN};

/// Smallest order the bot will place (USD).
pub const MIN_ORDER_USD: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyBlock {
    Paused,
    Offline,
    DailyStop,
    MaxCoins,
    AlreadyHeld,
    NoCash,
}
impl BuyBlock {
    pub fn text(self, max_coins: u32) -> String {
        match self {
            BuyBlock::Paused => "Agents paused".into(),
            BuyBlock::Offline => "No reliable market data".into(),
            BuyBlock::DailyStop => "Daily stop is on".into(),
            BuyBlock::MaxCoins => format!("Already {max_coins} coins open (the maximum)"),
            BuyBlock::AlreadyHeld => "You already hold it".into(),
            BuyBlock::NoCash => "Not enough cash".into(),
        }
    }
}

/// Size of one buy: `pct` (a fraction, 0.20 = 20 %) of TOTAL equity (cash + coins), never more than the cash we have,
/// rounded down to cents. `pct` is clamped to 1 %..100 % so a bad value can never size a buy beyond the account.
pub fn position_size(pct: f64, equity: f64, cash: f64) -> Option<f64> {
    let pct = if pct.is_finite() { pct.clamp(CUSTOM_PCT_MIN, CUSTOM_PCT_MAX) } else { CUSTOM_PCT_MIN };
    let usd = (equity * pct).min(cash);
    let usd = (usd * 100.0).floor() / 100.0;
    (usd >= MIN_ORDER_USD).then_some(usd)
}

/// Daily stop: true once total equity is `stop_pct` or more below the start-of-day equity.
pub fn daily_stop_hit(equity: f64, day_start_equity: f64, stop_pct: f64) -> bool {
    day_start_equity > 0.0 && equity <= day_start_equity * (1.0 - stop_pct)
}

/// The fraction of the total one buy uses, for the active level (preset value or the user's custom number).
pub fn buy_pct(cfg: &Config, level: RiskLevel) -> f64 {
    cfg.buy_pct(level)
}

pub struct BuyCheck {
    /// Fraction of the total per buy (see [`buy_pct`]).
    pub pct: f64,
    pub max_coins: u32,
    pub open_positions: usize,
    pub holds_coin: bool,
    pub equity: f64,
    pub cash: f64,
    pub paused: bool,
    pub offline: bool,
    pub day_stopped: bool,
}

/// All the limits at once. Ok(usd to spend) or the first limit that blocks the buy.
pub fn check_buy(c: &BuyCheck) -> Result<f64, BuyBlock> {
    if c.paused {
        return Err(BuyBlock::Paused);
    }
    if c.day_stopped {
        return Err(BuyBlock::DailyStop);
    }
    if c.offline {
        return Err(BuyBlock::Offline);
    }
    if c.holds_coin {
        return Err(BuyBlock::AlreadyHeld);
    }
    if c.open_positions as u32 >= c.max_coins {
        return Err(BuyBlock::MaxCoins);
    }
    position_size(c.pct, c.equity, c.cash).ok_or(BuyBlock::NoCash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> BuyCheck {
        BuyCheck { pct: 0.20, max_coins: 4, open_positions: 0, holds_coin: false, equity: 1000.0, cash: 1000.0, paused: false, offline: false, day_stopped: false }
    }
    fn size(level: RiskLevel, cfg: &Config, equity: f64, cash: f64) -> Option<f64> {
        position_size(buy_pct(cfg, level), equity, cash)
    }

    #[test]
    fn sizing_is_10_20_30_percent_of_total() {
        let c = Config::default();
        assert_eq!(size(RiskLevel::Mild, &c, 1000.0, 1000.0), Some(100.0));
        assert_eq!(size(RiskLevel::Medium, &c, 1000.0, 1000.0), Some(200.0));
        assert_eq!(size(RiskLevel::Strong, &c, 1000.0, 1000.0), Some(300.0));
    }

    #[test]
    fn custom_sizing_uses_the_users_percent() {
        let mut c = Config::default();
        c.risk.custom_pct = 0.05;
        assert_eq!(size(RiskLevel::Custom, &c, 1000.0, 1000.0), Some(50.0));
        c.risk.custom_pct = 0.37;
        assert_eq!(size(RiskLevel::Custom, &c, 1000.0, 1000.0), Some(370.0));
        // the quick picks ignore custom_pct
        assert_eq!(size(RiskLevel::Medium, &c, 1000.0, 1000.0), Some(200.0));
        // 100 % is allowed but never more than the cash we have
        c.risk.custom_pct = 1.0;
        assert_eq!(size(RiskLevel::Custom, &c, 1000.0, 400.0), Some(400.0));
        // 1 % of 1000 = 10 (above the 1 $ minimum order)
        c.risk.custom_pct = 0.01;
        assert_eq!(size(RiskLevel::Custom, &c, 1000.0, 1000.0), Some(10.0));
    }

    #[test]
    fn a_bad_percent_can_never_oversize_a_buy() {
        assert_eq!(position_size(5.0, 1000.0, 10_000.0), Some(1000.0), "clamped to 100 % of the total");
        assert_eq!(position_size(0.0, 1000.0, 1000.0), Some(10.0), "clamped up to 1 %");
        assert_eq!(position_size(f64::NAN, 1000.0, 1000.0), Some(10.0));
    }

    #[test]
    fn sizing_uses_total_not_cash_but_never_exceeds_cash() {
        // 1000 total, only 150 cash left: wants 200, gets 150.
        assert_eq!(position_size(0.20, 1000.0, 150.0), Some(150.0));
        assert_eq!(position_size(0.20, 1000.0, 0.5), None);
        // rounds down to cents
        assert_eq!(position_size(0.10, 333.33, 333.33), Some(33.33));
    }

    #[test]
    fn dust_orders_are_skipped() {
        assert_eq!(position_size(0.10, 5.0, 5.0), None);
    }

    #[test]
    fn daily_stop_triggers_at_the_threshold() {
        assert!(!daily_stop_hit(951.0, 1000.0, 0.05));
        assert!(daily_stop_hit(950.0, 1000.0, 0.05));
        assert!(daily_stop_hit(500.0, 1000.0, 0.05));
        assert!(!daily_stop_hit(1.0, 0.0, 0.05));
    }

    #[test]
    fn limits_are_checked_in_order() {
        assert_eq!(check_buy(&base()), Ok(200.0));
        assert_eq!(check_buy(&BuyCheck { paused: true, ..base() }), Err(BuyBlock::Paused));
        assert_eq!(check_buy(&BuyCheck { day_stopped: true, ..base() }), Err(BuyBlock::DailyStop));
        assert_eq!(check_buy(&BuyCheck { offline: true, ..base() }), Err(BuyBlock::Offline));
        assert_eq!(check_buy(&BuyCheck { holds_coin: true, ..base() }), Err(BuyBlock::AlreadyHeld));
        assert_eq!(check_buy(&BuyCheck { open_positions: 4, ..base() }), Err(BuyBlock::MaxCoins));
        assert_eq!(check_buy(&BuyCheck { open_positions: 3, ..base() }), Ok(200.0));
        assert_eq!(check_buy(&BuyCheck { cash: 0.0, ..base() }), Err(BuyBlock::NoCash));
        // a custom max-coins limit is honoured the same way
        assert_eq!(check_buy(&BuyCheck { max_coins: 9, open_positions: 8, ..base() }), Ok(200.0));
        assert_eq!(check_buy(&BuyCheck { max_coins: 9, open_positions: 9, ..base() }), Err(BuyBlock::MaxCoins));
    }
}
