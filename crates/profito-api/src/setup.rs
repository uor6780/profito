//! First-run setup ("one card, one block"), as automated as it truly can be today.
//!
//! * `GET  /api/setup`: what is already configured (wallet, AI key, data source, funding link, done flag)
//! * `POST /api/setup/data`: optional paid data upgrade. Paste a Helius key; it is checked with one cheap call
//!   (`getBlockHeight`) and only then stored (as the RPC address, never shown or logged)
//! * `POST /api/setup/open`: opens a FIXED set of pages in the system browser (never a URL from the page)
//! * `POST /api/setup/finish`: marks setup done and (re)starts the agents; paper mode unless you switched it on
//!
//! The AI key goes through `POST /api/ai/key` (already validated against Typesafe with `GET /v1/models`).
//! Nothing here can create accounts or pay: Typesafe has no key/payment API and Helius signup happens in its own CLI.
use crate::{err, ok, sensitive, AppState};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use profito_agents::Advisor;
use profito_solana::Rpc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

/// Settings key: the first-run sheets are done (or skipped on purpose).
pub const SETTING_SETUP_DONE: &str = "setup_done";
const TYPESAFE_CONSOLE: &str = "https://console.typesafe.ai/keys";
const HELIUS_DOCS: &str = "https://www.helius.dev/docs/agents/cli";

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/setup", get(status)).route("/api/setup/data", post(data)).route("/api/setup/open", post(open)).route("/api/setup/finish", post(finish))
        .route("/api/open_url", post(open_url))
        .route("/api/app", get(app_get))
        .route("/api/app/update", post(app_update))
        .route("/api/app/autostart", post(app_autostart))
}

/// The on-ramp link for this address (the address is public). `None` without a wallet.
pub fn onramp_link(template: &str, address: &str) -> Option<String> {
    if address.is_empty() || !address.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(template.replace("{address}", address))
}

/// A Helius key is a UUID; accept letters, digits and dashes only (it ends up inside a URL).
pub fn valid_helius_key(k: &str) -> bool {
    (8..=64).contains(&k.len()) && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn data_json(st: &AppState) -> Value {
    let custom = st.svc.rpc_is_custom();
    json!({"custom": custom, "rpcHost": st.svc.rpc_host(), "instant": st.svc.ws_url().is_some()})
}

async fn status(State(st): State<AppState>) -> Response {
    let w = st.svc.wallet.status();
    let snap = serde_json::to_value(st.engine.hub().snapshot()).unwrap_or(Value::Null);
    let done = st.svc.store.get_setting(SETTING_SETUP_DONE).ok().flatten().as_deref() == Some("1");
    let cfg = st.admin.cfg.cfg();
    let onramp = w.address.as_deref().and_then(|a| onramp_link(&cfg.funding.onramp_url, a));
    ok(json!({
        "done": done,
        "mode": st.engine.hub().mode().key(),
        "wallet": {"exists": w.exists, "unlocked": w.unlocked, "address": w.address},
        "ai": {"hasKey": st.admin.has_ai_key(), "advisor": st.admin.advisor.name()},
        "data": data_json(&st),
        "market": snap["meta"]["market"],
        "hasOnramp": onramp.is_some(),
        "helius": {"steps": ["npx helius-cli keygen", "npx helius-cli signup", "npx helius-cli pay"], "docs": HELIUS_DOCS},
    }))
}

#[derive(Deserialize)]
struct DataBody {
    /// A Helius API key; an empty string goes back to the free public RPC.
    key: String,
}

async fn data(State(st): State<AppState>, h: HeaderMap, Json(b): Json<DataBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let key = b.key.trim();
    if key.is_empty() {
        return match st.svc.set_rpc_url("").and_then(|_| st.svc.set_ws_url("")) {
            Ok(()) => {
                st.admin.apply_usage_settings(&st.svc);
                ok(json!({"ok": true, "data": data_json(&st)}))
            }
            Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
    }
    if !valid_helius_key(key) {
        return err(StatusCode::BAD_REQUEST, "Esa clave no tiene un formato válido");
    }
    let url = format!("{}/?api-key={key}", st.admin.helius_base.trim_end_matches('/'));
    // The cheapest real call: it proves the key works before it replaces the free public node.
    let rpc = match Rpc::new(&url) {
        Ok(r) => r,
        Err(e) => return err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    match tokio::time::timeout(Duration::from_secs(10), rpc.block_height()).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            let m = e.to_string();
            let denied = m.contains("401") || m.contains("403") || m.to_lowercase().contains("api key") || m.to_lowercase().contains("unauthorized");
            return err(StatusCode::BAD_REQUEST, if denied { "Helius no acepta esa clave. Revísala con `helius keygen` o en su panel".to_string() } else { "No pude comprobar la clave ahora (sin conexión con Helius). No se ha guardado".to_string() });
        }
        Err(_) => return err(StatusCode::BAD_GATEWAY, "Helius no responde. No se ha guardado la clave"),
    }
    if let Err(e) = st.svc.set_rpc_url(&url) {
        return err(StatusCode::BAD_REQUEST, e);
    }
    // Helius serves the WebSocket on the same address: instant detection of tracked wallets.
    let _ = st.svc.set_ws_url(&url.replacen("https://", "wss://", 1));
    st.admin.apply_usage_settings(&st.svc);
    ok(json!({"ok": true, "data": data_json(&st)}))
}

#[derive(Deserialize)]
struct OpenBody {
    target: String,
}

async fn open(State(st): State<AppState>, h: HeaderMap, Json(b): Json<OpenBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let url = match b.target.as_str() {
        "typesafe" => TYPESAFE_CONSOLE.to_string(),
        "helius" => HELIUS_DOCS.to_string(),
        "onramp" => {
            let w = st.svc.wallet.status();
            match w.address.as_deref().and_then(|a| onramp_link(&st.admin.cfg.cfg().funding.onramp_url, a)) {
                Some(u) => u,
                None => return err(StatusCode::CONFLICT, "Primero crea o importa tu wallet"),
            }
        }
        _ => return err(StatusCode::BAD_REQUEST, "destino desconocido"),
    };
    if st.admin.can_open_folder {
        let cmd = if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" };
        if std::process::Command::new(cmd).arg(&url).spawn().is_err() {
            return err(StatusCode::INTERNAL_SERVER_ERROR, format!("No pude abrir el navegador. Abre esta dirección: {url}"));
        }
    }
    // The address is public, but do not echo the full on-ramp link back for no reason.
    ok(json!({"ok": true, "target": b.target, "host": url.split("://").nth(1).unwrap_or("").split(['/', '?']).next().unwrap_or("")}))
}

async fn finish(State(st): State<AppState>, h: HeaderMap) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    if let Err(e) = st.svc.store.set_setting(SETTING_SETUP_DONE, "1") {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    st.engine.resume();
    let w = st.svc.wallet.status();
    ok(json!({
        "ok": true,
        "mode": st.engine.hub().mode().key(),
        "steps": {"ai": st.admin.has_ai_key(), "data": true, "wallet": w.exists},
        "advisor": st.admin.advisor.name(),
    }))
}

// ───────── desktop shell: version, pending update, open at login ─────────
async fn app_get(State(st): State<AppState>) -> Response {
    let b = st.admin.bridge();
    ok(json!({"desktop": b.desktop, "version": b.version, "update": b.update(), "autostart": b.autostart()}))
}

async fn app_update(State(st): State<AppState>, h: HeaderMap) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let b = st.admin.bridge();
    if b.update().is_none() {
        return err(StatusCode::CONFLICT, "No hay ninguna actualización pendiente");
    }
    if !b.send(crate::AppCmd::InstallUpdate) {
        return err(StatusCode::CONFLICT, "Las actualizaciones automáticas solo existen en la app de escritorio");
    }
    ok(json!({"ok": true}))
}

#[derive(Deserialize)]
struct AutostartBody {
    enabled: bool,
}
async fn app_autostart(State(st): State<AppState>, h: HeaderMap, Json(b): Json<AutostartBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let br = st.admin.bridge();
    if !br.desktop || !br.send(crate::AppCmd::SetAutostart(b.enabled)) {
        return err(StatusCode::CONFLICT, "Abrir al iniciar sesión solo existe en la app de escritorio");
    }
    ok(json!({"ok": true, "autostart": b.enabled}))
}

// ───────── links in the desktop window ─────────
/// Hosts the page may open in the system browser (explorer, coin pages, the guides). Nothing else.
const OPEN_HOSTS: [&str; 7] = ["solscan.io", "dexscreener.com", "console.typesafe.ai", "docs.typesafe.ai", "helius.dev", "github.com", "kolscan.io"];

/// `https://host/...` with an allowed host (or a subdomain of one); no credentials, no odd characters.
pub fn allowed_link(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    if u.len() > 600 || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.contains('@') || host.contains(':') {
        return false;
    }
    OPEN_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

#[derive(Deserialize)]
struct UrlBody {
    url: String,
}
async fn open_url(State(st): State<AppState>, h: HeaderMap, Json(b): Json<UrlBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    if !allowed_link(&b.url) {
        return err(StatusCode::BAD_REQUEST, "Esa dirección no se puede abrir desde Profito");
    }
    if st.admin.can_open_folder {
        let cmd = if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" };
        let _ = std::process::Command::new(cmd).arg(&b.url).spawn();
    }
    ok(json!({"ok": true}))
}
