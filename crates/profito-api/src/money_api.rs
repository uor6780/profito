//! Wallet, money and settings endpoints (M2). Secrets (phrase, key) only ever travel in the responses of
//! `create` (once) and `reveal` (guarded), are never logged, and are sent with `Cache-Control: no-store`.
use crate::{err, ok, sensitive, AppState};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use profito_core::Mode;
use profito_live::{Asset, Services};
use profito_store::Movement;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The text the user must accept to turn on real money.
pub const LIVE_CONFIRM: &str = "DINERO REAL";
/// The text the user must accept to see the recovery phrase.
pub const REVEAL_ACK: &str = "MOSTRAR FRASE";

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/wallet", get(wallet_status))
        .route("/api/wallet/create", post(create))
        .route("/api/wallet/confirm", post(confirm))
        .route("/api/wallet/import", post(import))
        .route("/api/wallet/unlock", post(unlock))
        .route("/api/wallet/reveal", post(reveal))
        .route("/api/money", get(money))
        .route("/api/withdraw/prepare", post(wd_prepare))
        .route("/api/withdraw/confirm", post(wd_confirm))
        .route("/api/movements", get(movements))
        .route("/api/movements.csv", get(movements_csv))
        .route("/api/settings", get(settings).post(set_settings))
        .route("/api/mode", post(set_mode))
}

fn qr_json(text: &str) -> Value {
    use qrcode::{Color, QrCode};
    match QrCode::new(text.as_bytes()) {
        Ok(c) => {
            let bits: String = c.to_colors().iter().map(|k| if *k == Color::Dark { '1' } else { '0' }).collect();
            json!({"size": c.width(), "bits": bits})
        }
        Err(_) => Value::Null,
    }
}

fn wallet_json(svc: &Services) -> Value {
    let s = svc.wallet.status();
    let qr = s.address.as_deref().map(qr_json).unwrap_or(Value::Null);
    json!({"exists": s.exists, "unlocked": s.unlocked, "address": s.address, "storage": s.storage, "needsPassphrase": s.needs_passphrase, "qr": qr})
}

async fn wallet_status(State(st): State<AppState>) -> Response {
    ok(wallet_json(&st.svc))
}

fn pass(v: &Option<String>) -> Option<&str> {
    v.as_deref().filter(|s| !s.is_empty())
}

async fn create(State(st): State<AppState>, h: HeaderMap) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    match st.svc.wallet.begin_create() {
        Ok((words, quiz)) => ok(json!({"ok": true, "words": words, "quiz": quiz})),
        Err(e) => err(StatusCode::CONFLICT, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ConfirmBody {
    /// word index (as text, 0-based) -> chosen word
    answers: std::collections::HashMap<String, String>,
    passphrase: Option<String>,
}
async fn confirm(State(st): State<AppState>, h: HeaderMap, Json(b): Json<ConfirmBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let answers: Vec<(usize, String)> = b.answers.into_iter().filter_map(|(k, v)| k.parse().ok().map(|i| (i, v))).collect();
    match st.svc.wallet.confirm_create(&answers, pass(&b.passphrase)) {
        Ok(_) => ok(json!({"ok": true, "wallet": wallet_json(&st.svc)})),
        Err(e) => err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ImportBody {
    phrase: String,
    passphrase: Option<String>,
}
async fn import(State(st): State<AppState>, h: HeaderMap, Json(b): Json<ImportBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    match st.svc.wallet.import(&b.phrase, pass(&b.passphrase)) {
        Ok(_) => ok(json!({"ok": true, "wallet": wallet_json(&st.svc)})),
        Err(e) => err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[derive(Deserialize)]
struct PassBody {
    passphrase: Option<String>,
}
async fn unlock(State(st): State<AppState>, h: HeaderMap, Json(b): Json<PassBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    // Argon2 takes ~100 ms of CPU: keep it off the async threads.
    let svc = st.svc.clone();
    let p = b.passphrase.clone();
    let r = tokio::task::spawn_blocking(move || svc.wallet.unlock(pass(&p))).await;
    match r {
        Ok(Ok(_)) => ok(json!({"ok": true, "wallet": wallet_json(&st.svc)})),
        Ok(Err(e)) => err(StatusCode::UNAUTHORIZED, e.to_string()),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "unlock failed"),
    }
}

#[derive(Deserialize)]
struct RevealBody {
    ack: String,
    passphrase: Option<String>,
}
static LAST_REVEAL: AtomicU64 = AtomicU64::new(0);
async fn reveal(State(st): State<AppState>, h: HeaderMap, Json(b): Json<RevealBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    if b.ack != REVEAL_ACK {
        return err(StatusCode::BAD_REQUEST, "missing confirmation");
    }
    // At most one attempt every 3 seconds (slows down guessing the passphrase).
    let now = profito_core::now_ms();
    let last = LAST_REVEAL.swap(now, Ordering::SeqCst);
    if now.saturating_sub(last) < 3_000 {
        return err(StatusCode::TOO_MANY_REQUESTS, "wait a few seconds");
    }
    let svc = st.svc.clone();
    let p = b.passphrase.clone();
    let r = tokio::task::spawn_blocking(move || svc.wallet.reveal(pass(&p)).map(|s| s.expose().split(' ').map(String::from).collect::<Vec<_>>())).await;
    match r {
        Ok(Ok(words)) => ok(json!({"ok": true, "words": words})),
        Ok(Err(e)) => err(StatusCode::UNAUTHORIZED, e.to_string()),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "reveal failed"),
    }
}

async fn money(State(st): State<AppState>) -> Response {
    let mode = st.engine.hub().mode();
    let mut out = json!({"mode": mode.key(), "wallet": wallet_json(&st.svc)});
    if st.svc.wallet.active().is_some() {
        match st.svc.balances(false).await {
            Ok(b) => {
                let sol_usd = st.engine.quotes(&[profito_wallet::tx::WSOL.to_string()]).await.first().map(|q| q.price_usd).unwrap_or(0.0);
                out["chain"] = json!({"address": b.address, "sol": b.sol, "usdc": b.usdc, "solUsd": sol_usd, "tokens": b.tokens, "rpc": st.svc.rpc_host()});
            }
            Err(e) => out["chainError"] = json!(e),
        }
    }
    ok(out)
}

#[derive(Deserialize)]
struct PrepareBody {
    asset: Asset,
    to: String,
    amount: Option<f64>,
}
async fn wd_prepare(State(st): State<AppState>, h: HeaderMap, Json(b): Json<PrepareBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    match st.svc.prepare_withdraw(b.asset, &b.to, b.amount).await {
        Ok(p) => ok(json!({"ok": true, "preview": p})),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
#[derive(Deserialize)]
struct TokenBody {
    token: String,
}
async fn wd_confirm(State(st): State<AppState>, h: HeaderMap, Json(b): Json<TokenBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let hub = st.engine.hub().clone();
    let live = hub.mode() == Mode::Live;
    let r = st
        .svc
        .confirm_withdraw_then(&b.token, |done| {
            // Cash in the books drops by what left; a withdrawal is not a loss for the daily stop.
            if live && done.asset == Asset::Usdc {
                let cash = hub.snapshot().status.cash;
                hub.sync_cash((cash - done.amount).max(0.0));
                hub.adjust_baseline(-done.amount);
            }
        })
        .await;
    match r {
        Ok(d) => ok(json!({"ok": true, "done": d})),
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
    }
}

// ───────── history ─────────
fn history(st: &AppState) -> Vec<Value> {
    let mode = st.engine.hub().mode().key();
    let mut items: Vec<Value> = vec![];
    for t in st.svc.store.trades(mode, 500).unwrap_or_default() {
        items.push(json!({"id": format!("PF-{}", 31000 + t.id), "k": "op", "coin": t.coin, "title": format!("Venta {}", t.coin.symbol), "sub": "Venta", "amt": t.proceeds, "fee": 0.0, "ts": t.closed_at, "st": "ok", "sig": t.sell_tx, "trade": t, "side": "sell"}));
        items.push(json!({"id": format!("PB-{}", 31000 + t.id), "k": "op", "coin": t.coin, "title": format!("Compra {}", t.coin.symbol), "sub": "Compra", "amt": -t.cost, "fee": 0.0, "ts": t.opened_at, "st": "ok", "sig": t.buy_tx, "side": "buy"}));
    }
    for m in st.svc.store.movements(mode, 500).unwrap_or_default() {
        items.push(movement_json(&m));
    }
    items.sort_by(|a, b| b["ts"].as_u64().cmp(&a["ts"].as_u64()));
    items
}
fn movement_json(m: &Movement) -> Value {
    json!({"id": format!("MV-{}", m.id), "k": m.kind, "title": m.title, "sub": m.sub, "amt": m.amount, "fee": m.fee, "ts": m.ts, "st": m.status, "sig": m.sig})
}
async fn movements(State(st): State<AppState>) -> Response {
    ok(json!({"items": history(&st)}))
}
async fn movements_csv(State(st): State<AppState>) -> Response {
    let mut out = String::from("date_utc,type,detail,amount_usd,status,transaction\n");
    for i in history(&st) {
        let ts = i["ts"].as_u64().unwrap_or(0);
        let q = |v: &Value| format!("\"{}\"", v.as_str().unwrap_or("").replace('"', "'"));
        out.push_str(&format!("{},{},{},{:.2},{},{}\n", iso(ts), i["k"].as_str().unwrap_or(""), q(&i["title"]), i["amt"].as_f64().unwrap_or(0.0), i["st"].as_str().unwrap_or(""), i["sig"].as_str().unwrap_or("")));
    }
    ([(header::CONTENT_TYPE, "text/csv; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"profito-movimientos.csv\"")], out).into_response()
}
/// UTC `YYYY-MM-DD HH:MM:SS` from epoch milliseconds (civil-from-days, no date crate needed).
fn iso(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

// ───────── settings and mode ─────────
async fn settings(State(st): State<AppState>) -> Response {
    let running = st.engine.hub().mode();
    let saved = st.svc.mode();
    let l = &st.svc.cfg.live;
    ok(json!({
        "mode": running.key(),
        "savedMode": saved.key(),
        "liveConfirmText": LIVE_CONFIRM,
        "revealAckText": REVEAL_ACK,
        "rpcHost": st.svc.rpc_host(),
        "rpcDefault": st.svc.is_default_rpc(),
        "wsHost": st.svc.ws_url().map(|u| u.split("://").nth(1).unwrap_or("").split(['/', '?']).next().unwrap_or("").to_string()),
        "wsCustom": st.svc.has_custom_ws(),
        "rpcPublic": st.svc.rpc().is_public(),
        "wallet": wallet_json(&st.svc),
        "limits": {
            "maxSolPerTx": l.max_sol_per_tx, "maxUsdPerBuy": l.max_usd_per_buy, "buySlippageBps": l.buy_slippage_bps,
            "sellSlippageBps": l.sell_slippage_bps, "exitSlippageBps": l.exit_slippage_bps, "maxPriceImpact": l.max_price_impact_pct,
            "priorityLevel": l.priority_level, "priorityMaxLamports": l.priority_fee_max_lamports, "minSolReserve": l.min_sol_reserve,
        },
        "config": "profito.toml",
    }))
}
#[derive(Deserialize)]
struct SettingsBody {
    #[serde(rename = "rpcUrl")]
    rpc_url: Option<String>,
    /// Optional WebSocket for instant wallet tracking ("" = automatic).
    #[serde(rename = "wsUrl")]
    ws_url: Option<String>,
}
async fn set_settings(State(st): State<AppState>, h: HeaderMap, Json(b): Json<SettingsBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    if let Some(u) = b.rpc_url {
        if let Err(e) = st.svc.set_rpc_url(&u) {
            return err(StatusCode::BAD_REQUEST, e);
        }
    }
    if let Some(u) = b.ws_url {
        if let Err(e) = st.svc.set_ws_url(&u) {
            return err(StatusCode::BAD_REQUEST, e);
        }
    }
    st.admin.apply_usage_settings(&st.svc);
    ok(json!({"ok": true, "rpcHost": st.svc.rpc_host()}))
}

#[derive(Deserialize)]
struct ModeBody {
    mode: String,
    confirm: Option<String>,
}
async fn set_mode(State(st): State<AppState>, h: HeaderMap, Json(b): Json<ModeBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let Some(target) = Mode::from_key(&b.mode) else { return err(StatusCode::BAD_REQUEST, "mode must be paper or live") };
    let current = st.engine.hub().mode();
    if target == current && st.svc.mode() == target {
        return ok(json!({"ok": true, "restart": false}));
    }
    match target {
        Mode::Live => {
            if b.confirm.as_deref() != Some(LIVE_CONFIRM) {
                return err(StatusCode::BAD_REQUEST, "real money needs the explicit confirmation");
            }
            if st.svc.wallet.active().is_none() {
                return err(StatusCode::CONFLICT, "Crea o desbloquea tu wallet antes de usar dinero real");
            }
            if let Err(e) = st.svc.balances(true).await {
                return err(StatusCode::BAD_GATEWAY, format!("No se puede leer tu wallet en Solana ({e}). Revisa el endpoint RPC."));
            }
        }
        Mode::Paper => {
            if current == Mode::Live && !st.engine.hub().positions().is_empty() {
                return err(StatusCode::CONFLICT, "Vende tus monedas abiertas antes de volver al modo papel: los agentes dejarían de vigilarlas.");
            }
        }
    }
    if let Err(e) = st.svc.save_mode(target) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    // Let this response go out, then ask the daemon to rebuild the engine in the new mode.
    let svc = st.svc.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        svc.restart.notify_one();
    });
    ok(json!({"ok": true, "restart": true, "mode": target.key()}))
}


#[cfg(test)]
pub(crate) fn iso_for_test(ms: u64) -> String {
    iso(ms)
}
