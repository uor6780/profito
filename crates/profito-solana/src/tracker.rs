//! Real callouts: follow the wallets in `callers.toml` on-chain. When one of them buys a fresh memecoin for more than a
//! threshold, that is a positive callout.
//!
//! How it listens
//!  * Polling (always on, works on the free public RPC): one `getSignaturesForAddress` per wallet in turn, spread evenly over
//!    the poll period so the public node's limits are never hit, with exponential backoff when it says "slow down".
//!  * WebSocket (when you give your own RPC/WS URL): `logsSubscribe` with `mentions` for each wallet wakes the tracker the moment
//!    a transaction lands; polling stays on as a slow safety net.
//!
//! A transaction is read with `getTransaction` (jsonParsed) and turned into "which coin did this wallet buy and for how much"
//! by `swaps::parse_buys`, from the chain's own balance changes.
use crate::rpc::Rpc;
use crate::swaps::{parse_buys, SwapBuy, WSOL};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use profito_config::{Caller, CalloutsCfg, Config};
use profito_core::{now_ms, Callout, CalloutSource, MarketData};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// A buy older than this when we find it (the app was asleep, the node was slow) is history, not a callout.
const MAX_BUY_AGE_SECS: i64 = 300;
const SEEN_CAP: usize = 4000;

/// Where to reach Solana right now (the user can change it in the app without a restart).
pub trait Endpoints: Send + Sync {
    fn rpc(&self) -> Rpc;
    /// WebSocket URL for instant tracking; `None` = polling only (the free public node).
    fn ws_url(&self) -> Option<String>;
}

pub type CallersFn = Arc<dyn Fn() -> Vec<Caller> + Send + Sync>;
pub type CfgFn = Arc<dyn Fn() -> Arc<Config> + Send + Sync>;

/// Does this buy count as a callout? (size and freshness; the rest is checked by the buyer.)
pub fn qualifies(buy: &SwapBuy, sol_usd: f64, c: &CalloutsCfg, token_age_secs: Option<u64>) -> Result<f64, String> {
    let usd = buy.usd(sol_usd);
    if usd < c.min_buy_usd {
        return Err(format!("compró por {usd:.0} $, menos del mínimo ({:.0} $)", c.min_buy_usd));
    }
    if c.max_token_age_hours > 0.0 && token_age_secs.is_some_and(|a| a as f64 > c.max_token_age_hours * 3600.0) {
        return Err("la moneda no es nueva".into());
    }
    Ok(usd)
}

pub struct WalletTracker {
    env: Arc<dyn Endpoints>,
    market: Arc<dyn MarketData>,
    callers: CallersFn,
    cfg: CfgFn,
    last_sig: HashMap<String, Option<String>>,
    seen: HashSet<String>,
    seen_order: VecDeque<String>,
    bought: HashMap<(String, String), Instant>,
    queue: VecDeque<Callout>,
    cursor: usize,
    penalty: Duration,
    sol_price: Option<(Instant, f64)>,
    ws_tx: mpsc::Sender<(String, String)>,
    ws_rx: mpsc::Receiver<(String, String)>,
    ws: Option<(String, Vec<String>, tokio::task::JoinHandle<()>)>,
}

impl WalletTracker {
    pub fn new(env: Arc<dyn Endpoints>, market: Arc<dyn MarketData>, callers: CallersFn, cfg: CfgFn) -> Self {
        let (ws_tx, ws_rx) = mpsc::channel(256);
        Self { env, market, callers, cfg, last_sig: HashMap::new(), seen: HashSet::new(), seen_order: VecDeque::new(), bought: HashMap::new(), queue: VecDeque::new(), cursor: 0, penalty: Duration::ZERO, sol_price: None, ws_tx, ws_rx, ws: None }
    }

    async fn sol_usd(&mut self) -> Option<f64> {
        if let Some((t, p)) = self.sol_price {
            if t.elapsed() < Duration::from_secs(60) {
                return Some(p);
            }
        }
        match self.market.quotes(&[WSOL.to_string()]).await {
            Ok(q) => {
                let p = q.into_iter().find(|q| q.coin.mint == WSOL).map(|q| q.price_usd).filter(|p| *p > 0.0);
                if let Some(p) = p {
                    self.sol_price = Some((Instant::now(), p));
                }
                p.or(self.sol_price.map(|(_, p)| p))
            }
            Err(_) => self.sol_price.map(|(_, p)| p),
        }
    }

    fn remember(&mut self, sig: &str) -> bool {
        if !self.seen.insert(sig.to_string()) {
            return false;
        }
        self.seen_order.push_back(sig.to_string());
        while self.seen_order.len() > SEEN_CAP {
            if let Some(old) = self.seen_order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }

    /// Reads one transaction of one tracked wallet and queues a callout if it was a qualifying buy.
    async fn handle_signature(&mut self, caller: &Caller, sig: &str, rpc: &Rpc) {
        if !self.remember(sig) {
            return;
        }
        let mut tx = None;
        for attempt in 0..4 {
            match rpc.transaction(sig).await {
                Ok(Some(t)) => {
                    tx = Some(t);
                    break;
                }
                Ok(None) if attempt < 3 => tokio::time::sleep(Duration::from_millis(800)).await, // a WebSocket hint can beat the node's own index
                Ok(None) => {}
                Err(e) => {
                    tracing::debug!("tracker: cannot read a transaction: {e}");
                    self.penalty = (self.penalty * 2).clamp(Duration::from_secs(1), Duration::from_secs(60));
                    self.seen.remove(sig); // try again on the next pass
                    return;
                }
            }
        }
        let Some(tx) = tx else { return };
        if let Some(bt) = tx["blockTime"].as_i64() {
            if (now_ms() / 1000) as i64 - bt > MAX_BUY_AGE_SECS {
                return;
            }
        }
        let buys = parse_buys(&tx, &caller.address);
        let [buy] = buys.as_slice() else { return }; // zero = not a buy; several = a route we cannot attribute
        let cfg = (self.cfg)();
        let key = (caller.address.clone(), buy.mint.clone());
        if let Some(t) = self.bought.get(&key) {
            if t.elapsed() < Duration::from_secs_f64(cfg.callouts.dedupe_hours * 3600.0) {
                return;
            }
        }
        let Some(sol_usd) = self.sol_usd().await else {
            tracing::warn!("tracker: no SOL price, cannot size a buy");
            return;
        };
        // Cheap size check first, so tiny buys never cost a market lookup.
        if let Err(why) = qualifies(buy, sol_usd, &cfg.callouts, None) {
            tracing::debug!("tracker: {} skipped: {why}", caller.handle);
            return;
        }
        let quote = match self.market.quotes(std::slice::from_ref(&buy.mint)).await {
            Ok(q) => q.into_iter().find(|q| q.coin.mint == buy.mint),
            Err(_) => None,
        };
        let Some(quote) = quote else {
            tracing::debug!("tracker: {} bought a coin with no market data yet", caller.handle);
            return;
        };
        match qualifies(buy, sol_usd, &cfg.callouts, quote.age_secs) {
            Ok(usd) => {
                self.bought.insert(key, Instant::now());
                tracing::info!("callout: {} bought {} for ~{usd:.0} $", caller.handle, quote.coin.symbol);
                self.queue.push_back(Callout { coin: quote.coin, caller: caller.clone(), ts_ms: now_ms() });
            }
            Err(why) => tracing::debug!("tracker: {} skipped: {why}", caller.handle),
        }
    }

    /// Looks at one wallet: the first look only records where its history ends.
    async fn poll_wallet(&mut self, caller: &Caller, rpc: &Rpc) {
        let addr = caller.address.clone();
        let res = match self.last_sig.get(&addr).cloned() {
            None => rpc.signatures_for_address(&addr, None, 1).await.map(|s| {
                self.last_sig.insert(addr.clone(), s.first().map(|x| x.signature.clone()));
                vec![]
            }),
            Some(last) => rpc.signatures_for_address(&addr, last.as_deref(), 15).await,
        };
        match res {
            Ok(sigs) => {
                self.penalty = Duration::ZERO;
                if let Some(newest) = sigs.first() {
                    self.last_sig.insert(addr, Some(newest.signature.clone()));
                }
                for s in sigs.iter().rev().filter(|s| !s.failed) {
                    self.handle_signature(caller, &s.signature, rpc).await;
                }
            }
            Err(e) => {
                tracing::debug!("tracker: wallet poll failed: {e}");
                self.penalty = (self.penalty * 2).clamp(Duration::from_secs(2), Duration::from_secs(60));
            }
        }
    }

    /// Keeps the WebSocket subscription in step with the wallet list and the endpoint.
    fn sync_ws(&mut self, callers: &[Caller]) {
        let want = self.env.ws_url();
        let mut addrs: Vec<String> = callers.iter().map(|c| c.address.clone()).collect();
        addrs.sort();
        let same = match (&self.ws, &want) {
            (Some((u, a, h)), Some(w)) => u == w && *a == addrs && !h.is_finished(),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some((_, _, h)) = self.ws.take() {
            h.abort();
        }
        if let Some(url) = want {
            let h = tokio::spawn(ws_loop(url.clone(), addrs.clone(), self.ws_tx.clone()));
            self.ws = Some((url, addrs, h));
        }
    }
}

impl Drop for WalletTracker {
    fn drop(&mut self) {
        if let Some((_, _, h)) = self.ws.take() {
            h.abort();
        }
    }
}

#[async_trait]
impl CalloutSource for WalletTracker {
    fn name(&self) -> &str {
        "Wallets en cadena"
    }
    async fn next(&mut self) -> Option<Callout> {
        loop {
            if let Some(c) = self.queue.pop_front() {
                return Some(c);
            }
            let callers = (self.callers)();
            let cfg = (self.cfg)();
            if callers.is_empty() {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            let rpc = self.env.rpc();
            self.sync_ws(&callers);
            let ws_on = self.ws.is_some();
            // WebSocket hints first.
            while let Ok((addr, sig)) = self.ws_rx.try_recv() {
                if let Some(c) = callers.iter().find(|c| c.address == addr) {
                    let c = c.clone();
                    self.handle_signature(&c, &sig, &rpc).await;
                }
            }
            if !self.queue.is_empty() {
                continue;
            }
            // One wallet per step, round robin.
            self.cursor = (self.cursor + 1) % callers.len();
            let c = callers[self.cursor].clone();
            self.poll_wallet(&c, &rpc).await;
            if !self.queue.is_empty() {
                continue;
            }
            let period = cfg.callouts.poll_secs.unwrap_or(if rpc.is_public() { 15.0 } else { 4.0 }) * if ws_on { 3.0 } else { 1.0 };
            let step = Duration::from_secs_f64((period / callers.len() as f64).max(0.05)) + self.penalty;
            tokio::select! {
                _ = tokio::time::sleep(step) => {}
                m = self.ws_rx.recv() => {
                    if let Some((addr, sig)) = m {
                        if let Some(c) = callers.iter().find(|c| c.address == addr) {
                            let c = c.clone();
                            self.handle_signature(&c, &sig, &rpc).await;
                        }
                    }
                }
            }
        }
    }
}

// ───────────────────────── WebSocket ─────────────────────────

/// What a WebSocket text message means for us.
#[derive(Debug, PartialEq)]
pub enum WsMsg {
    /// Subscription `sub` was accepted for request `id`.
    Subscribed { id: u64, sub: u64 },
    /// A transaction mentioning the wallet behind `sub` was seen.
    Signature { sub: u64, signature: String },
    Other,
}

pub fn parse_ws_message(text: &str) -> WsMsg {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return WsMsg::Other };
    if let (Some(id), Some(sub)) = (v["id"].as_u64(), v["result"].as_u64()) {
        return WsMsg::Subscribed { id, sub };
    }
    if v["method"] == "logsNotification" {
        let val = &v["params"]["result"]["value"];
        if val["err"].is_null() {
            if let (Some(sub), Some(sig)) = (v["params"]["subscription"].as_u64(), val["signature"].as_str()) {
                return WsMsg::Signature { sub, signature: sig.to_string() };
            }
        }
    }
    WsMsg::Other
}

pub fn subscribe_request(id: u64, wallet: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "logsSubscribe", "params": [{"mentions": [wallet]}, {"commitment": "confirmed"}]}).to_string()
}

/// Keeps one connection with one `logsSubscribe` per wallet, reconnecting with backoff. The URL may hold an API key: never logged.
async fn ws_loop(url: String, wallets: Vec<String>, tx: mpsc::Sender<(String, String)>) {
    use tokio_tungstenite::tungstenite::Message;
    let mut backoff = Duration::from_secs(1);
    loop {
        match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok((mut ws, _)) => {
                tracing::info!("tracker: WebSocket connected, following {} wallets", wallets.len());
                backoff = Duration::from_secs(1);
                let mut subs: HashMap<u64, String> = HashMap::new(); // subscription id -> wallet
                let mut ok = true;
                for (i, w) in wallets.iter().enumerate() {
                    if ws.send(Message::Text(subscribe_request(i as u64 + 1, w))).await.is_err() {
                        ok = false;
                        break;
                    }
                }
                let mut ping = tokio::time::interval(Duration::from_secs(25));
                #[allow(clippy::while_immutable_condition)] // the loop ends through `break`; `ok` only gates entry
                while ok {
                    tokio::select! {
                        _ = ping.tick() => { if ws.send(Message::Ping(vec![])).await.is_err() { break; } }
                        m = ws.next() => match m {
                            Some(Ok(Message::Text(t))) => match parse_ws_message(&t) {
                                WsMsg::Subscribed { id, sub } => { if let Some(w) = wallets.get(id as usize - 1) { subs.insert(sub, w.clone()); } }
                                WsMsg::Signature { sub, signature } => { if let Some(w) = subs.get(&sub) { let _ = tx.send((w.clone(), signature)).await; } }
                                WsMsg::Other => {}
                            },
                            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                            _ => {}
                        }
                    }
                }
            }
            Err(_) => tracing::debug!("tracker: WebSocket connection failed; polling continues"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swaps::fixtures::*;
    use axum::extract::State;
    use axum::routing::post;
    use axum::{Json, Router};
    use profito_core::{Coin, Quote};
    use std::sync::Mutex;

    // ───── pure rules ─────
    fn buy(sol: f64) -> SwapBuy {
        SwapBuy { mint: MEME.into(), tokens: 1.0, sol_spent: sol, stable_spent_usd: 0.0, first_buy: true }
    }
    #[test]
    fn size_and_freshness_decide_a_callout() {
        let c = CalloutsCfg { min_buy_usd: 300.0, max_token_age_hours: 24.0, ..Default::default() };
        assert!(qualifies(&buy(5.0), 150.0, &c, Some(3600)).is_ok());
        assert!(qualifies(&buy(1.0), 150.0, &c, Some(3600)).unwrap_err().contains("mínimo"));
        assert!(qualifies(&buy(5.0), 150.0, &c, Some(3 * 86_400)).unwrap_err().contains("nueva"));
        assert!(qualifies(&buy(5.0), 150.0, &c, None).is_ok(), "unknown age is not held against the coin");
        let any_age = CalloutsCfg { max_token_age_hours: 0.0, ..c };
        assert!(qualifies(&buy(5.0), 150.0, &any_age, Some(99 * 86_400)).is_ok());
    }

    #[test]
    fn websocket_messages_are_understood() {
        assert_eq!(parse_ws_message(r#"{"jsonrpc":"2.0","result":23784,"id":3}"#), WsMsg::Subscribed { id: 3, sub: 23784 });
        let n = r#"{"jsonrpc":"2.0","method":"logsNotification","params":{"result":{"context":{"slot":5},"value":{"signature":"SIG1","err":null,"logs":[]}},"subscription":23784}}"#;
        assert_eq!(parse_ws_message(n), WsMsg::Signature { sub: 23784, signature: "SIG1".into() });
        assert_eq!(parse_ws_message(&n.replace("\"err\":null", "\"err\":{\"x\":1}")), WsMsg::Other, "failed transactions are ignored");
        assert_eq!(parse_ws_message("not json"), WsMsg::Other);
        let req: Value = serde_json::from_str(&subscribe_request(2, "WALLET")).unwrap();
        assert_eq!((req["method"].as_str(), req["params"][0]["mentions"][0].as_str()), (Some("logsSubscribe"), Some("WALLET")));
    }

    // ───── tracker against a mock RPC and a mock market (no network) ─────
    struct Mock {
        /// signature lists handed out by successive getSignaturesForAddress calls (after the baseline)
        script: Mutex<VecDeque<Vec<&'static str>>>,
        baseline: &'static str,
        txs: HashMap<&'static str, Value>,
        asked_until: Mutex<Vec<Option<String>>>,
    }
    async fn rpc_handler(State(m): State<Arc<Mock>>, Json(req): Json<Value>) -> Json<Value> {
        let result = match req["method"].as_str().unwrap_or("") {
            "getSignaturesForAddress" => {
                let until = req["params"][1]["until"].as_str().map(String::from);
                m.asked_until.lock().unwrap().push(until.clone());
                let list: Vec<&str> = if until.is_none() { vec![m.baseline] } else { m.script.lock().unwrap().pop_front().unwrap_or_default() };
                json!(list.iter().map(|s| json!({"signature": s, "err": null, "blockTime": now_ms() / 1000})).collect::<Vec<_>>())
            }
            "getTransaction" => {
                let sig = req["params"][0].as_str().unwrap_or("");
                m.txs.get(sig).cloned().map(|mut t| { t["blockTime"] = json!(now_ms() / 1000); t }).unwrap_or(Value::Null)
            }
            _ => Value::Null,
        };
        Json(json!({"jsonrpc": "2.0", "id": 1, "result": result}))
    }
    async fn serve(m: Arc<Mock>) -> String {
        let app = Router::new().route("/", post(rpc_handler)).with_state(m);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        url
    }
    struct Market {
        age_secs: u64,
    }
    #[async_trait]
    impl MarketData for Market {
        fn name(&self) -> &str { "mock" }
        async fn quotes(&self, mints: &[String]) -> profito_core::Result<Vec<Quote>> {
            Ok(mints.iter().map(|m| Quote {
                coin: Coin { mint: m.clone(), symbol: if m == WSOL { "SOL".into() } else { "MEME".into() }, name: "x".into(), logo: "x".into() },
                price_usd: if m == WSOL { 150.0 } else { 0.001 }, liquidity_usd: 50_000.0, mcap_usd: 1e6, volume_5m_usd: 1.0, change_5m_pct: 0.0, change_1h_pct: 0.0, buys_5m: 1, sells_5m: 1, age_secs: Some(self.age_secs), ts_ms: now_ms(),
            }).collect())
        }
        async fn discover(&self, _: usize) -> profito_core::Result<Vec<Quote>> { Ok(vec![]) }
    }
    struct Env(Rpc);
    impl Endpoints for Env {
        fn rpc(&self) -> Rpc { self.0.clone() }
        fn ws_url(&self) -> Option<String> { None }
    }
    fn caller() -> Caller {
        Caller { id: "bandit".into(), handle: "bandit".into(), crit: "30 d: +129 SOL".into(), address: WALLET.into(), ..Default::default() }
    }
    fn tracker(url: &str, market: Market) -> WalletTracker {
        let cfg = Arc::new(Config { callouts: CalloutsCfg { poll_secs: Some(0.1), min_buy_usd: 300.0, ..Default::default() }, ..Default::default() });
        WalletTracker::new(Arc::new(Env(Rpc::new(url).unwrap())), Arc::new(market), Arc::new(|| vec![caller()]), Arc::new(move || cfg.clone()))
    }

    #[tokio::test]
    async fn a_big_fresh_buy_becomes_a_callout_and_history_does_not() {
        let mock = Arc::new(Mock {
            script: Mutex::new(VecDeque::from([vec![], vec!["sigBig"]])),
            baseline: "sigOld",
            txs: HashMap::from([("sigOld", sol_buy(50.0, "1000", "0")), ("sigBig", sol_buy(5.0, "123456789000", "0"))]),
            asked_until: Mutex::new(vec![]),
        });
        let url = serve(mock.clone()).await;
        let mut t = tracker(&url, Market { age_secs: 3600 });
        let c = tokio::time::timeout(Duration::from_secs(10), t.next()).await.expect("callout in time").unwrap();
        assert_eq!((c.coin.mint.as_str(), c.caller.id.as_str()), (MEME, "bandit"));
        let asked = mock.asked_until.lock().unwrap().clone();
        assert_eq!(asked[0], None, "the first look only finds where the history ends");
        assert_eq!(asked[1].as_deref(), Some("sigOld"), "later looks only ask for what is new");
        // the old 50 SOL buy was history: exactly one callout came out
    }

    #[tokio::test]
    async fn small_buys_old_coins_and_repeats_are_not_callouts() {
        // 1 SOL = 150 $ < 300 $
        let mock = Arc::new(Mock { script: Mutex::new(VecDeque::from([vec!["sigSmall"]])), baseline: "sigOld", txs: HashMap::from([("sigSmall", sol_buy(1.0, "5", "0"))]), asked_until: Mutex::new(vec![]) });
        let url = serve(mock).await;
        let mut t = tracker(&url, Market { age_secs: 3600 });
        assert!(tokio::time::timeout(Duration::from_millis(1500), t.next()).await.is_err(), "a small buy must not call out");
        // old coin
        let mock = Arc::new(Mock { script: Mutex::new(VecDeque::from([vec!["sigBig"]])), baseline: "sigOld", txs: HashMap::from([("sigBig", sol_buy(5.0, "5", "0"))]), asked_until: Mutex::new(vec![]) });
        let url = serve(mock).await;
        let mut t = tracker(&url, Market { age_secs: 30 * 86_400 });
        assert!(tokio::time::timeout(Duration::from_millis(1500), t.next()).await.is_err(), "a coin older than max_token_age_hours is not fresh");
        // the same wallet adding to the same coin twice is one callout
        let mock = Arc::new(Mock { script: Mutex::new(VecDeque::from([vec!["s1"], vec!["s2"]])), baseline: "sigOld", txs: HashMap::from([("s1", sol_buy(5.0, "100", "0")), ("s2", sol_buy(5.0, "300", "100"))]), asked_until: Mutex::new(vec![]) });
        let url = serve(mock).await;
        let mut t = tracker(&url, Market { age_secs: 3600 });
        assert!(tokio::time::timeout(Duration::from_secs(10), t.next()).await.unwrap().is_some());
        assert!(tokio::time::timeout(Duration::from_millis(1500), t.next()).await.is_err(), "the add-on is not a second callout");
    }

    #[tokio::test]
    async fn a_websocket_hint_is_acted_on_at_once() {
        use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
        // a node whose polling never finds anything, but whose WebSocket announces a signature
        let mock = Arc::new(Mock { script: Mutex::new(VecDeque::new()), baseline: "sigOld", txs: HashMap::from([("sigWs", sol_buy(5.0, "777000", "0"))]), asked_until: Mutex::new(vec![]) });
        async fn ws(up: WebSocketUpgrade) -> axum::response::Response {
            up.on_upgrade(|mut s: WebSocket| async move {
                while let Some(Ok(Message::Text(t))) = s.recv().await {
                    let req: Value = serde_json::from_str(&t).unwrap();
                    let _ = s.send(Message::Text(json!({"jsonrpc": "2.0", "result": 99, "id": req["id"]}).to_string())).await;
                    let n = json!({"jsonrpc": "2.0", "method": "logsNotification", "params": {"result": {"value": {"signature": "sigWs", "err": null, "logs": []}}, "subscription": 99}});
                    let _ = s.send(Message::Text(n.to_string())).await;
                }
            })
        }
        let app = Router::new().route("/", post(rpc_handler).get(ws)).with_state(mock);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        struct WsEnv(Rpc, String);
        impl Endpoints for WsEnv {
            fn rpc(&self) -> Rpc { self.0.clone() }
            fn ws_url(&self) -> Option<String> { Some(self.1.clone()) }
        }
        let cfg = Arc::new(Config { callouts: CalloutsCfg { poll_secs: Some(100.0), ..Default::default() }, ..Default::default() });
        let mut t = WalletTracker::new(Arc::new(WsEnv(Rpc::new(&format!("http://{addr}")).unwrap(), format!("ws://{addr}"))), Arc::new(Market { age_secs: 3600 }), Arc::new(|| vec![caller()]), Arc::new(move || cfg.clone()));
        let c = tokio::time::timeout(Duration::from_secs(10), t.next()).await.expect("the WebSocket hint should trigger the callout").unwrap();
        assert_eq!(c.coin.mint, MEME);
    }
}
