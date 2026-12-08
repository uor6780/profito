//! The Hub owns the whole paper-trading state (cash, positions, trades, feed, equity candles)
//! and broadcasts every change as an `Event`. Critical sections are short and never `await`.
use crate::broker::{Fill, Mode, PaperBroker};
use crate::risk::{self, BuyBlock, BuyCheck};
use crate::types::*;
use profito_config::{Caller, Config, RiskLevel};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::{broadcast, Notify};

const DAY_MS: u64 = 86_400_000;
const MAX_FEED: usize = 80;
const MAX_CLOSED: usize = 500;
const MAX_MARKERS: usize = 600;
const MAX_CANDLES: usize = 20 * 1440;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub paused: bool,
    pub risk: String,
    pub m2: bool,
    pub offline: bool,
    /// Daily stop reached: the buyer is done for today.
    pub cancelled: bool,
    pub cash: f64,
    pub equity: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub mode: String,
    pub market: String,
    pub advisor: String,
    pub callouts: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskRow {
    pub name: String,
    pub pct: f64,
    pub coins: u32,
    /// Daily stop (fraction of the day's start).
    pub stop: f64,
    /// Per-coin stop loss (fraction below the entry price).
    pub loss: f64,
    /// Take profit (fraction above the entry price; the same for every level).
    pub tp: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub meta: Meta,
    pub status: Status,
    pub start_cash: f64,
    pub thresh: f64,
    pub risk_table: HashMap<String, RiskRow>,
    pub positions: Vec<Position>,
    pub closed: Vec<ClosedTrade>,
    pub feed: Vec<FeedRow>,
    pub base: Vec<Candle>,
    pub markers: Vec<Marker>,
    pub now: Ms,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum Event {
    Snapshot { snapshot: Box<Snapshot> },
    Feed { row: FeedRow },
    Tick { ts: Ms, eq: f64, cash: f64, v: f64, positions: Vec<Position> },
    Trade { trade: ClosedTrade },
    Status { status: Status },
    Flight { coin: Coin, to: u8, from: Option<u8> },
    Marker { marker: Marker },
}

/// What survives a restart (the lists — trades, feed, candles, markers — are stored row by row).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedState {
    pub start_cash: f64,
    pub cash: f64,
    pub positions: Vec<Position>,
    pub uid: u64,
    pub day: u64,
    pub day_start_eq: f64,
    pub paused: bool,
    pub level: RiskLevel,
    pub m2: bool,
}

/// Everything read back from the database for one mode, newest first for the lists.
#[derive(Debug, Clone, Default)]
pub struct Restored {
    pub state: Option<PersistedState>,
    pub closed: Vec<ClosedTrade>,
    pub feed: Vec<FeedRow>,
    /// Oldest first.
    pub candles: Vec<Candle>,
    pub markers: Vec<Marker>,
}

struct State {
    mode: Mode,
    /// True until the first real balance (live) or a restore says otherwise: the baseline can still be rebased.
    fresh: bool,
    cfg: Arc<Config>,
    broker: PaperBroker,
    level: RiskLevel,
    cash: f64,
    start_cash: f64,
    positions: Vec<Position>,
    closed: VecDeque<ClosedTrade>,
    feed: VecDeque<FeedRow>,
    candles: VecDeque<Candle>,
    markers: VecDeque<Marker>,
    paused: bool,
    offline: bool,
    day_stopped: bool,
    m2: bool,
    uid: u64,
    vol_pending: f64,
    day: u64,
    day_start_eq: f64,
    meta: Meta,
}

impl State {
    fn equity(&self) -> f64 {
        self.cash + self.positions.iter().map(|p| p.value).sum::<f64>()
    }
    fn status(&self) -> Status {
        Status { paused: self.paused, risk: self.level.key().into(), m2: self.m2, offline: self.offline, cancelled: self.day_stopped, cash: self.cash, equity: self.equity() }
    }
    fn next_id(&mut self) -> u64 {
        self.uid += 1;
        self.uid
    }
    fn marker(&mut self, coin: &Coin, side: &str, ring: &str, text: String, tx: &broadcast::Sender<Event>) {
        let m = Marker { time: now_ms() as f64 / 1000.0, img: coin.logo.clone(), side: side.into(), ring: ring.into(), text };
        self.markers.push_back(m.clone());
        while self.markers.len() > MAX_MARKERS {
            self.markers.pop_front();
        }
        let _ = tx.send(Event::Marker { marker: m });
    }
    fn feed(&mut self, mut row: FeedRow, tx: &broadcast::Sender<Event>) -> FeedRow {
        row.id = self.next_id();
        if row.ts == 0 {
            row.ts = now_ms();
        }
        self.feed.push_front(row.clone());
        self.feed.truncate(MAX_FEED);
        let _ = tx.send(Event::Feed { row: row.clone() });
        row
    }
}

pub struct Hub {
    st: Mutex<State>,
    tx: broadcast::Sender<Event>,
    /// Pinged after every price refresh so manager tasks re-evaluate straight away.
    pub marks: Notify,
}

pub fn info_row(agent: &str, title: &str, sub: impl Into<String>) -> FeedRow {
    FeedRow { agent: agent.into(), kind: "info".into(), title: Some(title.into()), sub: sub.into(), ..Default::default() }
}

impl Hub {
    /// Paper hub with the configured starting cash.
    pub fn new(cfg: Config) -> Arc<Hub> {
        let start = cfg.paper.starting_cash_usd;
        Hub::with_mode(cfg, Mode::Paper, start)
    }

    /// `start` is the starting cash of the account (paper: configured; live: 0 until the first balance arrives).
    pub fn with_mode(cfg: Config, mode: Mode, start: f64) -> Arc<Hub> {
        let now = now_ms();
        let minute = (now / 60_000 * 60) as i64;
        // Flat history before the first tick: the account really was flat at its starting cash.
        let candles: VecDeque<Candle> = (0..90).map(|i| Candle(minute - (89 - i) * 60, start, start, start, start, 0.0)).collect();
        let (tx, _) = broadcast::channel(2048);
        let level = cfg.risk.level;
        let st = State {
            mode,
            fresh: true,
            broker: PaperBroker::new(&cfg.paper),
            cfg: Arc::new(cfg),
            level,
            cash: start,
            start_cash: start,
            positions: vec![],
            closed: VecDeque::new(),
            feed: VecDeque::new(),
            candles,
            markers: VecDeque::new(),
            paused: false,
            offline: false,
            day_stopped: false,
            m2: false,
            uid: 0,
            vol_pending: 0.0,
            day: now / DAY_MS,
            day_start_eq: start,
            meta: Meta { mode: mode.key().into(), market: String::new(), advisor: String::new(), callouts: String::new() },
        };
        Arc::new(Hub { st: Mutex::new(st), tx, marks: Notify::new() })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }
    pub fn cfg(&self) -> Arc<Config> {
        self.lock().cfg.clone()
    }
    /// Hot reload: swap in new settings. Rules read them on every tick; the paper broker's costs are kept as they were.
    pub fn set_cfg(&self, cfg: Arc<Config>) {
        self.lock().cfg = cfg;
    }
    pub fn broker(&self) -> PaperBroker {
        self.lock().broker
    }
    pub fn set_meta(&self, market: &str, advisor: &str, callouts: &str) {
        let mut s = self.lock();
        s.meta.market = market.into();
        s.meta.advisor = advisor.into();
        s.meta.callouts = callouts.into();
    }

    /// The advisor can change while running (new AI key, spending cap): keep the name shown to new clients current.
    pub fn set_advisor_name(&self, name: &str) {
        let mut s = self.lock();
        if s.meta.advisor != name {
            s.meta.advisor = name.into();
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let s = self.lock();
        let risk_table = RiskLevel::ALL
            .into_iter()
            .map(|l| (l.key().to_string(), RiskRow { name: l.name().into(), pct: s.cfg.buy_pct(l), coins: s.cfg.max_coins(l), stop: s.cfg.daily_stop(l), loss: s.cfg.stop_loss(l), tp: s.cfg.risk.take_profit_pct }))
            .collect();
        Snapshot {
            meta: s.meta.clone(),
            status: s.status(),
            start_cash: s.start_cash,
            thresh: s.cfg.agents.second_manager_threshold_usd,
            risk_table,
            positions: s.positions.clone(),
            closed: s.closed.iter().take(200).cloned().collect(),
            feed: s.feed.iter().cloned().collect(),
            base: s.candles.iter().cloned().collect(),
            markers: s.markers.iter().cloned().collect(),
            now: now_ms(),
        }
    }

    pub fn ctx(&self) -> Ctx {
        let s = self.lock();
        Ctx {
            now_ms: now_ms(),
            cfg: s.cfg.clone(),
            level: s.level,
            equity: s.equity(),
            cash: s.cash,
            open_positions: s.positions.len(),
            holds: s.positions.iter().map(|p| p.coin.mint.clone()).collect(),
            paused: s.paused,
            offline: s.offline,
            day_stopped: s.day_stopped,
            live: s.mode == Mode::Live,
        }
    }

    /// No history yet (nothing restored, no live balance adopted).
    pub fn is_fresh(&self) -> bool {
        self.lock().fresh
    }

    pub fn mode(&self) -> Mode {
        self.lock().mode
    }

    pub fn push_feed(&self, row: FeedRow) -> FeedRow {
        let mut s = self.lock();
        let tx = self.tx.clone();
        s.feed(row, &tx)
    }

    /// While the agents are paused every callout would add a "Not buying" row; keep a single "Paused" note instead.
    pub fn push_paused_note(&self) {
        let mut s = self.lock();
        if s.feed.front().is_some_and(|r| r.kind == "info" && r.title.as_deref() == Some("Paused")) {
            return;
        }
        let tx = self.tx.clone();
        s.feed(info_row("buyer", "Paused", "I will not buy anything new until you resume. Open coins are still watched"), &tx);
    }

    pub fn flight(&self, coin: &Coin, to: u8, from: Option<u8>) {
        let _ = self.tx.send(Event::Flight { coin: coin.clone(), to, from });
    }

    /// All hard limits in one call: Ok(usd to spend) or why not.
    pub fn check_buy(&self, mint: &str) -> Result<f64, (BuyBlock, u32)> {
        let s = self.lock();
        let max_coins = s.cfg.max_coins(s.level);
        risk::check_buy(&BuyCheck {
            pct: s.cfg.buy_pct(s.level),
            max_coins,
            open_positions: s.positions.len(),
            holds_coin: s.positions.iter().any(|p| p.coin.mint == mint),
            equity: s.equity(),
            cash: s.cash,
            paused: s.paused,
            offline: s.offline,
            day_stopped: s.day_stopped,
        })
        .map_err(|b| (b, max_coins))
    }

    /// Paper buy at the quote (fee + slippage applied). Returns the new position.
    pub fn open(&self, q: &Quote, caller: &Caller, usd: f64) -> Position {
        let f = { let s = self.lock(); let b = s.broker.buy(usd, q.price_usd, q.liquidity_usd); Fill { qty: b.qty, usd, fee_usd: b.fee_usd, tx: None, cash_after: None } };
        self.open_filled(q, caller, &f)
    }

    /// Books a buy that a broker already executed (paper or live). `fill.usd` is what left the account.
    pub fn open_filled(&self, q: &Quote, caller: &Caller, fill: &Fill) -> Position {
        let mut s = self.lock();
        let now = now_ms();
        let usd = fill.usd;
        let value = s.broker.exit_value(fill.qty, q.price_usd, q.liquidity_usd);
        let id = s.next_id();
        let p = Position {
            id,
            coin: q.coin.clone(),
            trader: caller.clone(),
            cost: usd,
            qty: fill.qty,
            entry_price: q.price_usd,
            peak_price: q.price_usd,
            last_price: q.price_usd,
            liquidity_usd: q.liquidity_usd,
            value,
            pnl: if usd > 0.0 { value / usd - 1.0 } else { 0.0 },
            mc0: q.mcap_usd,
            mc: q.mcap_usd,
            born_at: now,
            mgr: 0,
            buy_tx: fill.tx.clone(),
            samples: VecDeque::from([Sample { ts: now, price: q.price_usd, liquidity: q.liquidity_usd }]),
            last_watch: now,
            seen_ms: now,
        };
        s.cash = fill.cash_after.unwrap_or(s.cash - usd);
        s.vol_pending += usd;
        s.positions.push(p.clone());
        let tx = self.tx.clone();
        s.marker(&q.coin, "buy", "#fff", format!("Buy {} · ${}", q.coin.symbol, usd.round()), &tx);
        let _ = tx.send(Event::Status { status: s.status() });
        p
    }

    pub fn assign(&self, id: u64, mgr: u8) {
        let mut s = self.lock();
        if let Some(p) = s.positions.iter_mut().find(|p| p.id == id) {
            p.mgr = mgr;
        }
        let _ = self.tx.send(Event::Status { status: s.status() });
    }

    /// Next manager for a new coin: manager 1 until the second exists, then the one with fewer coins.
    pub fn pick_manager(&self) -> u8 {
        let s = self.lock();
        let n = |m: u8| s.positions.iter().filter(|p| p.mgr == m).count();
        if s.m2 && n(2) < n(1) { 2 } else { 1 }
    }

    /// True when the second manager should appear (open volume above the threshold, not yet active).
    pub fn needs_second_manager(&self) -> bool {
        let s = self.lock();
        !s.m2 && s.positions.iter().map(|p| p.cost).sum::<f64>() > s.cfg.agents.second_manager_threshold_usd
    }

    /// Switches manager 2 on and moves up to the 2 newest manager-1 coins (except `except`) to it.
    /// Returns `None` when it was already on (so only one caller ever starts the manager task).
    pub fn activate_second_manager(&self, except: u64) -> Option<Vec<Position>> {
        let mut s = self.lock();
        if s.m2 {
            return None;
        }
        s.m2 = true;
        let mut mine: Vec<u64> = s.positions.iter().filter(|p| p.mgr == 1 && p.id != except).map(|p| p.id).collect();
        mine.sort_unstable();
        let moved: Vec<u64> = mine.into_iter().rev().take(2).collect();
        let mut out = vec![];
        for p in s.positions.iter_mut().filter(|p| moved.contains(&p.id)) {
            p.mgr = 2;
            out.push(p.clone());
        }
        let _ = self.tx.send(Event::Status { status: s.status() });
        Some(out)
    }

    pub fn positions(&self) -> Vec<Position> {
        self.lock().positions.clone()
    }
    pub fn position(&self, id: u64) -> Option<Position> {
        self.lock().positions.iter().find(|p| p.id == id).cloned()
    }
    pub fn mints(&self) -> Vec<String> {
        self.lock().positions.iter().map(|p| p.coin.mint.clone()).collect()
    }

    /// Re-marks open positions with fresh quotes and records the price sample used by the rug heuristic.
    pub fn apply_quotes(&self, quotes: &[Quote]) {
        let mut s = self.lock();
        let broker = s.broker;
        let keep_ms = (s.cfg.rug.window_secs.max(60) * 2) * 1000;
        for p in s.positions.iter_mut() {
            let Some(q) = quotes.iter().find(|q| q.coin.mint == p.coin.mint) else { continue };
            if q.price_usd <= 0.0 {
                continue;
            }
            p.seen_ms = now_ms();
            p.last_price = q.price_usd;
            p.peak_price = p.peak_price.max(q.price_usd);
            p.liquidity_usd = q.liquidity_usd;
            p.mc = if q.mcap_usd > 0.0 { q.mcap_usd } else { p.mc0 * q.price_usd / p.entry_price };
            p.value = broker.exit_value(p.qty, q.price_usd, q.liquidity_usd);
            p.pnl = p.value / p.cost - 1.0;
            p.samples.push_back(Sample { ts: q.ts_ms, price: q.price_usd, liquidity: q.liquidity_usd });
            while p.samples.front().is_some_and(|f| q.ts_ms.saturating_sub(f.ts) > keep_ms) {
                p.samples.pop_front();
            }
        }
    }

    pub fn touch_watch(&self, id: u64, now: Ms) {
        if let Some(p) = self.lock().positions.iter_mut().find(|p| p.id == id) {
            p.last_watch = now;
        }
    }

    /// Paper sell at the last mark (fee + slippage applied). Writes the feed row, marker and trade.
    pub fn close(&self, id: u64, reason: SellReason, text: &str) -> Option<ClosedTrade> {
        let f = {
            let s = self.lock();
            let p = s.positions.iter().find(|p| p.id == id)?;
            let sell = s.broker.sell(p.qty, p.last_price, p.liquidity_usd);
            Fill { qty: p.qty, usd: sell.proceeds, fee_usd: sell.fee_usd, tx: None, cash_after: None }
        };
        self.close_filled(id, reason, text, &f)
    }

    /// Books a sale that a broker already executed. `fill.usd` is what came back.
    pub fn close_filled(&self, id: u64, reason: SellReason, text: &str, fill: &Fill) -> Option<ClosedTrade> {
        let mut s = self.lock();
        let i = s.positions.iter().position(|p| p.id == id)?;
        let p = s.positions.remove(i);
        // One source of truth for what the sale shows: paid, received and net are whole cents, and net = received - paid.
        // (The cash balance below still uses the exact fill.)
        let cents = |v: f64| (v * 100.0).round() / 100.0;
        let (paid, got) = (cents(p.cost), cents(fill.usd));
        let usd = cents(got - paid);
        let pct = if paid > 0.0 { usd / paid } else { 0.0 };
        let now = now_ms();
        let t = ClosedTrade {
            id: p.id,
            coin: p.coin.clone(),
            trader: p.trader.clone(),
            mgr: p.mgr.max(1),
            cost: paid,
            proceeds: got,
            usd,
            pct,
            mc0: p.mc0,
            mc1: p.mc,
            opened_at: p.born_at,
            closed_at: now,
            rug: reason.is_rug(),
            manual: reason == SellReason::Manual,
            reason,
            buy_tx: p.buy_tx.clone(),
            sell_tx: fill.tx.clone(),
        };
        s.cash = fill.cash_after.unwrap_or(s.cash + fill.usd);
        s.vol_pending += fill.usd;
        s.closed.push_front(t.clone());
        s.closed.truncate(MAX_CLOSED);
        let tx = self.tx.clone();
        let ring = if usd >= 0.0 { "var(--up)" } else { "var(--down)" };
        s.marker(&p.coin, "sell", ring, format!("Sell {} · {:+.1} %", p.coin.symbol, pct * 100.0), &tx);
        let agent = if p.mgr == 0 { "buyer".to_string() } else { format!("m{}", p.mgr) };
        let kind = if reason.is_rug() { "rug" } else { "sell" };
        s.feed(FeedRow { agent, kind: kind.into(), coin: Some(p.coin.clone()), amount: Some(usd), pnl: Some(pct), sub: text.into(), ..Default::default() }, &tx);
        let _ = tx.send(Event::Trade { trade: t.clone() });
        let _ = tx.send(Event::Status { status: s.status() });
        Some(t)
    }

    /// Live: adopt the real cash balance read from the chain. The first balance of a brand-new account becomes
    /// its baseline (start cash, today's start, flat history). Returns true when the value changed.
    pub fn sync_cash(&self, usd: f64) -> bool {
        let mut s = self.lock();
        let changed = (s.cash - usd).abs() > 0.005;
        if s.fresh && s.positions.is_empty() && s.closed.is_empty() {
            s.start_cash = usd;
            s.day_start_eq = usd;
            let minute = (now_ms() / 60_000 * 60) as i64;
            s.candles = (0..90).map(|i| Candle(minute - (89 - i) * 60, usd, usd, usd, usd, 0.0)).collect();
            s.fresh = false;
        }
        s.cash = usd;
        if changed {
            let _ = self.tx.send(Event::Status { status: s.status() });
        }
        changed
    }

    /// A deposit (positive) or withdrawal (negative) is not a gain or a loss: move the baselines so the daily
    /// stop and the start-of-account figure are not fooled by it.
    pub fn adjust_baseline(&self, delta_usd: f64) {
        let mut s = self.lock();
        s.start_cash += delta_usd;
        s.day_start_eq += delta_usd;
    }

    /// Everything that must survive a restart, besides the row lists.
    pub fn export_state(&self) -> PersistedState {
        let s = self.lock();
        PersistedState { start_cash: s.start_cash, cash: s.cash, positions: s.positions.clone(), uid: s.uid, day: s.day, day_start_eq: s.day_start_eq, paused: s.paused, level: s.level, m2: s.m2 }
    }
    /// The last `n` one-minute candles (oldest first), to store.
    pub fn recent_candles(&self, n: usize) -> Vec<Candle> {
        let s = self.lock();
        s.candles.iter().skip(s.candles.len().saturating_sub(n)).cloned().collect()
    }

    /// Loads what was stored. Call once, before the agents start. Open positions come back with a fresh
    /// `seen_ms` so they are not "stale" before the first price refresh.
    pub fn restore(&self, r: Restored) {
        let mut s = self.lock();
        let now = now_ms();
        if let Some(p) = r.state {
            s.fresh = false;
            s.start_cash = p.start_cash;
            s.cash = p.cash;
            s.uid = p.uid.max(s.uid);
            s.day = p.day;
            s.day_start_eq = p.day_start_eq;
            s.paused = p.paused;
            s.level = p.level;
            s.m2 = p.m2;
            s.positions = p.positions.into_iter().map(|mut x| { x.seen_ms = now; x.last_watch = now; if x.samples.is_empty() { x.samples.push_back(Sample { ts: now, price: x.last_price, liquidity: x.liquidity_usd }); } x }).collect();
        }
        s.closed = r.closed.into_iter().take(MAX_CLOSED).collect();
        s.feed = r.feed.into_iter().take(MAX_FEED).collect();
        s.markers = r.markers.into_iter().rev().take(MAX_MARKERS).rev().collect();
        if !r.candles.is_empty() {
            s.fresh = false;
            s.candles = r.candles.into_iter().collect();
            // The chart wants some history: pad before the first stored minute with the flat opening value.
            while s.candles.len() < 90 {
                let first = *s.candles.front().expect("not empty");
                s.candles.push_front(Candle(first.0 - 60, first.1, first.1, first.1, first.1, 0.0));
            }
        }
        let eq = s.equity();
        if s.day_start_eq <= 0.0 {
            s.day_start_eq = eq;
        }
        let uid = s.closed.iter().map(|t| t.id).chain(s.feed.iter().map(|f| f.id)).chain(s.positions.iter().map(|p| p.id)).max().unwrap_or(0);
        s.uid = s.uid.max(uid);
    }

    pub fn set_paused(&self, v: bool) {
        let mut s = self.lock();
        if s.paused != v {
            s.paused = v;
            let _ = self.tx.send(Event::Status { status: s.status() });
        }
    }
    pub fn paused(&self) -> bool {
        self.lock().paused
    }
    pub fn set_level(&self, l: RiskLevel) {
        let mut s = self.lock();
        s.level = l;
        let _ = self.tx.send(Event::Status { status: s.status() });
    }
    /// Returns true when the flag changed.
    pub fn set_offline(&self, v: bool) -> bool {
        let mut s = self.lock();
        if s.offline == v {
            return false;
        }
        s.offline = v;
        let _ = self.tx.send(Event::Status { status: s.status() });
        true
    }

    /// Once per second: day roll, daily stop, equity candle, live tick for the UI.
    pub fn tick(&self) {
        let mut s = self.lock();
        let now = now_ms();
        let eq = s.equity();
        let tx = self.tx.clone();
        let day = now / DAY_MS;
        if day != s.day {
            s.day = day;
            s.day_start_eq = eq;
            if s.day_stopped {
                s.day_stopped = false;
                s.feed(info_row("buyer", "New day", "The daily stop is over: the buyer agent buys again"), &tx);
                let _ = tx.send(Event::Status { status: s.status() });
            }
        }
        let stop = s.cfg.daily_stop(s.level);
        if !s.day_stopped && risk::daily_stop_hit(eq, s.day_start_eq, stop) {
            s.day_stopped = true;
            let sub = format!("Today your total is down more than {} %: no buying until tomorrow. Selling continues.", (stop * 100.0).round());
            s.feed(info_row("buyer", "Daily stop", sub), &tx);
            let _ = tx.send(Event::Status { status: s.status() });
        }
        let minute = (now / 60_000 * 60) as i64;
        let v = std::mem::take(&mut s.vol_pending);
        let mut last = *s.candles.back().expect("candles never empty");
        while last.0 < minute {
            last = Candle(last.0 + 60, last.4, last.4, last.4, last.4, 0.0);
            s.candles.push_back(last);
        }
        if let Some(c) = s.candles.back_mut() {
            c.4 = eq;
            c.2 = c.2.max(eq);
            c.3 = c.3.min(eq);
            c.5 += v;
        }
        while s.candles.len() > MAX_CANDLES {
            s.candles.pop_front();
        }
        let _ = tx.send(Event::Tick { ts: now, eq, cash: s.cash, v, positions: s.positions.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn quote(sym: &str, price: f64, liq: f64) -> Quote {
        Quote {
            coin: Coin { mint: format!("MINT_{sym}"), symbol: sym.into(), name: sym.into(), logo: "x.svg".into() },
            price_usd: price, liquidity_usd: liq, mcap_usd: price * 1e6, volume_5m_usd: 1000.0, change_5m_pct: 1.0, change_1h_pct: 2.0, buys_5m: 10, sells_5m: 8, age_secs: Some(3600), ts_ms: now_ms(),
        }
    }
    fn caller() -> Caller {
        Caller { id: "kofi-mensah".into(), handle: "@kofi".into(), ..Default::default() }
    }
    fn hub() -> Arc<Hub> {
        Hub::new(Config::default())
    }

    #[test]
    fn buy_moves_cash_and_marks_net_of_costs() {
        let h = hub();
        let q = quote("AAA", 0.01, 100_000.0);
        assert_eq!(h.check_buy(&q.coin.mint), Ok(200.0));
        let p = h.open(&q, &caller(), 200.0);
        let st = h.snapshot().status;
        assert!((st.cash - 800.0).abs() < 1e-9);
        // Friction is paid at once: value < cost, so total equity drops a little right after the buy.
        assert!(p.pnl < -0.03 && p.pnl > -0.07, "pnl {}", p.pnl);
        assert!(st.equity < 1000.0 && st.equity > 950.0);
    }

    #[test]
    fn close_books_the_result_and_returns_cash() {
        let h = hub();
        let q = quote("AAA", 0.01, 100_000.0);
        let p = h.open(&q, &caller(), 200.0);
        h.assign(p.id, 1);
        h.apply_quotes(&[quote("AAA", 0.0115, 100_000.0)]); // +15 %
        let t = h.close(p.id, SellReason::TakeProfit, "ok").unwrap();
        assert!(t.usd > 15.0 && t.usd < 30.0, "usd {}", t.usd);
        assert!((t.proceeds - (200.0 + t.usd)).abs() < 1e-9);
        // what the sale shows is whole cents, and net = received - paid exactly
        let cents = |v: f64| ((v * 100.0).round() - v * 100.0).abs() < 1e-6;
        assert!(cents(t.cost) && cents(t.proceeds) && cents(t.usd));
        let s = h.snapshot();
        assert!(s.positions.is_empty());
        // the cash balance keeps the exact fill (at most half a cent away from the rounded receipt)
        assert!((s.status.cash - (800.0 + t.proceeds)).abs() < 0.006);
        assert_eq!(s.closed.len(), 1);
        assert!(h.close(p.id, SellReason::Manual, "again").is_none());
    }

    #[test]
    fn paused_notes_do_not_pile_up() {
        let h = hub();
        h.push_paused_note();
        h.push_paused_note();
        h.push_paused_note();
        let n = h.snapshot().feed.iter().filter(|r| r.title.as_deref() == Some("Paused")).count();
        assert_eq!(n, 1);
    }

    #[test]
    fn limits_block_buys() {
        let h = hub();
        let q = quote("AAA", 0.01, 100_000.0);
        h.open(&q, &caller(), 200.0);
        assert_eq!(h.check_buy(&q.coin.mint).unwrap_err().0, BuyBlock::AlreadyHeld);
        h.set_paused(true);
        assert_eq!(h.check_buy("other").unwrap_err().0, BuyBlock::Paused);
        h.set_paused(false);
        for sym in ["B", "C", "D"] {
            h.open(&quote(sym, 0.01, 100_000.0), &caller(), 100.0);
        }
        assert_eq!(h.check_buy("other").unwrap_err(), (BuyBlock::MaxCoins, 4));
    }

    #[test]
    fn daily_stop_halts_buys_when_equity_falls() {
        let h = hub();
        let q = quote("AAA", 0.01, 100_000.0);
        let p = h.open(&q, &caller(), 800.0);
        h.assign(p.id, 1);
        h.apply_quotes(&[quote("AAA", 0.0085, 100_000.0)]); // -15 % on 80 % of the money = -12 % total
        h.tick();
        assert!(h.snapshot().status.cancelled);
        assert_eq!(h.check_buy("other").unwrap_err().0, BuyBlock::DailyStop);
    }

    #[test]
    fn second_manager_appears_above_threshold_and_takes_two_coins() {
        let h = hub();
        let ids: Vec<u64> = ["A", "B", "C"].iter().map(|s| { let p = h.open(&quote(s, 0.01, 1e5), &caller(), 100.0); h.assign(p.id, 1); p.id }).collect();
        assert!(h.needs_second_manager()); // 300 > 250
        let moved = h.activate_second_manager(ids[2]).unwrap();
        assert!(h.activate_second_manager(ids[2]).is_none());
        assert_eq!(moved.len(), 2);
        assert!(moved.iter().all(|p| p.mgr == 2));
        assert!(!h.needs_second_manager());
        assert_eq!(h.pick_manager(), 1); // m1 has 1 coin, m2 has 2: the one with fewer gets the next
    }

    #[test]
    fn deposits_and_withdrawals_do_not_trip_the_daily_stop() {
        let h = Hub::with_mode(Config::default(), Mode::Live, 0.0);
        assert!(h.sync_cash(1000.0)); // first balance = baseline
        assert_eq!(h.snapshot().start_cash, 1000.0);
        h.sync_cash(400.0); // user withdrew 600
        h.adjust_baseline(-600.0);
        h.tick();
        assert!(!h.snapshot().status.cancelled, "a withdrawal is not a loss");
        h.sync_cash(300.0); // a real loss of 100 on a 400 base: -25 %
        h.tick();
        assert!(h.snapshot().status.cancelled);
    }

    #[test]
    fn tick_updates_the_minute_candle() {
        let h = hub();
        h.tick();
        let s = h.snapshot();
        assert!(s.base.len() >= 90);
        assert_eq!(s.base.last().unwrap().4, 1000.0);
    }
}
