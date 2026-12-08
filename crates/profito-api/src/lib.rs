//! profito-api: HTTP + WebSocket API of the daemon, and the static UI.
//!
//! Trading
//! * `GET  /api/state`        full snapshot (same JSON as the first WebSocket message)
//! * `GET  /ws`               WebSocket: snapshot, then events (`feed`, `tick`, `trade`, `status`, `flight`, `marker`)
//! * `POST /api/pause` · `/api/resume` · `/api/sell_all` · `/api/sell/:id` · `/api/risk` (`{"level":"mild|medium|strong|custom", ...}`) · `/api/lang`
//!
//! Settings, traders, AI, usage (M3)
//! * `GET/POST /api/callers`     the traders list (toggle, add, edit, remove) saved to callers.toml, applied at once
//! * `GET/POST /api/strategy`    TP / stop / trailing / timeout, rug and anti-rug thresholds, coin filters, diversity (profito.toml)
//! * `GET /api/ai` · `POST /api/ai/key` (write-only, goes to the keychain) · `POST /api/ai/model`
//! * `GET /api/usage` · `POST /api/usage/cap`   this month's spend and the cap that pauses the AI
//! * `GET /api/logs` · `POST /api/open_config`
//!
//! Wallet and money (M2)
//! * `GET  /api/wallet`                      status, address, QR
//! * `POST /api/wallet/create` · `/confirm`  new phrase (shown once) then the confirmation quiz
//! * `POST /api/wallet/import` · `/unlock` · `/reveal`   import a phrase · unlock (file storage) · guarded export
//! * `GET  /api/money`                       on-chain SOL / USDC / coins
//! * `POST /api/withdraw/prepare` · `/confirm`   Withdraw, in two steps
//! * `GET  /api/movements` · `/api/movements.csv`   history from the database
//! * `GET/POST /api/settings`                RPC endpoint, limits shown read-only
//! * `POST /api/mode`                        paper <-> live (live needs the explicit confirmation text)
//!
//! Phone remote (M5): `GET /api/remote` · `POST /api/remote/enable|pair|cancel_pair|revoke` (loopback, for the "Connect phone" sheet);
//! the phone itself talks to a different, signed and allow-listed router (`remote_router`, see the `remote` module).
//!
//! Security: the daemon binds to loopback by default; every request must carry a loopback `Host`, and a
//! browser `Origin` must match it (blocks other web pages from driving your bot via localhost). Endpoints that
//! can move money or show the phrase also need the `X-Profito: 1` header, which no other web page can send.

mod admin;
mod app_bridge;
mod money_api;
mod remote;
mod setup;

pub use admin::{Admin, LogRing, SETTING_SEED};
pub use app_bridge::{AppBridge, AppCmd, UpdateInfo};
pub use setup::SETTING_SETUP_DONE;
pub use remote::{lan_ip, qr_json, qr_text, serve_remote, Remote};
#[doc(hidden)]
pub use remote::{b64, canonical, check_proof, make_proof, pair_request, sha256, unb64};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use profito_agents::{Engine, SellError};
use profito_config::{RiskChoice, RiskLevel};
use profito_core::hub::Event;
use profito_live::Services;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::ServeDir;

/// Re-exported so the server binary does not need its own axum dependency.
pub use axum::{serve, Router as AxumRouter};

#[derive(Clone)]
pub struct AppState {
    pub engine: Engine,
    pub port: u16,
    pub svc: Arc<Services>,
    pub admin: Arc<Admin>,
    pub remote: Arc<Remote>,
    pub ui_dir: Option<PathBuf>,
}

/// Is this `Host` header a loopback address on our port?
pub fn host_ok(host: &str, port: u16) -> bool {
    [format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")].iter().any(|h| h == host)
}

/// A browser `Origin` (if any) must be exactly our own origin.
pub fn origin_ok(origin: Option<&str>, host: &str) -> bool {
    match origin {
        None => true,
        Some(o) => o.strip_prefix("http://").is_some_and(|h| h == host),
    }
}

async fn guard(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let h = req.headers();
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let origin = h.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if !host_ok(host, st.port) || !origin_ok(origin, host) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let is_ui = !req.uri().path().starts_with("/api/") && req.uri().path() != "/ws";
    let mut resp = next.run(req).await;
    if is_ui {
        // The UI ships inside the app and changes with every update: never serve a stale copy from the webview cache.
        resp.headers_mut().insert(header::CACHE_CONTROL, "no-cache".parse().expect("static header"));
    }
    resp
}

pub(crate) fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({"ok": false, "error": msg.into()}))).into_response()
}
pub(crate) fn ok(v: Value) -> Response {
    let mut r = Json(v).into_response();
    // Nothing from the wallet endpoints may be cached by the browser.
    r.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().expect("static header"));
    r
}
/// Endpoints that move money or reveal secrets need a custom header: other web pages cannot send one.
pub(crate) fn sensitive(h: &HeaderMap) -> Result<(), Response> {
    if h.get("x-profito").and_then(|v| v.to_str().ok()) == Some("1") {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "missing X-Profito header"))
    }
}

/// The two routers of the daemon: the desktop one (loopback only, everything) and the phone one (LAN, signed, short allow-list).
pub fn router(engine: Engine, port: u16, ui_dir: Option<PathBuf>, svc: Arc<Services>, admin: Arc<Admin>, remote: Arc<Remote>) -> Router {
    let st = AppState { engine, port, svc, admin, remote, ui_dir: ui_dir.clone() };
    let api = Router::new()
        .route("/api/health", get(health))
        .route("/api/state", get(state))
        .route("/api/pause", post(pause))
        .route("/api/resume", post(resume))
        .route("/api/sell_all", post(sell_all))
        .route("/api/sell/:id", post(sell))
        .route("/api/risk", post(risk))
        .merge(money_api::routes())
        .merge(admin::routes())
        .merge(setup::routes())
        .merge(remote::desktop_routes())
        .route("/ws", get(ws));
    let app = match ui_dir {
        Some(d) => api.fallback_service(ServeDir::new(d).append_index_html_on_directories(true)),
        None => api,
    };
    app.layer(middleware::from_fn_with_state(st.clone(), guard)).with_state(st)
}

/// The router the phone listener serves (see `serve_remote`). Same engine, other rules.
pub fn remote_router(engine: Engine, port: u16, ui_dir: Option<PathBuf>, svc: Arc<Services>, admin: Arc<Admin>, remote: Arc<Remote>) -> Router {
    let st = AppState { engine, port, svc, admin, remote, ui_dir: ui_dir.clone() };
    remote::remote_router(st, ui_dir)
}

pub(crate) async fn health(State(st): State<AppState>) -> Json<Value> {
    Json(json!({"ok": true, "mode": st.engine.hub().mode().key()}))
}
pub(crate) async fn state(State(st): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(st.engine.hub().snapshot()).unwrap_or(Value::Null))
}
pub(crate) async fn pause(State(st): State<AppState>) -> Json<Value> {
    st.engine.pause();
    Json(json!({"ok": true}))
}
pub(crate) async fn resume(State(st): State<AppState>) -> Json<Value> {
    st.engine.resume();
    Json(json!({"ok": true}))
}
pub(crate) async fn sell_all(State(st): State<AppState>, h: HeaderMap) -> Response {
    // In live mode this signs real swaps: same protection as a withdrawal.
    if st.engine.hub().mode() == profito_core::Mode::Live {
        if let Err(r) = sensitive(&h) {
            return r;
        }
    }
    Json(json!({"ok": true, "sold": st.engine.sell_all().await})).into_response()
}
pub(crate) async fn sell(State(st): State<AppState>, h: HeaderMap, Path(id): Path<u64>) -> Response {
    if st.engine.hub().mode() == profito_core::Mode::Live {
        if let Err(r) = sensitive(&h) {
            return r;
        }
    }
    match st.engine.sell(id).await {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(SellError::NotFound) => err(StatusCode::NOT_FOUND, "no such open coin"),
        Err(SellError::Busy) => err(StatusCode::CONFLICT, "this coin is already being sold"),
        Err(SellError::Failed(e)) => err(StatusCode::BAD_GATEWAY, e),
    }
}
/// `{"level": "mild|medium|strong|custom"}`; for `custom` also `pct` (0.01..=1), and optionally `maxCoins`, `dailyStopPct`,
/// `stopLossPct`, `takeProfitPct`. The old names suave / medio / fuerte are accepted too.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RiskBody {
    level: String,
    pct: Option<f64>,
    max_coins: Option<u32>,
    daily_stop_pct: Option<f64>,
    stop_loss_pct: Option<f64>,
    take_profit_pct: Option<f64>,
}
pub(crate) async fn risk(State(st): State<AppState>, Json(b): Json<RiskBody>) -> Response {
    let Some(level) = RiskLevel::from_key(&b.level) else {
        return err(StatusCode::BAD_REQUEST, "Level must be mild, medium, strong or custom");
    };
    let choice = RiskChoice { level: Some(level), pct: b.pct, max_coins: b.max_coins, daily_stop_pct: b.daily_stop_pct, stop_loss_pct: b.stop_loss_pct, take_profit_pct: b.take_profit_pct };
    if level != RiskLevel::Custom && (b.pct.is_some() || b.max_coins.is_some() || b.daily_stop_pct.is_some() || b.stop_loss_pct.is_some()) {
        return err(StatusCode::BAD_REQUEST, "Own numbers need the Custom level");
    }
    if let Err(e) = choice.validate() {
        return err(StatusCode::BAD_REQUEST, e);
    }
    // Saved in profito.toml (comments kept, validated as a whole), then applied right away: no restart.
    if let Err(e) = st.admin.cfg.patch(&choice.patch()) {
        return err(StatusCode::BAD_REQUEST, e.to_string());
    }
    st.engine.hub().set_cfg(st.admin.cfg.cfg());
    st.engine.set_level(level);
    Json(json!({"ok": true, "riskTable": st.engine.hub().snapshot().risk_table})).into_response()
}

async fn ws(State(st): State<AppState>, up: WebSocketUpgrade) -> Response {
    up.on_upgrade(move |sock| pump(st, sock))
}

fn text(e: &Event) -> Message {
    Message::Text(serde_json::to_string(e).unwrap_or_else(|_| "{}".into()))
}

/// Snapshot first, then every event. A client that falls behind gets a fresh snapshot instead.
pub(crate) async fn pump(st: AppState, mut sock: WebSocket) {
    let hub = st.engine.hub().clone();
    let mut rx = hub.subscribe(); // subscribe before the snapshot so nothing is missed
    if sock.send(text(&Event::Snapshot { snapshot: Box::new(hub.snapshot()) })).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            ev = rx.recv() => {
                let msg = match ev {
                    Ok(e) => text(&e),
                    Err(RecvError::Lagged(_)) => text(&Event::Snapshot { snapshot: Box::new(hub.snapshot()) }),
                    Err(RecvError::Closed) => break,
                };
                if sock.send(msg).await.is_err() { break; }
            }
            m = sock.recv() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {} // commands go through HTTP; ignore anything else
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use axum::body::Body;
    use axum::http::Request;
    use profito_agents::{BuyerStrategy, RuleAdvisor};
    use profito_core::{Callout, CalloutSource, Hub, MarketData, Quote};
    use std::sync::Arc;
    use tower::ServiceExt;

    struct NoMarket;
    #[async_trait]
    impl MarketData for NoMarket {
        fn name(&self) -> &str { "none" }
        async fn quotes(&self, _: &[String]) -> profito_core::Result<Vec<Quote>> { Ok(vec![]) }
        async fn discover(&self, _: usize) -> profito_core::Result<Vec<Quote>> { Ok(vec![]) }
    }
    struct Never;
    #[async_trait]
    impl CalloutSource for Never {
        fn name(&self) -> &str { "never" }
        async fn next(&mut self) -> Option<Callout> { std::future::pending().await }
    }
    fn app() -> (Router, Engine) {
        let (r, e, _, _) = app_with(profito_config::Config::default());
        (r, e)
    }
    fn app_with(cfg: profito_config::Config) -> (Router, Engine, Arc<Admin>, std::path::PathBuf) {
        let hub = Hub::new(Default::default());
        let e = Engine::start(hub, Arc::new(NoMarket), Box::new(Never), Box::new(BuyerStrategy::new(Arc::new(RuleAdvisor))));
        let store = Arc::new(profito_store::Store::open_memory().unwrap());
        let svc = Services::new(Arc::new(cfg.clone()), store.clone(), profito_wallet::WalletManager::new(Arc::new(profito_wallet::MemoryStore::default()))).unwrap();
        let dir = std::env::temp_dir().join(format!("profito-api-test-{}-{}", std::process::id(), profito_core::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let callers = vec![profito_config::Caller { id: "mitch".into(), handle: "@Mitch".into(), address: "4Be9CvxqHW6BYiRAxW9Q3xu1ycTMWaL5z8NX4HR3ha7t".into(), ..Default::default() }];
        let cfgm = profito_config::ConfigManager::for_tests(&dir, cfg, callers);
        let mut admin = Admin::new(cfgm, profito_core::Usage::new(store), profito_agents::Diversity::new(7), LogRing::new(), Arc::new(profito_wallet::MemoryStore::default()), Box::new(|| None));
        Arc::get_mut(&mut admin).unwrap().can_open_folder = false;
        (router(e.clone(), 8787, None, svc, admin.clone(), Remote::new(None, profito_config::RemoteCfg { computer_name: Some("Test PC".into()), ..Default::default() })), e, admin, dir)
    }
    async fn app_with_helius(base: String) -> (Router, Engine, Arc<Admin>, std::path::PathBuf) {
        let cfg = profito_config::Config::default();
        let hub = Hub::new(Default::default());
        let e = Engine::start(hub, Arc::new(NoMarket), Box::new(Never), Box::new(BuyerStrategy::new(Arc::new(RuleAdvisor))));
        let store = Arc::new(profito_store::Store::open_memory().unwrap());
        let svc = Services::new(Arc::new(cfg.clone()), store.clone(), profito_wallet::WalletManager::new(Arc::new(profito_wallet::MemoryStore::default()))).unwrap();
        let dir = std::env::temp_dir().join(format!("profito-api-test-h-{}-{}", std::process::id(), profito_core::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfgm = profito_config::ConfigManager::for_tests(&dir, cfg, vec![]);
        let mut admin = Admin::new(cfgm, profito_core::Usage::new(store), profito_agents::Diversity::new(7), LogRing::new(), Arc::new(profito_wallet::MemoryStore::default()), Box::new(|| None));
        {
            let a = Arc::get_mut(&mut admin).unwrap();
            a.can_open_folder = false;
            a.helius_base = base;
        }
        (router(e.clone(), 8787, None, svc, admin.clone(), Remote::new(None, profito_config::RemoteCfg { computer_name: Some("Test PC".into()), ..Default::default() })), e, admin, dir)
    }
    async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>, sensitive: bool) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:8787").header("origin", "http://127.0.0.1:8787");
        if sensitive { b = b.header("x-profito", "1"); }
        let req = match body { Some(v) => b.header("content-type", "application/json").body(Body::from(v.to_string())).unwrap(), None => b.body(Body::empty()).unwrap() };
        let r = app.clone().oneshot(req).await.unwrap();
        let status = r.status();
        let bytes = axum::body::to_bytes(r.into_body(), 10_000_000).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
    fn req(method: &str, uri: &str, host: &str, origin: Option<&str>) -> Request<Body> {
        let mut b = Request::builder().method(method).uri(uri).header("host", host);
        if let Some(o) = origin { b = b.header("origin", o); }
        b.body(Body::empty()).unwrap()
    }

    // ───────── phone remote ─────────
    use crate::remote::{b64, canonical, make_proof, pair_request, unb64};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct RemoteRig {
        desktop: Router,
        phone: Router,
        remote: Arc<Remote>,
        engine: Engine,
        clock: Arc<AtomicU64>,
    }
    fn remote_rig() -> RemoteRig {
        let cfg = profito_config::Config::default();
        let hub = Hub::new(Default::default());
        let engine = Engine::start(hub, Arc::new(NoMarket), Box::new(Never), Box::new(BuyerStrategy::new(Arc::new(RuleAdvisor))));
        let store = Arc::new(profito_store::Store::open_memory().unwrap());
        let svc = Services::new(Arc::new(cfg.clone()), store.clone(), profito_wallet::WalletManager::new(Arc::new(profito_wallet::MemoryStore::default()))).unwrap();
        let dir = std::env::temp_dir().join(format!("profito-api-test-r-{}-{}", std::process::id(), profito_core::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<html><head><title>Profito</title></head><body>hi</body></html>").unwrap();
        let cfgm = profito_config::ConfigManager::for_tests(&dir, cfg, vec![]);
        let mut admin = Admin::new(cfgm, profito_core::Usage::new(store.clone()), profito_agents::Diversity::new(7), LogRing::new(), Arc::new(profito_wallet::MemoryStore::default()), Box::new(|| None));
        Arc::get_mut(&mut admin).unwrap().can_open_folder = false;
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let c2 = clock.clone();
        let rcfg = profito_config::RemoteCfg { public_url: Some("http://192.168.1.50:8788/".into()), ..Default::default() };
        let remote = Remote::with_clock(Some(store), rcfg, "MacBook at home".into(), Box::new(move || c2.load(Ordering::SeqCst)));
        let desktop = router(engine.clone(), 8787, Some(dir.clone()), svc.clone(), admin.clone(), remote.clone());
        let phone = remote_router(engine.clone(), 8787, Some(dir), svc, admin, remote.clone());
        RemoteRig { desktop, phone, remote, engine, clock }
    }
    async fn raw(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Value) {
        let mut req = req;
        req.extensions_mut().insert(axum::extract::ConnectInfo("10.0.0.7:5555".parse::<std::net::SocketAddr>().unwrap()));
        let r = app.clone().oneshot(req).await.unwrap();
        let (status, headers) = (r.status(), r.headers().clone());
        let bytes = axum::body::to_bytes(r.into_body(), 10_000_000).await.unwrap();
        (status, headers, serde_json::from_slice(&bytes).unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into())))
    }
    /// What the phone sends for one signed call.
    fn signed(rig: &RemoteRig, k: &[u8; 32], id: &str, method: &str, target: &str, body: Option<Value>, nonce: &str) -> Request<Body> {
        let ts = rig.clock.load(Ordering::SeqCst).to_string();
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let proof = b64(&make_proof(k, &canonical(method, target, &ts, nonce, body.as_bytes())));
        Request::builder().method(method).uri(target).header("x-p-device", id).header("x-p-ts", ts).header("x-p-nonce", nonce).header("x-p-sig", proof).header("content-type", "application/json").body(Body::from(body)).unwrap()
    }
    /// Desktop: switch on + QR; phone: scan it. Returns (device key, device id).
    async fn pair_a_phone(rig: &RemoteRig) -> ([u8; 32], String) {
        let (s, v) = call(&rig.desktop, "POST", "/api/remote/enable", Some(json!({"enabled": true})), true).await;
        assert_eq!((s.as_u16(), v["enabled"].clone()), (200, json!(true)));
        let (s, v) = call(&rig.desktop, "POST", "/api/remote/pair", None, true).await;
        assert_eq!(s, 200, "{v}");
        let url = v["url"].as_str().unwrap().to_string();
        assert!(url.starts_with("http://192.168.1.50:8788/#p="), "LAN address + token in the fragment: {url}");
        assert!(v["qr"]["size"].as_u64().unwrap() > 20);
        let token = url.split("#p=").nth(1).unwrap();
        let k = [11u8; 32];
        let body = pair_request(token, "iPhone", &k).unwrap();
        let req = Request::builder().method("POST").uri("/r/pair").header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
        let (s, _, v) = raw(&rig.phone, req).await;
        assert_eq!(s, 200, "{v}");
        assert_eq!(v["computer"], "MacBook at home");
        (k, v["deviceId"].as_str().unwrap().to_string())
    }

    #[tokio::test]
    async fn phone_pairs_then_controls_the_bot_with_signed_calls_only() {
        let rig = remote_rig();
        // before pairing: not enabled -> nothing works; the phone router answers 401 to anything under /api
        let (s, _, _) = raw(&rig.phone, Request::builder().uri("/api/state").body(Body::empty()).unwrap()).await;
        assert_eq!(s, 401);
        let b = pair_request(&b64(&[1u8; 16]), "x", &[1u8; 32]).unwrap();
        let (s, _, v) = raw(&rig.phone, Request::builder().method("POST").uri("/r/pair").header("content-type", "application/json").body(Body::from(b.to_string())).unwrap()).await;
        assert_eq!((s.as_u16(), v["code"].clone()), (503, json!("off")));
        // the desktop endpoints need the X-Profito header; a pairing QR needs the switch on
        assert_eq!(call(&rig.desktop, "POST", "/api/remote/pair", None, true).await.0, 409);
        assert_eq!(call(&rig.desktop, "POST", "/api/remote/enable", Some(json!({"enabled": true})), false).await.0, 403);

        let (k, id) = pair_a_phone(&rig).await;
        let (s, v) = call(&rig.desktop, "GET", "/api/remote", None, false).await;
        assert_eq!((s.as_u16(), v["devices"][0]["name"].clone(), v["devices"].as_array().unwrap().len()), (200, json!("iPhone"), 1));
        assert!(!v.to_string().contains(&b64(&k)) && !v.to_string().contains(&b64(&crate::remote::sha256(&k))), "no key material in the device list");

        // signed read
        let (s, h, v) = raw(&rig.phone, signed(&rig, &k, &id, "GET", "/api/state", None, "nonce00000001")).await;
        assert_eq!(s, 200);
        assert!(v["status"].is_object());
        assert_eq!(h.get("x-p-time").unwrap().to_str().unwrap(), rig.clock.load(Ordering::SeqCst).to_string());
        // an exact replay is refused
        let (s, _, _) = raw(&rig.phone, signed(&rig, &k, &id, "GET", "/api/state", None, "nonce00000001")).await;
        assert_eq!(s, 401);
        // signed commands work
        let (s, _, _) = raw(&rig.phone, signed(&rig, &k, &id, "POST", "/api/pause", None, "nonce00000002")).await;
        assert_eq!(s, 200);
        assert!(rig.engine.hub().snapshot().status.paused);
        let (s, _, _) = raw(&rig.phone, signed(&rig, &k, &id, "POST", "/api/risk", Some(json!({"level": "fuerte"})), "nonce00000003")).await;
        assert_eq!(s, 200);
        let (s, _, v) = raw(&rig.phone, signed(&rig, &k, &id, "GET", "/api/remote/me", None, "nonce00000004")).await;
        assert_eq!((s.as_u16(), v["computer"].clone()), (200, json!("MacBook at home")));
        // a tampered body no longer matches its signature
        let mut req = signed(&rig, &k, &id, "POST", "/api/risk", Some(json!({"level": "mild"})), "nonce00000005");
        *req.body_mut() = Body::from(json!({"level": "fuerte"}).to_string());
        assert_eq!(raw(&rig.phone, req).await.0, 401);
    }

    #[tokio::test]
    async fn money_and_secrets_are_desktop_only_even_for_a_paired_phone() {
        let rig = remote_rig();
        let (k, id) = pair_a_phone(&rig).await;
        let mut n = 0;
        for (m, p, body) in [
            ("POST", "/api/withdraw/prepare", json!({"to": "x", "amount": 1})),
            ("POST", "/api/withdraw/confirm", json!({})),
            ("POST", "/api/mode", json!({"mode": "live", "confirm": "REAL MONEY"})),
            ("POST", "/api/wallet/reveal", json!({"ack": "SHOW PHRASE"})),
            ("POST", "/api/wallet/create", json!({})),
            ("GET", "/api/wallet", json!(null)),
            ("GET", "/api/money", json!(null)),
            ("POST", "/api/settings", json!({"rpcUrl": "https://evil.example"})),
            ("POST", "/api/ai/key", json!({"key": "k"})),
            ("POST", "/api/open_url", json!({"url": "https://evil.example"})),
            ("POST", "/api/remote/enable", json!({"enabled": false})),
            ("POST", "/api/remote/pair", json!(null)),
            ("POST", "/api/remote/revoke", json!({"id": "x"})),
            ("GET", "/api/logs", json!(null)),
        ] {
            n += 1;
            let (s, _, v) = raw(&rig.phone, signed(&rig, &k, &id, m, p, (!body.is_null()).then_some(body), &format!("nonce9{n:07}"))).await;
            assert_eq!((s.as_u16(), v["code"].clone()), (403, json!("desktop_only")), "{m} {p}");
        }
        // and the phone cannot reach the loopback-only desktop router's endpoints without a signature either
        let (s, _, _) = raw(&rig.phone, Request::builder().method("POST").uri("/api/mode").header("x-profito", "1").body(Body::empty()).unwrap()).await;
        assert_eq!(s, 401, "the X-Profito header alone is worth nothing on the phone listener");
    }

    #[tokio::test]
    async fn revoked_clock_skewed_and_unknown_phones_are_refused() {
        let rig = remote_rig();
        let (k, id) = pair_a_phone(&rig).await;
        // clock: a phone 2 minutes fast is told the real time and can retry
        let mut req = signed(&rig, &k, &id, "GET", "/api/state", None, "nonce00000001");
        let late = (rig.clock.load(Ordering::SeqCst) + 120_000).to_string();
        let proof = b64(&make_proof(&k, &canonical("GET", "/api/state", &late, "nonce00000001", b"")));
        req.headers_mut().insert("x-p-ts", late.parse().unwrap());
        req.headers_mut().insert("x-p-sig", proof.parse().unwrap());
        let (s, _, v) = raw(&rig.phone, req).await;
        assert_eq!((s.as_u16(), v["code"].clone(), v["serverTime"].clone()), (401, json!("stale"), json!(rig.clock.load(Ordering::SeqCst))));
        // unknown device id
        let (s, _, v) = raw(&rig.phone, signed(&rig, &k, "0000000000000000", "GET", "/api/state", None, "nonce00000002")).await;
        assert_eq!((s.as_u16(), v["code"].clone()), (401, json!("unauthorized")));
        // desktop revokes: the very next call fails
        assert_eq!(raw(&rig.phone, signed(&rig, &k, &id, "GET", "/api/state", None, "nonce00000003")).await.0, 200);
        let (s, v) = call(&rig.desktop, "POST", "/api/remote/revoke", Some(json!({"id": id})), true).await;
        assert_eq!((s.as_u16(), v["devices"].as_array().unwrap().len()), (200, 0));
        assert_eq!(raw(&rig.phone, signed(&rig, &k, &id, "GET", "/api/state", None, "nonce00000004")).await.0, 401);
        // a phone can also leave by itself
        let (k2, id2) = pair_a_phone(&rig).await;
        assert_eq!(raw(&rig.phone, signed(&rig, &k2, &id2, "POST", "/api/remote/disconnect", None, "nonce00000005")).await.0, 200);
        assert!(rig.remote.devices().is_empty());
    }

    #[tokio::test]
    async fn phone_listener_serves_the_pwa_and_the_desktop_one_does_not_inject_anything() {
        let rig = remote_rig();
        let (s, h, v) = raw(&rig.phone, Request::builder().uri("/").body(Body::empty()).unwrap()).await;
        let html = v.as_str().unwrap();
        assert_eq!(s, 200);
        assert!(html.contains(r#"rel="manifest""#) && html.contains("remote-flag.js") && html.contains("apple-touch-icon"), "{html}");
        assert_eq!(h.get("x-frame-options").unwrap(), "DENY");
        // the desktop one is the plain page
        let (_, _, v) = raw(&rig.desktop, Request::builder().uri("/").header("host", "127.0.0.1:8787").body(Body::empty()).unwrap()).await;
        assert!(!v.as_str().unwrap().contains("remote-flag.js"));
        // CORS preflight for the Android app
        let (s, h, _) = raw(&rig.phone, Request::builder().method("OPTIONS").uri("/api/state").header("origin", "http://tauri.localhost").body(Body::empty()).unwrap()).await;
        assert_eq!(s, 204);
        assert_eq!(h.get("access-control-allow-origin").unwrap(), "*");
        // the desktop listener still refuses a LAN-looking Host (DNS rebinding guard)
        let (s, _, _) = raw(&rig.desktop, Request::builder().uri("/api/state").header("host", "192.168.1.50:8787").body(Body::empty()).unwrap()).await;
        assert_eq!(s, 403);
        let _ = unb64("AA");
    }

    #[tokio::test]
    async fn too_many_requests_from_one_address_are_cut_off() {
        let rig = remote_rig();
        let mut last = StatusCode::OK;
        for _ in 0..620 {
            last = raw(&rig.phone, Request::builder().uri("/r/ping").body(Body::empty()).unwrap()).await.0;
        }
        assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    }

    #[test]
    fn host_and_origin_checks() {
        assert!(host_ok("127.0.0.1:8787", 8787) && host_ok("localhost:8787", 8787));
        assert!(!host_ok("evil.com", 8787) && !host_ok("127.0.0.1:9999", 8787) && !host_ok("localhost.evil.com:8787", 8787));
        assert!(origin_ok(None, "127.0.0.1:8787"));
        assert!(origin_ok(Some("http://127.0.0.1:8787"), "127.0.0.1:8787"));
        assert!(!origin_ok(Some("https://evil.com"), "127.0.0.1:8787"));
        assert!(!origin_ok(Some("null"), "127.0.0.1:8787"));
    }

    /// A stand-in for a Helius endpoint: only `?api-key=good-helius-key` works (getBlockHeight).
    async fn mock_helius() -> String {
        use axum::extract::Query;
        use axum::routing::post;
        async fn rpc(Query(q): Query<std::collections::HashMap<String, String>>) -> Response {
            if q.get("api-key").map(String::as_str) == Some("good-helius-key") {
                Json(json!({"jsonrpc": "2.0", "id": 1, "result": 123_456})).into_response()
            } else {
                (StatusCode::UNAUTHORIZED, "no").into_response()
            }
        }
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, Router::new().route("/", post(rpc))).await.unwrap() });
        url
    }

    #[tokio::test]
    async fn first_run_setup_end_to_end_with_mocks() {
        let (app, e, _admin, _dir) = app_with(profito_config::Config::default());
        // fresh install: nothing done, free public data, no AI key, no wallet
        let (s, v) = call(&app, "GET", "/api/setup", None, false).await;
        assert_eq!(s, 200);
        assert_eq!((v["done"].clone(), v["wallet"]["exists"].clone(), v["ai"]["hasKey"].clone(), v["data"]["custom"].clone(), v["hasOnramp"].clone()), (json!(false), json!(false), json!(false), json!(false), json!(false)));
        // the on-ramp needs a wallet; only fixed targets can be opened
        assert_eq!(call(&app, "POST", "/api/setup/open", Some(json!({"target": "onramp"})), true).await.0, 409);
        assert_eq!(call(&app, "POST", "/api/setup/open", Some(json!({"target": "https://evil.example"})), true).await.0, 400);
        assert_eq!(call(&app, "POST", "/api/setup/open", Some(json!({"target": "typesafe"})), true).await.0, 200);
        // wallet created through the normal flow
        let (_, v) = call(&app, "POST", "/api/wallet/create", None, true).await;
        let words: Vec<String> = v["words"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect();
        let answers: serde_json::Map<String, Value> = v["quiz"].as_array().unwrap().iter().map(|q| { let i = q["i"].as_u64().unwrap() as usize; (i.to_string(), json!(words[i])) }).collect();
        assert_eq!(call(&app, "POST", "/api/wallet/confirm", Some(json!({"answers": answers})), true).await.0, 200);
        let (_, v) = call(&app, "GET", "/api/setup", None, false).await;
        assert_eq!((v["wallet"]["exists"].clone(), v["hasOnramp"].clone()), (json!(true), json!(true)));
        assert_eq!(call(&app, "POST", "/api/setup/open", Some(json!({"target": "onramp"})), true).await.0, 200);
        e.shutdown();
    }

    #[tokio::test]
    async fn the_optional_data_key_is_checked_with_a_real_call_before_it_is_stored() {
        let base = mock_helius().await;
        let (app, e, _admin, _dir) = app_with_helius(base).await;
        // refused: bad format, wrong key (401 from the mock), and nothing is stored
        assert_eq!(call(&app, "POST", "/api/setup/data", Some(json!({"key": "bad key!"})), true).await.0, 400);
        let (s, v) = call(&app, "POST", "/api/setup/data", Some(json!({"key": "wrong-helius-key"})), true).await;
        assert_eq!(s, 400, "{v}");
        assert_eq!(call(&app, "GET", "/api/setup", None, false).await.1["data"]["custom"], false);
        assert_eq!(call(&app, "POST", "/api/setup/data", Some(json!({"key": "good-helius-key"})), false).await.0, 403);
        // accepted: the data source becomes "own provider", the response never contains the key
        let (s, v) = call(&app, "POST", "/api/setup/data", Some(json!({"key": "good-helius-key"})), true).await;
        assert_eq!(s, 200, "{v}");
        assert!(!v.to_string().contains("good-helius-key"));
        let (_, v) = call(&app, "GET", "/api/setup", None, false).await;
        assert_eq!(v["data"]["custom"], true);
        assert!(!v.to_string().contains("good-helius-key"), "the key is write-only");
        // empty goes back to the free public RPC
        let (s, _) = call(&app, "POST", "/api/setup/data", Some(json!({"key": ""})), true).await;
        assert_eq!(s, 200);
        assert_eq!(call(&app, "GET", "/api/setup", None, false).await.1["data"]["custom"], false);
        e.shutdown();
    }

    #[tokio::test]
    async fn finishing_setup_is_remembered_and_starts_the_agents() {
        let (app, e, _a, _d) = app_with(profito_config::Config::default());
        assert_eq!(call(&app, "POST", "/api/pause", None, false).await.0, 200);
        assert!(e.hub().paused());
        assert_eq!(call(&app, "POST", "/api/setup/finish", None, false).await.0, 403);
        let (s, v) = call(&app, "POST", "/api/setup/finish", None, true).await;
        assert_eq!((s.as_u16(), v["mode"].as_str()), (200, Some("paper")));
        assert!(!e.hub().paused(), "the agents run (paper mode by default)");
        assert_eq!(call(&app, "GET", "/api/setup", None, false).await.1["done"], true);
        e.shutdown();
    }

    #[tokio::test]
    async fn the_desktop_bridge_reports_updates_and_takes_commands() {
        let (app, e, admin, _d) = app_with(profito_config::Config::default());
        let (_, v) = call(&app, "GET", "/api/app", None, false).await;
        assert_eq!((v["desktop"].clone(), v["update"].clone()), (json!(false), Value::Null));
        // a browser run has no shell: both commands are refused
        assert_eq!(call(&app, "POST", "/api/app/autostart", Some(json!({"enabled": true})), true).await.0, 409);
        assert_eq!(call(&app, "POST", "/api/app/update", None, true).await.0, 409);
        let seen = Arc::new(std::sync::Mutex::new(vec![]));
        let b = AppBridge::desktop("9.9.9");
        let s2 = seen.clone();
        b.on_command(move |c| s2.lock().unwrap().push(c));
        admin.set_bridge(b.clone());
        assert_eq!(call(&app, "POST", "/api/app/update", None, true).await.0, 409, "nothing to install yet");
        b.set_update(Some(UpdateInfo { version: "9.9.10".into(), notes: "fix".into() }));
        let (_, v) = call(&app, "GET", "/api/app", None, false).await;
        assert_eq!((v["desktop"].clone(), v["version"].clone(), v["update"]["version"].clone()), (json!(true), json!("9.9.9"), json!("9.9.10")));
        assert_eq!(call(&app, "POST", "/api/app/update", None, false).await.0, 403);
        assert_eq!(call(&app, "POST", "/api/app/update", None, true).await.0, 200);
        assert_eq!(call(&app, "POST", "/api/app/autostart", Some(json!({"enabled": true})), true).await.0, 200);
        assert_eq!(*seen.lock().unwrap(), vec![AppCmd::InstallUpdate, AppCmd::SetAutostart(true)]);
        assert_eq!(call(&app, "GET", "/api/app", None, false).await.1["autostart"], true);
        e.shutdown();
    }

    #[tokio::test]
    async fn only_known_https_links_open_in_the_system_browser() {
        assert!(setup::allowed_link("https://solscan.io/tx/abc") && setup::allowed_link("https://www.helius.dev/docs") && setup::allowed_link("https://console.typesafe.ai/keys"));
        for bad in ["http://solscan.io/", "https://evil.com/?u=solscan.io", "https://solscan.io.evil.com/", "https://user@solscan.io/", "https://solscan.io:8080/", "file:///etc/passwd", "javascript:alert(1)", "https://solscan.io/a b"] {
            assert!(!setup::allowed_link(bad), "{bad}");
        }
        let (app, e, _a, _d) = app_with(profito_config::Config::default());
        assert_eq!(call(&app, "POST", "/api/open_url", Some(json!({"url": "https://solscan.io/tx/x"})), false).await.0, 403);
        assert_eq!(call(&app, "POST", "/api/open_url", Some(json!({"url": "https://evil.com/"})), true).await.0, 400);
        assert_eq!(call(&app, "POST", "/api/open_url", Some(json!({"url": "https://solscan.io/tx/x"})), true).await.0, 200);
        e.shutdown();
    }

    #[test]
    fn onramp_links_and_helius_keys() {
        let t = profito_config::FundingCfg::default().onramp_url;
        let l = setup::onramp_link(&t, "5B79fMkcFeRTiwm7ehsZsFiKsC7m7n1Bgv9yLxPp9q2X").unwrap();
        assert!(l.starts_with("https://") && l.contains("walletAddress=5B79fMkc") && !l.contains("{address}"));
        assert!(setup::onramp_link(&t, "").is_none() && setup::onramp_link(&t, "a&b=c").is_none());
        assert!(setup::valid_helius_key("0b1e2d3c-1111-2222-3333-444455556666") && !setup::valid_helius_key("a b") && !setup::valid_helius_key("x"));
    }

    #[tokio::test]
    async fn state_is_served_and_pause_works() {
        let (app, e) = app();
        let r = app.clone().oneshot(req("GET", "/api/state", "127.0.0.1:8787", None)).await.unwrap();
        assert_eq!(r.status(), 200);
        let body = axum::body::to_bytes(r.into_body(), 10_000_000).await.unwrap();
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["meta"]["mode"], "paper");
        assert_eq!(v["status"]["risk"], "medium");
        assert_eq!(v["riskTable"]["strong"]["pct"], 0.3);
        assert_eq!(v["riskTable"]["custom"]["pct"], 0.2, "custom starts at 20 %");
        assert!(v["base"].as_array().unwrap().len() >= 90);

        let r = app.clone().oneshot(req("POST", "/api/pause", "127.0.0.1:8787", Some("http://127.0.0.1:8787"))).await.unwrap();
        assert_eq!(r.status(), 200);
        assert!(e.hub().paused());
        e.shutdown();
    }

    #[tokio::test]
    async fn foreign_pages_and_rebinding_are_rejected() {
        let (app, e) = app();
        let r = app.clone().oneshot(req("POST", "/api/sell_all", "127.0.0.1:8787", Some("https://evil.com"))).await.unwrap();
        assert_eq!(r.status(), 403);
        let r = app.clone().oneshot(req("GET", "/api/state", "evil.com", None)).await.unwrap();
        assert_eq!(r.status(), 403);
        assert!(!e.hub().paused());
        e.shutdown();
    }

    #[tokio::test]
    async fn custom_risk_is_validated_saved_and_applied() {
        let (app, e, admin, dir) = app_with(profito_config::Config::default());
        // a custom level: the user's own numbers, saved in profito.toml and live at once
        let body = json!({"level": "custom", "pct": 0.35, "maxCoins": 6, "dailyStopPct": 0.12, "stopLossPct": 0.09, "takeProfitPct": 0.2});
        let (s, v) = call(&app, "POST", "/api/risk", Some(body), true).await;
        assert_eq!(s, 200, "{v}");
        assert_eq!(v["riskTable"]["custom"]["pct"], 0.35);
        let snap = e.hub().snapshot();
        assert_eq!(snap.status.risk, "custom");
        let row = &snap.risk_table["custom"];
        assert_eq!((row.pct, row.coins, row.stop, row.loss, row.tp), (0.35, 6, 0.12, 0.09, 0.2));
        let cfg = admin.cfg.cfg();
        assert_eq!((cfg.risk.level, cfg.risk.custom_pct, cfg.risk.max_coins), (profito_config::RiskLevel::Custom, 0.35, Some(6)));
        assert!(std::fs::read_to_string(dir.join("profito.toml")).unwrap().contains("custom_pct"));
        // the next buy is sized with the custom number
        let ctx = e.hub().ctx();
        assert_eq!(profito_core::risk::position_size(ctx.cfg.buy_pct(ctx.level), 1000.0, 1000.0), Some(350.0));
        // out-of-range numbers are refused and change nothing
        for bad in [json!({"level":"custom","pct":0.0}), json!({"level":"custom","pct":1.5}), json!({"level":"custom","pct":0.2,"maxCoins":0}), json!({"level":"custom","pct":0.2,"maxCoins":99}),
                    json!({"level":"custom","pct":0.2,"dailyStopPct":2.0}), json!({"level":"custom","pct":0.2,"stopLossPct":0.0}), json!({"level":"custom","pct":0.2,"takeProfitPct":-1.0}),
                    json!({"level":"medium","pct":0.5}), json!({"level":"nope"})] {
            let (s, v) = call(&app, "POST", "/api/risk", Some(bad.clone()), true).await;
            assert_eq!(s, 400, "{bad} -> {v}");
            assert!(v["error"].as_str().is_some_and(|m| !m.is_empty()));
        }
        assert_eq!(e.hub().snapshot().risk_table["custom"].pct, 0.35, "a refused request changes nothing");
        // back to a quick pick: its own numbers apply again, custom overrides are cleared
        let (s, _) = call(&app, "POST", "/api/risk", Some(json!({"level": "mild"})), true).await;
        assert_eq!(s, 200);
        let snap = e.hub().snapshot();
        assert_eq!(snap.status.risk, "mild");
        assert_eq!((snap.risk_table["mild"].pct, snap.risk_table["mild"].coins, snap.risk_table["mild"].stop), (0.10, 5, 0.05));
        assert_eq!(admin.cfg.cfg().risk.max_coins, None);
        e.shutdown();
    }

    #[test]
    fn languages_are_the_json_files_of_the_ui_folder() {
        let dir = std::env::temp_dir().join(format!("profito-lang-test-{}-{}", std::process::id(), profito_core::now_ms()));
        std::fs::create_dir_all(dir.join("i18n")).unwrap();
        assert_eq!(admin::languages(None).len(), 1, "English is always there");
        std::fs::write(dir.join("i18n/de.json"), r#"{"_name":"Deutsch","Hello":"Hallo"}"#).unwrap();
        std::fs::write(dir.join("i18n/fr.json"), r#"{"_name":"Français"}"#).unwrap();
        std::fs::write(dir.join("i18n/broken.json"), "not json").unwrap();
        std::fs::write(dir.join("i18n/NOPE.json"), r#"{"_name":"x"}"#).unwrap();
        std::fs::write(dir.join("i18n/nameless.json"), r#"{"a":"b"}"#).unwrap();
        let l = admin::languages(Some(&dir));
        let codes: Vec<&str> = l.iter().map(|x| x["code"].as_str().unwrap()).collect();
        assert_eq!(codes, ["en", "de", "fr"], "English first, then by name");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_language_is_english_by_default_and_can_be_saved() {
        let (app, e, admin, dir) = app_with(profito_config::Config::default());
        let (s, v) = call(&app, "GET", "/api/lang", None, false).await;
        assert_eq!((s.as_u16(), v["language"].as_str()), (200, Some("en")));
        assert_eq!(v["available"][0]["code"], "en");
        // saving needs the X-Profito header, like every other setting
        assert_eq!(call(&app, "POST", "/api/lang", Some(json!({"language": "en"})), false).await.0, 403);
        for bad in ["xx", "../etc", "", "EN"] {
            assert_eq!(call(&app, "POST", "/api/lang", Some(json!({"language": bad})), true).await.0, 400, "{bad}");
        }
        let (s, v) = call(&app, "POST", "/api/lang", Some(json!({"language": "en"})), true).await;
        assert_eq!((s.as_u16(), v["language"].as_str()), (200, Some("en")));
        assert!(std::fs::read_to_string(dir.join("profito.toml")).unwrap().contains("language"));
        assert_eq!(admin.cfg.cfg().ui.language, "en");
        e.shutdown();
    }

    #[tokio::test]
    async fn risk_endpoint_validates() {
        let (app, e) = app();
        let ok = Request::builder().method("POST").uri("/api/risk").header("host", "localhost:8787").header("content-type", "application/json").body(Body::from(r#"{"level":"fuerte"}"#)).unwrap();
        assert_eq!(app.clone().oneshot(ok).await.unwrap().status(), 200);
        assert_eq!(e.hub().snapshot().status.risk, "strong", "the old Spanish name still works");
        let bad = Request::builder().method("POST").uri("/api/risk").header("host", "localhost:8787").header("content-type", "application/json").body(Body::from(r#"{"level":"loco"}"#)).unwrap();
        assert_eq!(app.clone().oneshot(bad).await.unwrap().status(), 400);
        assert_eq!(app.oneshot(req("POST", "/api/sell/42", "localhost:8787", None)).await.unwrap().status(), 404);
        e.shutdown();
    }

    #[tokio::test]
    async fn money_and_secret_endpoints_need_the_custom_header() {
        let (app, e) = app();
        for (m, u, b) in [("POST", "/api/wallet/create", None), ("POST", "/api/wallet/reveal", Some(json!({"ack": "SHOW PHRASE"}))), ("POST", "/api/withdraw/confirm", Some(json!({"token": "x"}))), ("POST", "/api/mode", Some(json!({"mode": "live", "confirm": "REAL MONEY"})))] {
            let (s, _) = call(&app, m, u, b, false).await;
            assert_eq!(s, 403, "{u} must refuse a call without X-Profito");
        }
        e.shutdown();
    }

    #[tokio::test]
    async fn create_a_wallet_through_the_api_phrase_shown_once_quiz_then_saved() {
        let (app, e) = app();
        let (s, v) = call(&app, "GET", "/api/wallet", None, false).await;
        assert_eq!((s.as_u16(), v["exists"].as_bool()), (200, Some(false)));
        let (s, v) = call(&app, "POST", "/api/wallet/create", None, true).await;
        assert_eq!(s, 200);
        let words: Vec<String> = v["words"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect();
        assert_eq!(words.len(), 12);
        let quiz = v["quiz"].as_array().unwrap().clone();
        // still not saved
        assert_eq!(call(&app, "GET", "/api/wallet", None, false).await.1["exists"], false);
        // wrong answers
        let wrong: serde_json::Map<String, Value> = quiz.iter().map(|q| (q["i"].to_string(), json!("zzzz"))).collect();
        assert_eq!(call(&app, "POST", "/api/wallet/confirm", Some(json!({"answers": wrong})), true).await.0, 400);
        let right: serde_json::Map<String, Value> = quiz.iter().map(|q| (q["i"].to_string(), json!(words[q["i"].as_u64().unwrap() as usize]))).collect();
        let (s, v) = call(&app, "POST", "/api/wallet/confirm", Some(json!({"answers": right})), true).await;
        assert_eq!(s, 200);
        assert_eq!(v["wallet"]["unlocked"], true);
        let addr = v["wallet"]["address"].as_str().unwrap().to_string();
        assert!(v["wallet"]["qr"]["size"].as_u64().unwrap() >= 21);
        // the status never contains the words
        let (_, st) = call(&app, "GET", "/api/wallet", None, false).await;
        for w in &words { assert!(!st.to_string().contains(&format!("\"{w}\"")), "the status must not contain the phrase"); }
        assert_eq!(st["address"], addr.as_str());
        // guarded reveal: needs the ack text, then returns the same words, and is rate limited
        assert_eq!(call(&app, "POST", "/api/wallet/reveal", Some(json!({"ack": "yes"})), true).await.0, 400);
        let (s, v) = call(&app, "POST", "/api/wallet/reveal", Some(json!({"ack": "SHOW PHRASE"})), true).await;
        assert_eq!(s, 200);
        let shown: Vec<String> = v["words"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect();
        assert_eq!(shown, words);
        assert_eq!(call(&app, "POST", "/api/wallet/reveal", Some(json!({"ack": "SHOW PHRASE"})), true).await.0, 429);
        e.shutdown();
    }

    #[tokio::test]
    async fn live_mode_is_off_by_default_and_needs_confirmation_and_a_wallet() {
        let (app, e) = app();
        let (_, v) = call(&app, "GET", "/api/settings", None, false).await;
        assert_eq!((v["mode"].as_str(), v["savedMode"].as_str()), (Some("paper"), Some("paper")));
        assert_eq!(call(&app, "POST", "/api/mode", Some(json!({"mode": "live"})), true).await.0, 400, "no confirmation text");
        assert_eq!(call(&app, "POST", "/api/mode", Some(json!({"mode": "live", "confirm": "si"})), true).await.0, 400);
        let (s, v) = call(&app, "POST", "/api/mode", Some(json!({"mode": "live", "confirm": "REAL MONEY"})), true).await;
        assert_eq!(s, 409, "no wallet yet: {v}");
        assert_eq!(call(&app, "GET", "/api/settings", None, false).await.1["savedMode"], "paper", "nothing was saved");
        assert_eq!(call(&app, "POST", "/api/mode", Some(json!({"mode": "banana"})), true).await.0, 400);
        e.shutdown();
    }

    #[tokio::test]
    async fn withdrawals_are_refused_without_an_unlocked_wallet_and_history_is_served() {
        let (app, e) = app();
        let (s, v) = call(&app, "POST", "/api/withdraw/prepare", Some(json!({"asset": "usdc", "to": "x", "amount": 5})), true).await;
        assert_eq!(s, 400);
        assert!(v["error"].as_str().unwrap().contains("wallet"));
        let (s, v) = call(&app, "GET", "/api/movements", None, false).await;
        assert_eq!((s.as_u16(), v["items"].as_array().unwrap().len()), (200, 0));
        let r = app.clone().oneshot(req("GET", "/api/movements.csv", "127.0.0.1:8787", None)).await.unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/csv"));
        e.shutdown();
    }

    #[tokio::test]
    async fn the_traders_list_is_edited_saved_to_callers_toml_and_applied() {
        let (app, e, admin, dir) = app_with(profito_config::Config::default());
        let (s, v) = call(&app, "GET", "/api/callers", None, false).await;
        assert_eq!((s.as_u16(), v["callers"].as_array().unwrap().len(), v["enabled"].as_u64()), (200, 1, Some(1)));
        assert_eq!(call(&app, "POST", "/api/callers", Some(json!({"action": "toggle", "id": "mitch", "enabled": false})), false).await.0, 403, "needs the header");
        let (s, v) = call(&app, "POST", "/api/callers", Some(json!({"action": "toggle", "id": "mitch", "enabled": false})), true).await;
        assert_eq!((s.as_u16(), v["enabled"].as_u64()), (200, Some(0)));
        assert!(admin.cfg.enabled_callers().is_empty(), "the tracker sees it at once");
        let (s, _) = call(&app, "POST", "/api/callers", Some(json!({"action": "upsert", "handle": "@new", "address": "not an address"})), true).await;
        assert_eq!(s, 400);
        let (s, v) = call(&app, "POST", "/api/callers", Some(json!({"action": "upsert", "handle": "@Beaver", "address": "GM7Hrz2bDq33ezMtL6KGidSWZXMWgZ6qBuugkb5H8NvN", "crit": "mi lista"})), true).await;
        assert_eq!((s.as_u16(), v["callers"].as_array().unwrap().len()), (200, 2));
        let file = std::fs::read_to_string(dir.join("callers.toml")).unwrap();
        assert!(file.contains("TUNABLE") && file.contains("GM7Hrz2bDq33ezMtL6KGidSWZXMWgZ6qBuugkb5H8NvN") && file.contains("enabled = false"));
        e.shutdown();
    }

    #[tokio::test]
    async fn strategy_changes_are_validated_written_to_profito_toml_and_hot() {
        let (app, e, _admin, dir) = app_with(profito_config::Config::default());
        let (_, v) = call(&app, "GET", "/api/strategy", None, false).await;
        assert_eq!(v["risk"]["takeProfitPct"], 0.12);
        let (s, v) = call(&app, "POST", "/api/strategy", Some(json!({"risk": {"takeProfitPct": 0.2, "minAgeSecs": 300}, "rug": {"dropPct": 0.3}})), true).await;
        assert_eq!((s.as_u16(), v["risk"]["takeProfitPct"].as_f64()), (200, Some(0.2)));
        assert_eq!(e.hub().cfg().risk.take_profit_pct, 0.2, "the running agents use it without a restart");
        assert_eq!((e.hub().cfg().risk.min_age_secs, e.hub().cfg().rug.drop_pct), (300, 0.3));
        let file = std::fs::read_to_string(dir.join("profito.toml")).unwrap();
        assert!(file.contains("take_profit_pct = 0.2") && file.contains("[rug]"));
        let (s, v) = call(&app, "POST", "/api/strategy", Some(json!({"risk": {"takeProfitPct": 0.0}})), true).await;
        assert_eq!(s, 400, "{v}");
        assert_eq!(e.hub().cfg().risk.take_profit_pct, 0.2, "an invalid change leaves everything as it was");
        assert_eq!(call(&app, "POST", "/api/strategy", Some(json!({"live": {"max_sol_per_tx": 4}})), true).await.0, 400);
        assert_eq!(call(&app, "POST", "/api/strategy", Some(json!({"risk": {"takeProfitPct": 0.3}})), false).await.0, 403);
        e.shutdown();
    }

    /// A stand-in for api.typesafe.ai: only the key "good-key" works.
    async fn mock_typesafe() -> String {
        use axum::routing::get;
        async fn models(headers: axum::http::HeaderMap) -> Response {
            if headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer good-key") {
                Json(json!({"data": [{"id": "jev-latest"}, {"id": "jev-pro"}]})).into_response()
            } else {
                (StatusCode::UNAUTHORIZED, "no").into_response()
            }
        }
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, Router::new().route("/v1/models", get(models))).await.unwrap() });
        url
    }

    #[tokio::test]
    async fn the_ai_key_is_checked_stored_never_shown_and_the_spending_cap_pauses_the_ai() {
        let mut cfg = profito_config::Config::default();
        cfg.typesafe.base_url = mock_typesafe().await;
        cfg.typesafe.api_key_env = "PROFITO_TEST_NO_SUCH_VAR".into();
        let (app, e, admin, _) = app_with(cfg);
        let (_, v) = call(&app, "GET", "/api/ai", None, false).await;
        assert_eq!((v["hasKey"].clone(), v["advisor"].as_str()), (json!(false), Some("fixed rule")));
        // a wrong key is refused and not saved
        let (s, v) = call(&app, "POST", "/api/ai/key", Some(json!({"key": "bad-key"})), true).await;
        assert_eq!(s, 400, "{v}");
        assert_eq!(call(&app, "GET", "/api/ai", None, false).await.1["hasKey"], false);
        // the right one is saved; no response ever contains it
        let (s, v) = call(&app, "POST", "/api/ai/key", Some(json!({"key": "good-key"})), true).await;
        assert_eq!(s, 200, "{v}");
        assert!(!v.to_string().contains("good-key"));
        let (_, v) = call(&app, "GET", "/api/ai", None, false).await;
        assert!(!v.to_string().contains("good-key"), "the key is write-only");
        assert_eq!((v["hasKey"].clone(), v["advisor"].as_str(), v["keySource"].as_str()), (json!(true), Some("Typesafe"), Some("memory")));
        assert_eq!(v["models"], json!(["jev-latest", "jev-pro"]));
        // model selector
        assert_eq!(call(&app, "POST", "/api/ai/model", Some(json!({"model": "jev-pro"})), true).await.0, 200);
        assert_eq!(call(&app, "GET", "/api/ai", None, false).await.1["model"], "jev-pro");
        assert_eq!(call(&app, "POST", "/api/ai/model", Some(json!({"model": "bad model!"})), true).await.0, 400);
        // spending cap: reached = the AI is paused, the rule decides
        let (_, u) = call(&app, "GET", "/api/usage", None, false).await;
        assert_eq!(u["usage"]["blocked"], false);
        let (s, u) = call(&app, "POST", "/api/usage/cap", Some(json!({"cap": 0.01})), true).await;
        assert_eq!((s.as_u16(), u["usage"]["capUsd"].as_f64()), (200, Some(0.01)));
        admin.usage.record_ai(1_000_000, 0);
        let (_, u) = call(&app, "GET", "/api/usage", None, false).await;
        assert_eq!(u["usage"]["blocked"], true);
        assert_eq!(u["advisor"], "fixed rule (spending cap)");
        assert!((u["usage"]["aiUsd"].as_f64().unwrap() - 0.042).abs() < 1e-9);
        // lifting the cap resumes the AI
        let (_, u) = call(&app, "POST", "/api/usage/cap", Some(json!({"cap": null})), true).await;
        assert_eq!(u["usage"]["blocked"], false);
        // removing the key goes back to the fixed rule
        assert_eq!(call(&app, "POST", "/api/ai/key", Some(json!({"key": ""})), true).await.0, 200);
        assert_eq!(call(&app, "GET", "/api/ai", None, false).await.1["advisor"], "fixed rule");
        e.shutdown();
    }

    #[tokio::test]
    async fn logs_and_the_config_folder() {
        let (app, e, admin, dir) = app_with(profito_config::Config::default());
        admin.logs.push("INFO hello".into());
        let (_, v) = call(&app, "GET", "/api/logs?n=5", None, false).await;
        assert_eq!(v["lines"], json!(["INFO hello"]));
        assert_eq!(call(&app, "POST", "/api/open_config", None, false).await.0, 403);
        let (s, v) = call(&app, "POST", "/api/open_config", None, true).await;
        assert_eq!(s, 200);
        assert!(v["path"].as_str().unwrap().contains(dir.file_name().unwrap().to_str().unwrap()));
        e.shutdown();
    }

    #[test]
    fn dates_in_the_csv_are_utc() {
        assert_eq!(money_api::iso_for_test(0), "1970-01-01 00:00:00");
        assert_eq!(money_api::iso_for_test(1_700_000_000_000), "2023-11-14 22:13:20");
        assert_eq!(money_api::iso_for_test(1_709_164_800_000), "2024-02-29 00:00:00");
    }
}
