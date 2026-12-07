//! Runs the agents as separate tokio tasks around the shared `Hub`:
//! ticker (1 s) · price poller · buyer · manager 1 (· manager 2 when open volume passes the threshold).
use crate::strategy::{Action, ManagerStrategy, Order, Strategy};
use profito_config::RiskLevel;
use profito_core::hub::info_row;
use profito_core::{now_ms, Broker, BuyOrder, CalloutSource, Callout, FeedRow, Hub, MarketData, Ms, PaperExec, Position, Quote, SellOrder, SellReason, Urgency};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

const OFFLINE_AFTER_FAILURES: u32 = 3;
/// After a failed sale the managers wait this long before trying the same coin again.
const SELL_RETRY_COOLDOWN_MS: Ms = 20_000;

struct Inner {
    hub: Arc<Hub>,
    market: Arc<dyn MarketData>,
    broker: Arc<dyn Broker>,
    failures: AtomicU32,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Positions being sold right now (a live sale takes seconds: never sell twice).
    inflight: Mutex<HashSet<u64>>,
    retry_at: Mutex<HashMap<u64, Ms>>,
}

/// Why a manual sale did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SellError {
    NotFound,
    /// Already being sold.
    Busy,
    Failed(String),
}
impl std::fmt::Display for SellError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SellError::NotFound => write!(f, "no such open coin"),
            SellError::Busy => write!(f, "this coin is already being sold"),
            SellError::Failed(e) => write!(f, "{e}"),
        }
    }
}

/// Handle used by the API layer (pause, sell, risk level). Cheap to clone.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

impl Engine {
    /// Paper mode: spawns every task and returns immediately.
    pub fn start(hub: Arc<Hub>, market: Arc<dyn MarketData>, source: Box<dyn CalloutSource>, buyer: Box<dyn Strategy>) -> Engine {
        let broker: Arc<dyn Broker> = Arc::new(PaperExec(hub.broker()));
        Engine::start_with(hub, market, source, buyer, broker)
    }

    /// Any broker (paper or live).
    pub fn start_with(hub: Arc<Hub>, market: Arc<dyn MarketData>, source: Box<dyn CalloutSource>, buyer: Box<dyn Strategy>, broker: Arc<dyn Broker>) -> Engine {
        let second = hub.snapshot().status.m2; // restored from the database
        let e = Engine(Arc::new(Inner { hub, market, broker, failures: AtomicU32::new(0), tasks: Mutex::new(vec![]), inflight: Mutex::new(HashSet::new()), retry_at: Mutex::new(HashMap::new()) }));
        e.spawn(e.clone().ticker());
        e.spawn(e.clone().poller());
        e.spawn(e.clone().buyer_loop(source, buyer));
        e.spawn(e.clone().manager_loop(1));
        if second {
            e.spawn(e.clone().manager_loop(2));
        }
        e
    }
    pub fn broker(&self) -> &Arc<dyn Broker> {
        &self.0.broker
    }
    /// Current quotes from the data source (used by the API to price SOL).
    pub async fn quotes(&self, mints: &[String]) -> Vec<Quote> {
        tokio::time::timeout(Duration::from_secs(4), self.0.market.quotes(mints)).await.ok().and_then(|r| r.ok()).unwrap_or_default()
    }

    fn spawn(&self, f: impl std::future::Future<Output = ()> + Send + 'static) {
        let h = tokio::spawn(f);
        self.0.tasks.lock().unwrap_or_else(|e| e.into_inner()).push(h);
    }
    pub fn hub(&self) -> &Arc<Hub> {
        &self.0.hub
    }
    pub fn shutdown(&self) {
        for t in self.0.tasks.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            t.abort();
        }
    }

    // ───────── controls (called by the API) ─────────
    pub fn pause(&self) {
        self.0.hub.set_paused(true);
    }
    pub fn resume(&self) {
        self.0.hub.set_paused(false);
    }
    pub fn set_level(&self, l: RiskLevel) {
        self.0.hub.set_level(l);
    }
    /// Per-coin "Vender". In live mode this signs and sends a real swap, so it can fail with a reason.
    pub async fn sell(&self, id: u64) -> Result<(), SellError> {
        let Some(p) = self.0.hub.position(id) else { return Err(SellError::NotFound) };
        // Best effort: a fresher price than the last poll.
        if let Ok(Ok(q)) = tokio::time::timeout(Duration::from_secs(3), self.0.market.quotes(std::slice::from_ref(&p.coin.mint))).await {
            self.0.hub.apply_quotes(&q);
        }
        self.exit(id, SellReason::Manual, "Vendida por ti").await
    }
    /// "Vender todo": pauses the agents, then sells every open coin one by one. Returns how many were sold.
    pub async fn sell_all(&self) -> usize {
        self.pause();
        let mut n = 0;
        for p in self.0.hub.positions() {
            if self.sell(p.id).await.is_ok() {
                n += 1;
            }
        }
        n
    }

    /// The one place a position is sold: through the broker, once at a time per coin.
    async fn exit(&self, id: u64, reason: SellReason, text: &str) -> Result<(), SellError> {
        if !self.0.inflight.lock().unwrap_or_else(|e| e.into_inner()).insert(id) {
            return Err(SellError::Busy);
        }
        let r = self.exit_inner(id, reason, text).await;
        self.0.inflight.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        match &r {
            Err(SellError::Failed(_)) => {
                self.0.retry_at.lock().unwrap_or_else(|e| e.into_inner()).insert(id, now_ms() + SELL_RETRY_COOLDOWN_MS);
            }
            _ => {
                self.0.retry_at.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            }
        }
        r
    }
    async fn exit_inner(&self, id: u64, reason: SellReason, text: &str) -> Result<(), SellError> {
        let hub = &self.0.hub;
        let p = hub.position(id).ok_or(SellError::NotFound)?;
        let cfg = hub.cfg();
        // A coin that vanished from the data source is closed at its last price minus a penalty (paper); live asks the market.
        let price = if reason == SellReason::Stale && !hub.ctx().live { p.last_price * (1.0 - cfg.paper.stale_exit_penalty_pct) } else { p.last_price };
        let urgency = match reason {
            SellReason::Rug | SellReason::Stale | SellReason::StopLoss | SellReason::Manual => Urgency::Exit,
            _ => Urgency::Normal,
        };
        let order = SellOrder { coin: p.coin.clone(), qty: p.qty, price_usd: price, liquidity_usd: p.liquidity_usd, urgency };
        match self.0.broker.sell(&order).await {
            Ok(fill) => {
                hub.close_filled(id, reason, text, &fill).map(|_| ()).ok_or(SellError::NotFound)
            }
            Err(e) => {
                let agent = if p.mgr == 0 { "buyer".to_string() } else { format!("m{}", p.mgr) };
                hub.push_feed(FeedRow { agent, kind: "info".into(), coin: Some(p.coin.clone()), title: Some(format!("No pudo vender {}", p.coin.symbol)), sub: format!("{e} · lo reintentaré"), ..Default::default() });
                Err(SellError::Failed(e.to_string()))
            }
        }
    }

    // ───────── tasks ─────────
    async fn ticker(self) {
        let mut iv = tokio::time::interval(Duration::from_secs(1));
        loop {
            iv.tick().await;
            self.0.hub.tick();
        }
    }

    fn note_market(&self, ok: bool) {
        let hub = &self.0.hub;
        if ok {
            self.0.failures.store(0, Ordering::Relaxed);
            if hub.set_offline(false) {
                hub.push_feed(info_row("buyer", "Mercado de vuelta", "Vuelven los precios: se reanudan las compras"));
            }
        } else if self.0.failures.fetch_add(1, Ordering::Relaxed) + 1 == OFFLINE_AFTER_FAILURES && hub.set_offline(true) {
            hub.push_feed(info_row("buyer", "Sin precios", "No llegan datos de mercado: no compraremos hasta que vuelvan"));
        }
    }

    async fn poller(self) {
        let poll = Duration::from_millis(self.0.hub.cfg().market.poll_ms);
        loop {
            tokio::time::sleep(poll).await;
            let mints = self.0.hub.mints();
            if mints.is_empty() {
                continue;
            }
            match self.0.market.quotes(&mints).await {
                Ok(q) => {
                    self.note_market(true);
                    self.0.hub.apply_quotes(&q);
                    self.0.hub.marks.notify_waiters();
                }
                Err(e) => {
                    tracing::warn!("price refresh failed: {e}");
                    self.note_market(false);
                }
            }
        }
    }

    async fn fetch_quote(&self, c: &Callout) -> Option<Quote> {
        match tokio::time::timeout(Duration::from_secs(6), self.0.market.quotes(std::slice::from_ref(&c.coin.mint))).await {
            Ok(Ok(q)) => {
                self.note_market(true);
                q.into_iter().find(|q| q.coin.mint == c.coin.mint)
            }
            _ => {
                self.note_market(false);
                None
            }
        }
    }

    async fn buyer_loop(self, mut source: Box<dyn CalloutSource>, mut buyer: Box<dyn Strategy>) {
        let hub = self.0.hub.clone();
        while let Some(c) = source.next().await {
            let Some(quote) = self.fetch_quote(&c).await else {
                hub.push_feed(FeedRow { agent: "buyer".into(), kind: "info".into(), coin: Some(c.coin.clone()), title: Some(format!("No compra {}", c.coin.symbol)), sub: "Sin precio fiable ahora mismo".into(), ..Default::default() });
                continue;
            };
            for order in buyer.on_callout(&hub.ctx(), &c, &quote).await {
                match order {
                    Order::Skip { why, .. } if why == profito_core::risk::BuyBlock::Paused.text(0) => hub.push_paused_note(),
                    Order::Skip { quote, why } => {
                        hub.push_feed(FeedRow { agent: "buyer".into(), kind: "info".into(), coin: Some(quote.coin.clone()), title: Some(format!("No compra {}", quote.coin.symbol)), sub: format!("{} · {why}", c.caller.handle), ..Default::default() });
                    }
                    Order::Buy { quote, caller, usd, reason } => {
                        // The hub re-checks every limit: the strategy cannot bypass them.
                        let usd = match hub.check_buy(&quote.coin.mint) {
                            Ok(allowed) => usd.min(allowed),
                            Err((profito_core::risk::BuyBlock::Paused, _)) => {
                                hub.push_paused_note();
                                continue;
                            }
                            Err((b, max)) => {
                                hub.push_feed(FeedRow { agent: "buyer".into(), kind: "info".into(), coin: Some(quote.coin.clone()), title: Some(format!("No compra {}", quote.coin.symbol)), sub: b.text(max), ..Default::default() });
                                continue;
                            }
                        };
                        let order = BuyOrder { coin: quote.coin.clone(), usd, price_usd: quote.price_usd, liquidity_usd: quote.liquidity_usd };
                        let fill = match self.0.broker.buy(&order).await {
                            Ok(f) => f,
                            Err(e) => {
                                hub.push_feed(FeedRow { agent: "buyer".into(), kind: "info".into(), coin: Some(quote.coin.clone()), title: Some(format!("No compra {}", quote.coin.symbol)), sub: e.to_string(), ..Default::default() });
                                continue;
                            }
                        };
                        let p = hub.open_filled(&quote, &caller, &fill);
                        let usd = fill.usd;
                        hub.push_feed(FeedRow {
                            agent: "buyer".into(), kind: "buy".into(), coin: Some(p.coin.clone()), trader: Some(caller.clone()), amount: Some(-usd),
                            sub: format!("Aviso de {} · {} · {reason}", caller.handle, caller.crit), ..Default::default()
                        });
                        let me = self.clone();
                        self.spawn(async move { me.handoff(p).await });
                    }
                }
            }
        }
        hub.push_feed(info_row("buyer", "Sin más avisos", "La fuente de avisos terminó. Los gestores siguen vigilando lo abierto."));
    }

    /// Buyer → manager. Switches the second manager on when open volume passes the threshold.
    async fn handoff(self, p: Position) {
        let hub = &self.0.hub;
        tokio::time::sleep(Duration::from_millis(650)).await;
        if hub.position(p.id).is_none() {
            return;
        }
        if let Some(moved) = hub.needs_second_manager().then(|| hub.activate_second_manager(p.id)).flatten() {
            self.spawn(self.clone().manager_loop(2));
            hub.push_feed(info_row("m2", "Nuevo agente de venta", "Más monedas abiertas: un segundo agente ayuda, sin coste extra"));
            for (i, q) in moved.into_iter().enumerate() {
                tokio::time::sleep(Duration::from_millis(500 + 150 * i as u64)).await;
                hub.flight(&q.coin, 2, Some(1));
                hub.push_feed(FeedRow { agent: "m2".into(), kind: "transfer".into(), coin: Some(q.coin.clone()), from: Some(1), sub: "Pasa del Agente de venta 1 para repartir el trabajo".into(), ..Default::default() });
            }
        }
        let m = hub.pick_manager();
        hub.assign(p.id, m);
        hub.flight(&p.coin, m, None);
        hub.push_feed(FeedRow { agent: "buyer".into(), kind: "handoff".into(), coin: Some(p.coin.clone()), to: Some(m), sub: "La vigilará desde ahora".into(), ..Default::default() });
        tokio::time::sleep(Duration::from_millis(350)).await;
        hub.push_feed(FeedRow { agent: format!("m{m}"), kind: "take".into(), coin: Some(p.coin.clone()), sub: "Vigilará precio y ventas grandes".into(), ..Default::default() });
    }

    async fn manager_loop(self, id: u8) {
        let hub = self.0.hub.clone();
        let mut strat = ManagerStrategy;
        loop {
            // Wake on every price refresh, or at least once a second.
            let _ = tokio::time::timeout(Duration::from_secs(1), hub.marks.notified()).await;
            let ctx = hub.ctx();
            if ctx.offline && !ctx.live {
                continue; // paper: never act on stale prices. Live can still ask Jupiter, which is its own price source.
            }
            for p in hub.positions().into_iter().filter(|p| p.mgr == id) {
                match strat.on_tick(&ctx, &p) {
                    Action::Sell { reason, text } => {
                        let wait = self.0.retry_at.lock().unwrap_or_else(|e| e.into_inner()).get(&p.id).copied().unwrap_or(0);
                        let busy = self.0.inflight.lock().unwrap_or_else(|e| e.into_inner()).contains(&p.id);
                        if busy || ctx.now_ms < wait {
                            continue;
                        }
                        // A sale can take seconds (live): do not stop watching the other coins meanwhile.
                        let me = self.clone();
                        tokio::spawn(async move {
                            let _ = me.exit(p.id, reason, &text).await;
                        });
                    }
                    Action::Hold { note: Some(note) } if ctx.now_ms.saturating_sub(p.last_watch) >= ctx.cfg.agents.watch_row_ms => {
                        hub.touch_watch(p.id, ctx.now_ms);
                        hub.push_feed(FeedRow { agent: format!("m{id}"), kind: "watch".into(), coin: Some(p.coin.clone()), pnl: Some(p.pnl), amount: Some(p.value), sub: note, ..Default::default() });
                    }
                    Action::Hold { .. } => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advisor::RuleAdvisor;
    use crate::strategy::BuyerStrategy;
    use async_trait::async_trait;
    use profito_config::{Caller, Config};
    use profito_core::{now_ms, Coin, Result};
    use std::collections::HashMap;

    /// A market whose prices the test sets by hand.
    #[derive(Default)]
    struct Scripted(Mutex<HashMap<String, (f64, f64)>>);
    impl Scripted {
        fn set(&self, sym: &str, price: f64, liq: f64) {
            self.0.lock().unwrap().insert(format!("M_{sym}"), (price, liq));
        }
        fn remove(&self, sym: &str) {
            self.0.lock().unwrap().remove(&format!("M_{sym}"));
        }
    }
    fn coin(sym: &str) -> Coin {
        Coin { mint: format!("M_{sym}"), symbol: sym.into(), name: sym.into(), logo: "x.svg".into() }
    }
    #[async_trait]
    impl MarketData for Scripted {
        fn name(&self) -> &str { "scripted" }
        async fn quotes(&self, mints: &[String]) -> Result<Vec<Quote>> {
            let m = self.0.lock().unwrap();
            Ok(mints.iter().filter_map(|k| m.get(k).map(|(p, l)| Quote {
                coin: coin(k.trim_start_matches("M_")), price_usd: *p, liquidity_usd: *l, mcap_usd: p * 1e6, volume_5m_usd: 1000.0,
                change_5m_pct: 5.0, change_1h_pct: 10.0, buys_5m: 100, sells_5m: 80, age_secs: Some(3600), ts_ms: now_ms(),
            })).collect())
        }
        async fn discover(&self, _: usize) -> Result<Vec<Quote>> { Ok(vec![]) }
    }
    struct Queue(Vec<Callout>);
    #[async_trait]
    impl CalloutSource for Queue {
        fn name(&self) -> &str { "queue" }
        async fn next(&mut self) -> Option<Callout> {
            if self.0.is_empty() { std::future::pending().await } else { Some(self.0.remove(0)) }
        }
    }
    fn callout(sym: &str) -> Callout {
        Callout { coin: coin(sym), caller: Caller { id: "kofi-mensah".into(), handle: "@kofi".into(), crit: "482 k seguidores".into(), ..Default::default() }, ts_ms: now_ms() }
    }
    async fn until(what: &str, mut f: impl FnMut() -> bool) {
        for _ in 0..200 {
            if f() { return; }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("timed out waiting for: {what}");
    }
    fn setup(calls: Vec<Callout>) -> (Engine, Arc<Scripted>) {
        setup_with(calls, |_| {})
    }
    fn setup_with(calls: Vec<Callout>, tweak: impl FnOnce(&mut Config)) -> (Engine, Arc<Scripted>) {
        let mut cfg = Config::default();
        cfg.market.poll_ms = 40;
        cfg.agents.watch_row_ms = 100;
        tweak(&mut cfg);
        let hub = Hub::new(cfg);
        let m = Arc::new(Scripted::default());
        for s in ["AAA", "BBB", "CCC"] { m.set(s, 0.01, 100_000.0); }
        let e = Engine::start(hub, m.clone(), Box::new(Queue(calls)), Box::new(BuyerStrategy::new(Arc::new(RuleAdvisor))));
        (e, m)
    }

    #[tokio::test]
    async fn callout_buy_handoff_take_profit() {
        let (e, m) = setup(vec![callout("AAA")]);
        let hub = e.hub().clone();
        until("buy + handoff", || hub.positions().first().is_some_and(|p| p.mgr == 1)).await;
        let p = hub.positions().remove(0);
        assert!((p.cost - 200.0).abs() < 0.01, "Medio = 20 % of 1000, got {}", p.cost);
        m.set("AAA", 0.0116, 100_000.0); // +16 % > take profit
        until("take profit", || hub.snapshot().closed.len() == 1).await;
        let s = hub.snapshot();
        assert_eq!(s.closed[0].reason, SellReason::TakeProfit);
        assert!(s.closed[0].usd > 0.0);
        assert!(s.feed.iter().any(|r| r.kind == "buy" && r.sub.contains("@kofi")));
        assert!(s.feed.iter().any(|r| r.kind == "sell" && r.sub.contains("objetivo")));
        e.shutdown();
    }

    #[tokio::test]
    async fn rug_is_sold_for_safety() {
        let (e, m) = setup(vec![callout("BBB")]);
        let hub = e.hub().clone();
        until("bought", || hub.positions().first().is_some_and(|p| p.mgr == 1)).await;
        tokio::time::sleep(Duration::from_millis(120)).await;
        m.set("BBB", 0.0060, 3_000.0); // -40 %, liquidity pulled
        until("rug exit", || hub.snapshot().closed.len() == 1).await;
        let t = hub.snapshot().closed.remove(0);
        assert!(t.rug && t.usd < 0.0);
        e.shutdown();
    }

    #[tokio::test]
    async fn a_coin_that_vanishes_from_the_data_source_is_closed_with_a_penalty() {
        // stale after 0.3 s without a quote; paper penalty 20 % on top of the usual friction
        let (e, m) = setup_with(vec![callout("AAA")], |c| c.risk.stale_exit_mins = 0.005);
        let hub = e.hub().clone();
        until("bought", || hub.positions().first().is_some_and(|p| p.mgr == 1)).await;
        m.remove("AAA"); // the token disappears from DexScreener
        until("stale exit", || hub.snapshot().closed.len() == 1).await;
        let t = hub.snapshot().closed.remove(0);
        assert_eq!(t.reason, SellReason::Stale);
        // 200 spent; friction ~5 % plus the 20 % penalty: proceeds well under 160
        assert!(t.proceeds < 160.0 && t.proceeds > 100.0, "proceeds {}", t.proceeds);
        assert!(hub.snapshot().feed.iter().any(|r| r.kind == "sell" && r.sub.contains("Sin precio")));
        e.shutdown();
    }

    #[tokio::test]
    async fn a_failing_broker_leaves_the_position_open_and_says_why() {
        use profito_core::{BrokerError, Fill, Mode};
        struct Broken;
        #[async_trait]
        impl Broker for Broken {
            fn mode(&self) -> Mode { Mode::Paper }
            async fn buy(&self, o: &BuyOrder) -> std::result::Result<Fill, BrokerError> { Ok(Fill { qty: o.usd / o.price_usd, usd: o.usd, ..Default::default() }) }
            async fn sell(&self, _: &SellOrder) -> std::result::Result<Fill, BrokerError> { Err(BrokerError::Failed("sin ruta".into())) }
        }
        let mut cfg = Config::default();
        cfg.market.poll_ms = 40;
        let hub = Hub::new(cfg);
        let m = Arc::new(Scripted::default());
        m.set("AAA", 0.01, 100_000.0);
        let e = Engine::start_with(hub, m.clone(), Box::new(Queue(vec![callout("AAA")])), Box::new(BuyerStrategy::new(Arc::new(RuleAdvisor))), Arc::new(Broken));
        let hub = e.hub().clone();
        until("bought", || hub.positions().first().is_some_and(|p| p.mgr == 1)).await;
        let id = hub.positions()[0].id;
        assert!(matches!(e.sell(id).await, Err(SellError::Failed(_))));
        assert_eq!(hub.positions().len(), 1, "a failed sale must not close the position");
        assert!(hub.snapshot().feed.iter().any(|r| r.title.as_deref().is_some_and(|t| t.contains("No pudo vender")) && r.sub.contains("sin ruta")));
        e.shutdown();
    }

    #[tokio::test]
    async fn second_manager_spawns_above_threshold() {
        let (e, _m) = setup(vec![callout("AAA"), callout("BBB")]);
        let hub = e.hub().clone();
        // 200 + ~160 (20 % of the reduced total) > 250 USD open
        until("two coins", || hub.positions().len() == 2).await;
        until("m2 on", || hub.snapshot().status.m2).await;
        until("both assigned", || hub.positions().iter().all(|p| p.mgr != 0)).await;
        assert!(hub.positions().iter().any(|p| p.mgr == 2));
        e.shutdown();
    }

    #[tokio::test]
    async fn pause_blocks_buys_and_sell_all_closes_everything() {
        let (e, _m) = setup(vec![callout("AAA")]);
        let hub = e.hub().clone();
        until("bought", || hub.positions().first().is_some_and(|p| p.mgr == 1)).await;
        e.pause();
        assert!(hub.check_buy("M_CCC").is_err());
        let n = e.sell_all().await;
        assert_eq!(n, 1);
        assert!(hub.positions().is_empty());
        let t = hub.snapshot().closed.remove(0);
        assert!(t.manual && t.usd < 0.0, "selling right after buying pays the friction");
        assert_eq!(e.sell(999).await, Err(SellError::NotFound));
        e.shutdown();
    }

    #[tokio::test]
    async fn skipped_callouts_explain_why() {
        let (e, m) = setup(vec![callout("CCC")]);
        m.set("CCC", 0.01, 2_000.0); // pool too thin
        let hub = e.hub().clone();
        until("skip row", || hub.snapshot().feed.iter().any(|r| r.kind == "info" && r.sub.contains("Liquidez"))).await;
        assert!(hub.positions().is_empty());
        e.shutdown();
    }

    #[tokio::test]
    async fn a_coin_that_fails_the_on_chain_safety_check_is_not_bought_and_says_why() {
        use profito_core::TokenSafety;
        struct Verdicts;
        #[async_trait]
        impl TokenSafety for Verdicts {
            async fn check(&self, _: &Config, mint: &str) -> std::result::Result<(), String> {
                if mint == "M_BBB" { Err("El creador aún puede emitir más monedas (autoridad de emisión activa)".into()) } else { Ok(()) }
            }
        }
        let mut cfg = Config::default();
        cfg.market.poll_ms = 40;
        let hub = Hub::new(cfg);
        let m = Arc::new(Scripted::default());
        for s in ["AAA", "BBB"] { m.set(s, 0.01, 100_000.0); }
        let buyer = BuyerStrategy::new(Arc::new(RuleAdvisor)).with_safety(Arc::new(Verdicts));
        let e = Engine::start(hub, m, Box::new(Queue(vec![callout("BBB"), callout("AAA")])), Box::new(buyer));
        let hub = e.hub().clone();
        until("the safe coin is bought", || hub.positions().len() == 1).await;
        assert_eq!(hub.positions()[0].coin.symbol, "AAA");
        assert!(hub.snapshot().feed.iter().any(|r| r.kind == "info" && r.sub.contains("emitir")), "the skip row names the reason");
        e.shutdown();
    }
}
