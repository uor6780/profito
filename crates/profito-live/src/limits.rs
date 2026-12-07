//! The hard limits of live trading, as pure functions so they are easy to test.
//! The AI proposes; this code decides. Every check here runs BEFORE anything is signed.
use profito_config::{LiveCfg, HARD_MAX_SLIPPAGE_BPS};
use profito_core::Urgency;
use profito_solana::JupQuote;
use profito_wallet::tx::pk;
use profito_wallet::SignPolicy;

pub const USDC_MINT: &str = profito_wallet::tx::USDC;
pub const USDC_DECIMALS: u8 = 6;
pub const LAMPORTS_PER_SOL: f64 = 1e9;
/// Network fee of a plain transaction (5000 lamports per signature) plus some room.
const FEE_ROOM_LAMPORTS: u64 = 20_000;
/// Even a sale needs this much SOL for the network fee.
pub const MIN_SOL_TO_SELL_LAMPORTS: u64 = 500_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone)]
pub struct LiveLimits {
    pub cfg: LiveCfg,
}

/// Balances before the swap, in raw units (lamports / token base units).
#[derive(Debug, Clone, Copy, Default)]
pub struct Before {
    pub sol: u64,
    pub token_in: u64,
    pub token_out: u64,
}
/// What the simulation says the balances will be afterwards.
#[derive(Debug, Clone, Copy, Default)]
pub struct After {
    pub sol: Option<u64>,
    pub token_in: Option<u64>,
    pub token_out: Option<u64>,
}

impl LiveLimits {
    pub fn new(cfg: &LiveCfg) -> LiveLimits {
        LiveLimits { cfg: cfg.clone() }
    }

    /// Slippage for this swap. Each retry of a sale tolerates 25 % more than the last, never above the hard ceiling.
    pub fn slippage_bps(&self, side: Side, urgency: Urgency, attempt: u32) -> u32 {
        let base = match (side, urgency) {
            (Side::Buy, _) => self.cfg.buy_slippage_bps,
            (Side::Sell, Urgency::Normal) => self.cfg.sell_slippage_bps,
            (Side::Sell, Urgency::Exit) => self.cfg.exit_slippage_bps,
        };
        let widened = base as u64 * (100 + 25 * attempt as u64) / 100;
        widened.min(HARD_MAX_SLIPPAGE_BPS as u64).min(u32::MAX as u64) as u32
    }

    pub fn max_lamports_per_tx(&self) -> u64 {
        (self.cfg.max_sol_per_tx * LAMPORTS_PER_SOL) as u64
    }
    pub fn min_reserve_lamports(&self) -> u64 {
        (self.cfg.min_sol_reserve * LAMPORTS_PER_SOL) as u64
    }
    fn priority_cap(&self) -> u64 {
        self.cfg.priority_fee_max_lamports + self.cfg.priority_fee_max_lamports / 10
    }

    /// A buy never exceeds `max_usd_per_buy`, whatever the risk level asked for. Rounded down to cents.
    pub fn buy_usd(&self, wanted: f64) -> f64 {
        ((wanted.min(self.cfg.max_usd_per_buy).max(0.0)) * 100.0).floor() / 100.0
    }

    pub fn check_impact(&self, impact: f64) -> Result<(), String> {
        if impact > self.cfg.max_price_impact_pct {
            return Err(format!("Impacto de precio de {:.1} %: por encima del límite de {:.0} %", impact * 100.0, self.cfg.max_price_impact_pct * 100.0));
        }
        Ok(())
    }
    pub fn check_sol_to_buy(&self, lamports: u64) -> Result<(), String> {
        if lamports < self.min_reserve_lamports() {
            return Err(format!("Falta SOL para las comisiones de red: hay {:.4} y se necesitan al menos {:.4}", lamports as f64 / LAMPORTS_PER_SOL, self.cfg.min_sol_reserve));
        }
        Ok(())
    }
    pub fn check_sol_to_sell(&self, lamports: u64) -> Result<(), String> {
        if lamports < MIN_SOL_TO_SELL_LAMPORTS {
            return Err("No hay SOL suficiente para pagar la comisión de red de la venta".into());
        }
        Ok(())
    }
    /// The slippage Jupiter applied must be the one we asked for (a service must not silently widen it).
    pub fn check_quote(&self, q: &JupQuote, asked_bps: u32) -> Result<(), String> {
        if q.slippage_bps > asked_bps.min(HARD_MAX_SLIPPAGE_BPS) {
            return Err(format!("Jupiter devolvió un deslizamiento de {} bps, más del pedido ({} bps)", q.slippage_bps, asked_bps));
        }
        if q.min_out > q.out_amount {
            return Err("Cotización incoherente".into());
        }
        Ok(())
    }

    /// What the signing guard allows for a swap.
    pub fn policy(&self) -> SignPolicy {
        let mut p = SignPolicy::swap(self.max_lamports_per_tx(), self.priority_cap());
        for extra in &self.cfg.extra_allowed_programs {
            if let Ok(k) = pk(extra) {
                p.allowed_programs.push(k);
            }
        }
        p
    }

    /// Compares the simulated outcome with what we asked for: the swap must only spend what the quote says, from OUR
    /// accounts, and pay at least the minimum into OUR account. This catches a swap transaction that is well formed
    /// but routes the money elsewhere.
    pub fn check_effects(&self, q: &JupQuote, before: &Before, after: &After) -> Result<(), String> {
        let sol_after = after.sol.ok_or("La simulación no devolvió el saldo de SOL")?;
        let sol_spent = before.sol.saturating_sub(sol_after);
        let sol_cap = self.max_lamports_per_tx() + self.priority_cap() + FEE_ROOM_LAMPORTS;
        if sol_spent > sol_cap {
            return Err(format!("La operación gastaría {:.4} SOL, por encima del límite de {:.4}", sol_spent as f64 / LAMPORTS_PER_SOL, sol_cap as f64 / LAMPORTS_PER_SOL));
        }
        let in_after = after.token_in.unwrap_or(0);
        let spent = before.token_in.saturating_sub(in_after);
        if spent > q.in_amount {
            return Err(format!("La operación gastaría {spent} unidades, más de las {} cotizadas", q.in_amount));
        }
        let out_after = after.token_out.ok_or("La simulación no devolvió la cuenta de destino")?;
        let got = out_after.saturating_sub(before.token_out);
        if got < q.min_out {
            return Err(format!("Recibirías {got} unidades, menos del mínimo cotizado ({})", q.min_out));
        }
        Ok(())
    }
}

/// USD -> USDC base units (6 decimals), rounded down.
pub fn usd_to_raw(usd: f64) -> u64 {
    (usd.max(0.0) * 10f64.powi(USDC_DECIMALS as i32)).floor() as u64
}
pub fn raw_to_usd(raw: u64) -> f64 {
    raw as f64 / 10f64.powi(USDC_DECIMALS as i32)
}
pub fn raw_to_ui(raw: u64, decimals: u8) -> f64 {
    raw as f64 / 10f64.powi(decimals as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lim() -> LiveLimits {
        LiveLimits::new(&LiveCfg::default())
    }
    fn quote(in_amount: u64, out: u64, min_out: u64, slip: u32) -> JupQuote {
        profito_solana::jupiter::parse_quote(json!({"inputMint": "A", "outputMint": "B", "inAmount": in_amount.to_string(), "outAmount": out.to_string(), "otherAmountThreshold": min_out.to_string(), "slippageBps": slip, "priceImpactPct": "0.01"})).unwrap()
    }

    #[test]
    fn slippage_is_per_situation_widens_on_retry_and_never_passes_the_ceiling() {
        let l = lim();
        assert_eq!(l.slippage_bps(Side::Buy, Urgency::Normal, 0), 300);
        assert_eq!(l.slippage_bps(Side::Sell, Urgency::Normal, 0), 500);
        assert_eq!(l.slippage_bps(Side::Sell, Urgency::Exit, 0), 1500);
        assert_eq!(l.slippage_bps(Side::Sell, Urgency::Normal, 2), 750);
        assert_eq!(l.slippage_bps(Side::Sell, Urgency::Exit, 10), HARD_MAX_SLIPPAGE_BPS);
        let c = LiveCfg { exit_slippage_bps: u32::MAX, ..Default::default() };
        let _ = (); // even a corrupted value cannot pass the ceiling
        assert_eq!(LiveLimits::new(&c).slippage_bps(Side::Sell, Urgency::Exit, 0), HARD_MAX_SLIPPAGE_BPS);
    }

    #[test]
    fn buys_are_capped_in_usd_and_rounded_down() {
        let l = lim();
        assert_eq!(l.buy_usd(200.0), 200.0);
        assert_eq!(l.buy_usd(5_000.0), 500.0);
        assert_eq!(l.buy_usd(33.339), 33.33);
        assert_eq!(l.buy_usd(-1.0), 0.0);
        assert_eq!(usd_to_raw(33.33), 33_330_000);
        assert_eq!(usd_to_raw(0.0000019), 1);
    }

    #[test]
    fn price_impact_and_sol_reserve_checks() {
        let l = lim();
        assert!(l.check_impact(0.05).is_ok());
        assert!(l.check_impact(0.09).unwrap_err().contains("límite"));
        assert!(l.check_sol_to_buy(20_000_000).is_ok());
        assert!(l.check_sol_to_buy(5_000_000).unwrap_err().contains("SOL"));
        assert!(l.check_sol_to_sell(600_000).is_ok());
        assert!(l.check_sol_to_sell(100).is_err());
    }

    #[test]
    fn jupiter_may_not_widen_the_slippage_we_asked_for() {
        let l = lim();
        assert!(l.check_quote(&quote(1_000_000, 100, 97, 300), 300).is_ok());
        assert!(l.check_quote(&quote(1_000_000, 100, 97, 900), 300).is_err());
        assert!(l.check_quote(&quote(1_000_000, 100, 120, 300), 300).is_err());
    }

    #[test]
    fn the_policy_caps_sol_out_and_priority_fee_from_config() {
        let p = lim().policy();
        assert_eq!(p.max_lamports_out, 100_000_000); // 0.1 SOL
        assert_eq!(p.max_priority_lamports, 5_500); // 5k (default) + 10 %
        assert!(p.token_transfer_dests.is_none(), "swaps never transfer tokens");
        let c = LiveCfg { extra_allowed_programs: vec![profito_wallet::tx::WSOL.into(), "garbage".into()], ..Default::default() };
        assert_eq!(LiveLimits::new(&c).policy().allowed_programs.len(), p.allowed_programs.len() + 1);
    }

    #[test]
    fn simulated_effects_must_match_the_quote() {
        let l = lim();
        let q = quote(50_000_000, 900_000_000, 870_000_000, 300);
        let before = Before { sol: 1_000_000_000, token_in: 80_000_000, token_out: 0 };
        let good = After { sol: Some(997_000_000), token_in: Some(30_000_000), token_out: Some(890_000_000) };
        assert!(l.check_effects(&q, &before, &good).is_ok());
        // money goes elsewhere: nothing arrives in our account
        assert!(l.check_effects(&q, &before, &After { token_out: Some(0), ..good }).unwrap_err().contains("mínimo"));
        // more of our tokens leave than the quote says
        assert!(l.check_effects(&q, &before, &After { token_in: Some(10_000_000), ..good }).unwrap_err().contains("más de las"));
        // SOL drained
        assert!(l.check_effects(&q, &before, &After { sol: Some(500_000_000), ..good }).unwrap_err().contains("SOL"));
        // missing data in the simulation is a refusal, not a pass
        assert!(l.check_effects(&q, &before, &After { sol: None, ..good }).is_err());
        assert!(l.check_effects(&q, &before, &After { token_out: None, ..good }).is_err());
    }
}
