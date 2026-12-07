//! The plug-in surface. A strategy sees a read-only `Ctx` and answers with orders / actions;
//! the engine executes them (so strategies cannot bypass the limits).
use crate::advisor::Advisor;
use crate::diversity::Diversity;
use crate::rules::{decide_exit, exit_cfg, pre_buy_check, watch_note};
use async_trait::async_trait;
use profito_config::Caller;
use profito_core::risk::{self, BuyCheck};
use profito_core::{Callout, Ctx, Position, Quote, SellReason, TokenSafety};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum Order {
    Buy { quote: Quote, caller: Caller, usd: f64, reason: String },
    /// A callout we looked at and decided not to follow (shown in the feed with the reason).
    Skip { quote: Quote, why: String },
}

#[derive(Debug, Clone)]
pub enum Action {
    Hold { note: Option<String> },
    Sell { reason: SellReason, text: String },
}

#[async_trait]
pub trait Strategy: Send {
    fn name(&self) -> &str;
    /// A big trader called a coin. `quote` is a fresh price for it.
    async fn on_callout(&mut self, ctx: &Ctx, callout: &Callout, quote: &Quote) -> Vec<Order>;
    /// Evaluate one held position.
    fn on_tick(&mut self, ctx: &Ctx, position: &Position) -> Action;
}

/// The buyer: hard limits first (free), then the advisor (Typesafe or rule).
pub struct BuyerStrategy {
    advisor: Arc<dyn Advisor>,
    safety: Option<Arc<dyn TokenSafety>>,
    diversity: Option<Arc<Diversity>>,
}
impl BuyerStrategy {
    pub fn new(advisor: Arc<dyn Advisor>) -> Self {
        Self { advisor, safety: None, diversity: None }
    }
    /// Free on-chain anti-rug checks (mint/freeze authority, holder concentration) before every buy.
    pub fn with_safety(mut self, s: Arc<dyn TokenSafety>) -> Self {
        self.safety = Some(s);
        self
    }
    /// Per-install size jitter.
    pub fn with_diversity(mut self, d: Arc<Diversity>) -> Self {
        self.diversity = Some(d);
        self
    }
    pub fn advisor_name(&self) -> String {
        self.advisor.name()
    }
}

#[async_trait]
impl Strategy for BuyerStrategy {
    fn name(&self) -> &str {
        "buyer"
    }
    async fn on_callout(&mut self, ctx: &Ctx, c: &Callout, quote: &Quote) -> Vec<Order> {
        let max_coins = ctx.cfg.max_coins(ctx.level);
        let usd = match risk::check_buy(&BuyCheck {
            pct: ctx.cfg.buy_pct(ctx.level),
            max_coins,
            open_positions: ctx.open_positions,
            holds_coin: ctx.holds.contains(&c.coin.mint),
            equity: ctx.equity,
            cash: ctx.cash,
            paused: ctx.paused,
            offline: ctx.offline,
            day_stopped: ctx.day_stopped,
        }) {
            Ok(usd) => usd,
            Err(b) => return vec![Order::Skip { quote: quote.clone(), why: b.text(max_coins) }],
        };
        // Cheap data first (DexScreener liquidity, age, momentum), then the on-chain checks, then the AI: each step costs more.
        if let Err(why) = pre_buy_check(quote, &ctx.cfg) {
            return vec![Order::Skip { quote: quote.clone(), why }];
        }
        if let Some(s) = &self.safety {
            if let Err(why) = s.check(&ctx.cfg, &c.coin.mint).await {
                return vec![Order::Skip { quote: quote.clone(), why }];
            }
        }
        let v = self.advisor.judge(&ctx.cfg, quote, &c.caller).await;
        if !v.buy {
            return vec![Order::Skip { quote: quote.clone(), why: v.reason }];
        }
        let usd = self.diversity.as_ref().map_or(usd, |d| d.size(usd, &ctx.cfg.diversity));
        vec![Order::Buy { quote: quote.clone(), caller: c.caller.clone(), usd, reason: v.reason }]
    }
    fn on_tick(&mut self, _: &Ctx, _: &Position) -> Action {
        Action::Hold { note: None }
    }
}

/// A manager: sells by rule. The same logic serves manager 1 and 2.
pub struct ManagerStrategy;

#[async_trait]
impl Strategy for ManagerStrategy {
    fn name(&self) -> &str {
        "manager"
    }
    async fn on_callout(&mut self, _: &Ctx, _: &Callout, _: &Quote) -> Vec<Order> {
        vec![]
    }
    fn on_tick(&mut self, ctx: &Ctx, p: &Position) -> Action {
        match decide_exit(p, &exit_cfg(&ctx.cfg, ctx.level), ctx.now_ms) {
            Some((reason, text)) => Action::Sell { reason, text },
            None => Action::Hold { note: Some(watch_note(p)) },
        }
    }
}
