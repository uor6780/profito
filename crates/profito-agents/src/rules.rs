//! Deterministic trading rules (pure functions: easy to test, no I/O).
use profito_config::{Config, RiskLevel, RugCfg};
use profito_core::{Ms, Position, Quote, SellReason};

#[derive(Debug, Clone)]
pub struct ExitCfg {
    pub take_profit: f64,
    pub stop_loss: f64,
    pub trailing_arm: f64,
    pub trailing: f64,
    pub max_hold_ms: Ms,
    /// No fresh price for this long = stale: get out.
    pub stale_ms: Ms,
    pub rug: RugCfg,
}

pub fn exit_cfg(cfg: &Config, level: RiskLevel) -> ExitCfg {
    ExitCfg {
        take_profit: cfg.risk.take_profit_pct,
        stop_loss: cfg.stop_loss(level),
        trailing_arm: cfg.risk.trailing_arm_pct,
        trailing: cfg.risk.trailing_pct,
        max_hold_ms: cfg.risk.max_hold_secs * 1000,
        stale_ms: (cfg.risk.stale_exit_mins * 60_000.0) as Ms,
        rug: cfg.rug.clone(),
    }
}

fn pct(x: f64) -> String {
    format!("{:.0}", x * 100.0)
}

/// Rug heuristic: a sharp fall from the recent high, or the pool losing liquidity, inside the window.
pub fn rug_signal(p: &Position, rug: &RugCfg, now: Ms) -> Option<String> {
    let from = now.saturating_sub(rug.window_secs * 1000);
    let recent: Vec<_> = p.samples.iter().filter(|s| s.ts >= from).collect();
    if recent.len() < 2 {
        return None;
    }
    let hi_price = recent.iter().map(|s| s.price).fold(0.0, f64::max);
    let hi_liq = recent.iter().map(|s| s.liquidity).fold(0.0, f64::max);
    let last = recent.last()?;
    if hi_price > 0.0 && 1.0 - last.price / hi_price >= rug.drop_pct {
        let secs = last.ts.saturating_sub(recent.iter().find(|s| s.price == hi_price)?.ts) / 1000;
        return Some(format!("El fondo cae {} % en {} s · salida de seguridad", pct(1.0 - last.price / hi_price), secs.max(1)));
    }
    if hi_liq > 0.0 && 1.0 - last.liquidity / hi_liq >= rug.liquidity_drop_pct {
        return Some(format!("La liquidez cae {} %: posible retirada · salida de seguridad", pct(1.0 - last.liquidity / hi_liq)));
    }
    None
}

/// Should this position be sold now? Order: stale > rug > stop > take-profit > trailing > timeout.
/// Price rules look at the price move since entry; the amounts shown are NET of fees and slippage.
pub fn decide_exit(p: &Position, x: &ExitCfg, now: Ms) -> Option<(SellReason, String)> {
    // The data source stopped showing this coin (delisted, rug that wiped the pool, API gap): every other rule
    // would be judging an old price, so the only sensible move is to try to leave.
    if p.seen_ms > 0 && now.saturating_sub(p.seen_ms) >= x.stale_ms {
        return Some((SellReason::Stale, format!("Sin precio nuevo desde hace {} min · intenta salir", (now - p.seen_ms) / 60_000)));
    }
    if let Some(t) = rug_signal(p, &x.rug, now) {
        return Some((SellReason::Rug, t));
    }
    let mv = p.move_pct();
    if mv <= -x.stop_loss {
        return Some((SellReason::StopLoss, format!("Cae {} % desde la compra · corta la pérdida", pct(-mv))));
    }
    if mv >= x.take_profit {
        return Some((SellReason::TakeProfit, format!("Llegó al objetivo · {}", net_outcome(p.pnl))));
    }
    if p.peak_move_pct() >= x.trailing_arm && p.peak_price > 0.0 && p.last_price <= p.peak_price * (1.0 - x.trailing) {
        return Some((SellReason::TrailingStop, format!("Retrocede {} % desde su máximo · {}", pct(x.trailing), net_outcome(p.pnl))));
    }
    if p.age_ms(now) >= x.max_hold_ms {
        return Some((SellReason::Timeout, format!("{} min sin despegar · libera el dinero", x.max_hold_ms / 60_000)));
    }
    None
}

/// What the sale leaves you with, net of fees and slippage, in words that match the sign: a win "asegura +4,2 %",
/// a net loss (fees can turn a small gain into one) "sale con pérdida de 1,5 %", never "asegura -1,5 %".
fn net_outcome(pnl: f64) -> String {
    let n = format!("{:.1}", pnl.abs() * 100.0).replace('.', ",");
    if pnl >= 0.0005 {
        format!("asegura +{n} % neto")
    } else if pnl <= -0.0005 {
        format!("sale con pérdida de {n} % neto")
    } else {
        "sale sin ganancia ni pérdida (neto)".to_string()
    }
}

/// One-line, data-driven note for a "watching" feed row.
pub fn watch_note(p: &Position) -> String {
    let mv = p.move_pct();
    let price = if mv > 0.015 { format!("sube {} %", pct(mv)) } else if mv < -0.015 { format!("baja {} %", pct(-mv)) } else { "se mantiene".to_string() };
    let first_liq = p.samples.front().map(|s| s.liquidity).unwrap_or(p.liquidity_usd);
    let liq = if first_liq > 0.0 && p.liquidity_usd < first_liq * 0.9 { "liquidez bajando" } else { "liquidez estable" };
    format!("{price} desde la compra · {liq} ({} k $)", (p.liquidity_usd / 1000.0).round())
}

/// First filter for a buy, shared by the rule advisor and the AI advisor. `Err` = why not.
pub fn pre_buy_check(q: &Quote, cfg: &Config) -> Result<(), String> {
    if q.liquidity_usd < cfg.risk.min_liquidity_usd {
        return Err(format!("Liquidez baja ({} k $)", (q.liquidity_usd / 1000.0).round()));
    }
    if q.age_secs.is_some_and(|a| a < cfg.risk.min_age_secs) {
        let min = cfg.risk.min_age_secs;
        return Err(if min >= 120 { format!("Demasiado nueva (menos de {} min)", min / 60) } else { format!("Demasiado nueva (menos de {min} s)") });
    }
    if q.change_5m_pct > 150.0 {
        return Err(format!("Ya subió {} % en 5 min: llegaríamos tarde", q.change_5m_pct.round()));
    }
    if q.change_5m_pct < -15.0 {
        return Err(format!("Cae {} % en 5 min", (-q.change_5m_pct).round()));
    }
    if q.buys_5m > 0 && q.sells_5m as f64 > q.buys_5m as f64 * 1.6 {
        return Err(format!("Más ventas que compras ({} vs {})", q.sells_5m, q.buys_5m));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use profito_config::Caller;
    use profito_core::{Coin, Sample};
    use std::collections::VecDeque;

    const T0: Ms = 1_000_000;

    fn pos(entry: f64) -> Position {
        Position {
            id: 1, coin: Coin { mint: "M".into(), symbol: "M".into(), name: "M".into(), logo: "".into() }, trader: Caller::default(),
            cost: 100.0, qty: 1000.0, entry_price: entry, peak_price: entry, last_price: entry, liquidity_usd: 50_000.0, value: 95.0, pnl: -0.05,
            mc0: 1e5, mc: 1e5, born_at: T0, mgr: 1, buy_tx: None, samples: VecDeque::from([Sample { ts: T0, price: entry, liquidity: 50_000.0 }]), last_watch: T0, seen_ms: T0,
        }
    }
    fn feed(p: &mut Position, ts: Ms, price: f64, liq: f64) {
        p.seen_ms = ts;
        p.last_price = price;
        p.peak_price = p.peak_price.max(price);
        p.liquidity_usd = liq;
        p.pnl = price / p.entry_price * 0.95 - 1.0;
        p.samples.push_back(Sample { ts, price, liquidity: liq });
    }
    fn x() -> ExitCfg {
        exit_cfg(&Config::default(), RiskLevel::Medio) // tp 12 %, stop 7 %, trailing 6 % arm / 4 %, 900 s
    }

    #[test]
    fn holds_while_inside_the_band() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.04, 50_000.0);
        assert!(decide_exit(&p, &x(), T0 + 5_000).is_none());
    }

    #[test]
    fn net_outcome_wording_follows_the_sign() {
        assert_eq!(net_outcome(0.042), "asegura +4,2 % neto");
        assert_eq!(net_outcome(-0.015), "sale con pérdida de 1,5 % neto");
        assert_eq!(net_outcome(-0.12), "sale con pérdida de 12,0 % neto");
        assert_eq!(net_outcome(0.0), "sale sin ganancia ni pérdida (neto)");
        for pnl in [0.2, -0.2, 0.0] {
            let t = net_outcome(pnl);
            assert!(!t.contains("+−") && !t.contains("+-") && !t.contains("asegura −"), "{t}");
        }
    }

    #[test]
    fn a_target_hit_that_nets_a_loss_does_not_claim_to_secure_a_gain() {
        // the move reached the target but fees + slippage leave a small net loss
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.12, 50_000.0);
        p.pnl = -0.01;
        let (r, t) = decide_exit(&p, &x(), T0 + 5_000).unwrap();
        assert_eq!(r, SellReason::TakeProfit);
        assert!(t.contains("pérdida de 1,0 %") && !t.contains("asegura"), "{t}");
    }

    #[test]
    fn take_profit_at_target() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.12, 50_000.0);
        let (r, t) = decide_exit(&p, &x(), T0 + 5_000).unwrap();
        assert_eq!(r, SellReason::TakeProfit);
        assert!(t.contains("objetivo"), "{t}");
    }

    #[test]
    fn stop_loss_below_the_floor_but_not_above() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 0.94, 50_000.0);
        assert!(decide_exit(&p, &x(), T0 + 5_000).is_none());
        feed(&mut p, T0 + 6_000, 0.929, 50_000.0);
        assert_eq!(decide_exit(&p, &x(), T0 + 6_000).unwrap().0, SellReason::StopLoss);
    }

    #[test]
    fn stop_level_depends_on_risk() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 0.94, 50_000.0); // -6 %
        assert_eq!(decide_exit(&p, &exit_cfg(&Config::default(), RiskLevel::Suave), T0 + 5_000).unwrap().0, SellReason::StopLoss); // 5 %
        assert!(decide_exit(&p, &exit_cfg(&Config::default(), RiskLevel::Fuerte), T0 + 5_000).is_none()); // 10 %
    }

    #[test]
    fn trailing_stop_after_a_run_up() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.10, 50_000.0); // peak +10 % (armed at 6 %)
        feed(&mut p, T0 + 8_000, 1.05, 50_000.0); // -4.5 % from peak
        assert_eq!(decide_exit(&p, &x(), T0 + 8_000).unwrap().0, SellReason::TrailingStop);
    }

    #[test]
    fn trailing_not_armed_for_small_peaks() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.04, 50_000.0);
        feed(&mut p, T0 + 8_000, 0.99, 50_000.0);
        assert!(decide_exit(&p, &x(), T0 + 8_000).is_none());
    }

    #[test]
    fn rug_on_a_sharp_drop_inside_the_window() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.03, 50_000.0);
        feed(&mut p, T0 + 9_000, 0.70, 50_000.0); // -32 % from the 1.03 high
        let (r, t) = decide_exit(&p, &x(), T0 + 9_000).unwrap();
        assert_eq!(r, SellReason::Rug);
        assert!(t.contains("seguridad"));
    }

    #[test]
    fn rug_on_liquidity_pull_even_if_price_holds() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.0, 50_000.0);
        feed(&mut p, T0 + 7_000, 0.99, 20_000.0); // -60 % liquidity
        let (r, t) = decide_exit(&p, &x(), T0 + 7_000).unwrap();
        assert_eq!(r, SellReason::Rug);
        assert!(t.contains("liquidez"));
    }

    #[test]
    fn slow_bleed_outside_the_window_is_not_a_rug() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 100_000, 0.96, 50_000.0);
        // The 1.0 sample is > 45 s old: only the stop-loss logic applies, and -4 % is inside the band.
        assert!(decide_exit(&p, &x(), T0 + 100_000).is_none());
    }

    #[test]
    fn timeout_when_nothing_happens() {
        let mut p = pos(1.0);
        p.seen_ms = T0 + 900_000; // prices keep arriving, nothing moves
        assert_eq!(decide_exit(&p, &x(), T0 + 901_000).unwrap().0, SellReason::Timeout);
        assert!(decide_exit(&p, &x(), T0 + 600_000).is_none());
    }

    #[test]
    fn stale_price_means_exit_before_any_other_rule() {
        let mut p = pos(1.0);
        feed(&mut p, T0 + 5_000, 1.0, 50_000.0);
        assert!(decide_exit(&p, &x(), T0 + 100_000).is_none()); // 95 s without news: fine
        let (r, t) = decide_exit(&p, &x(), T0 + 5_000 + 181_000).unwrap(); // 3 min 1 s
        assert_eq!(r, SellReason::Stale);
        assert!(t.contains("Sin precio"), "{t}");
        // a fresh quote clears it
        feed(&mut p, T0 + 200_000, 1.0, 50_000.0);
        assert!(decide_exit(&p, &x(), T0 + 210_000).is_none());
    }

    fn quote() -> Quote {
        Quote { coin: pos(1.0).coin, price_usd: 0.01, liquidity_usd: 60_000.0, mcap_usd: 1e5, volume_5m_usd: 5_000.0, change_5m_pct: 12.0, change_1h_pct: 30.0, buys_5m: 100, sells_5m: 80, age_secs: Some(3600), ts_ms: 0 }
    }

    #[test]
    fn pre_buy_filters() {
        let cfg = Config::default();
        assert!(pre_buy_check(&quote(), &cfg).is_ok());
        assert!(pre_buy_check(&Quote { liquidity_usd: 5_000.0, ..quote() }, &cfg).unwrap_err().contains("Liquidez"));
        assert!(pre_buy_check(&Quote { age_secs: Some(10), ..quote() }, &cfg).is_err());
        assert!(pre_buy_check(&Quote { change_5m_pct: 400.0, ..quote() }, &cfg).is_err());
        assert!(pre_buy_check(&Quote { change_5m_pct: -30.0, ..quote() }, &cfg).is_err());
        assert!(pre_buy_check(&Quote { sells_5m: 300, ..quote() }, &cfg).unwrap_err().contains("ventas"));
    }
}
