//! Hard limits. The AI proposes; this code decides.
use profito_config::RiskLevel;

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
            BuyBlock::Paused => "Agentes en pausa".into(),
            BuyBlock::Offline => "Sin datos de mercado fiables".into(),
            BuyBlock::DailyStop => "Freno diario activo".into(),
            BuyBlock::MaxCoins => format!("Ya hay {max_coins} monedas abiertas (el máximo)"),
            BuyBlock::AlreadyHeld => "Ya la tienes".into(),
            BuyBlock::NoCash => "Efectivo insuficiente".into(),
        }
    }
}

/// Size of one buy: `pct` of TOTAL equity (cash + coins), never more than the cash we have, rounded down to cents.
pub fn position_size(level: RiskLevel, equity: f64, cash: f64) -> Option<f64> {
    let usd = (equity * level.pct()).min(cash);
    let usd = (usd * 100.0).floor() / 100.0;
    (usd >= MIN_ORDER_USD).then_some(usd)
}

/// Daily stop: true once total equity is `stop_pct` or more below the start-of-day equity.
pub fn daily_stop_hit(equity: f64, day_start_equity: f64, stop_pct: f64) -> bool {
    day_start_equity > 0.0 && equity <= day_start_equity * (1.0 - stop_pct)
}

pub struct BuyCheck {
    pub level: RiskLevel,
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
    position_size(c.level, c.equity, c.cash).ok_or(BuyBlock::NoCash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> BuyCheck {
        BuyCheck { level: RiskLevel::Medio, max_coins: 4, open_positions: 0, holds_coin: false, equity: 1000.0, cash: 1000.0, paused: false, offline: false, day_stopped: false }
    }

    #[test]
    fn sizing_is_10_20_30_percent_of_total() {
        assert_eq!(position_size(RiskLevel::Suave, 1000.0, 1000.0), Some(100.0));
        assert_eq!(position_size(RiskLevel::Medio, 1000.0, 1000.0), Some(200.0));
        assert_eq!(position_size(RiskLevel::Fuerte, 1000.0, 1000.0), Some(300.0));
    }

    #[test]
    fn sizing_uses_total_not_cash_but_never_exceeds_cash() {
        // 1000 total, only 150 cash left: wants 200, gets 150.
        assert_eq!(position_size(RiskLevel::Medio, 1000.0, 150.0), Some(150.0));
        assert_eq!(position_size(RiskLevel::Medio, 1000.0, 0.5), None);
        // rounds down to cents
        assert_eq!(position_size(RiskLevel::Suave, 333.33, 333.33), Some(33.33));
    }

    #[test]
    fn dust_orders_are_skipped() {
        assert_eq!(position_size(RiskLevel::Suave, 5.0, 5.0), None);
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
    }
}
