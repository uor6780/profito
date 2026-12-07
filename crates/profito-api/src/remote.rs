//! Phone remote (M5): control Profito from an iPhone or Android phone, with no Profito server in between.
//!
//! Two listeners exist, and they are different routers:
//! * the **desktop** one (`server.port`, loopback only): everything, including the "Conectar móvil" sheet endpoints (`/api/remote*`);
//! * the **remote** one (`remote.port`, bound to the LAN only after the user switches on "Conectar móvil"): the web UI as an
//!   installable PWA, `POST /r/pair`, and a short **allow-list** of signed API calls (state, pause, resume, sell, sell all, risk).
//!   Everything else under `/api/` answers `403 desktop_only` (withdraw, live-mode switch, recovery phrase, settings, wallet...).
//!
//! Authentication (no TLS on a home network, so the protection is in the application layer; see SECURITY.md for what it does NOT give):
//! * Pairing: the QR holds `http://LAN-IP:port/#p=TOKEN`. The fragment never travels on the wire. The phone makes its own random
//!   device key `K`, sends only `SK = SHA-256(K)` plus `HMAC(TOKEN, "pair1" ‖ name ‖ SK)`; the server proves it knew the token in its
//!   answer. The token is single use, expires (default 120 s) and is burned after 5 wrong tries. `K` never leaves the phone.
//! * Every later request is signed: `proof = K xor HMAC-SHA256(SK, canonical)`, where `canonical` covers the method, the path and query,
//!   a timestamp, a random nonce and the SHA-256 of the body. The server keeps only `SK` (a hash of the key): it recovers `K'` from the
//!   proof and checks `SHA-256(K') == SK`. Requests older than 60 s and repeated nonces are refused (replay protection).
//! * Rate limits per IP and per device; repeated bad signatures lock the IP out for a minute.
use crate::{AppState, err, ok, sensitive};
use axum::body::{to_bytes, Body};
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use profito_config::RemoteCfg;
use profito_store::Store;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tower_http::services::ServeDir;

pub const SETTING_DEVICES: &str = "remote.devices";
pub const SETTING_ENABLED: &str = "remote.enabled";

/// A signed request is only valid this long around the server clock.
pub const MAX_SKEW_MS: u64 = 60_000;
const NONCE_KEEP_MS: u64 = 2 * MAX_SKEW_MS + 30_000;
const BODY_LIMIT: usize = 64 * 1024;
const AUTH_FAILS_BEFORE_LOCK: u32 = 10;
const IP_REQ_PER_MIN: u32 = 600;
const IP_PAIR_PER_MIN: u32 = 10;
const DEVICE_REQ_PER_MIN: u32 = 240;
const MAX_WS_PER_DEVICE: u32 = 3;
const PAIR_TRIES: u8 = 5;

type HmacSha256 = Hmac<Sha256>;

// ───────────────────────── crypto helpers (also used by the tests as the "phone") ─────────────────────────

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
pub fn hmac256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut m = HmacSha256::new_from_slice(key).expect("HMAC takes any key length");
    m.update(data);
    m.finalize().into_bytes().into()
}
pub fn b64(data: &[u8]) -> String {
    B64.encode(data)
}
pub fn unb64(s: &str) -> Option<Vec<u8>> {
    B64.decode(s.as_bytes()).ok()
}
pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}
/// Constant-time equality (length leaks, content does not).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}
fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b
}

/// What a request signs: `PROFITO1 \n METHOD \n target \n ts \n nonce \n sha256(body)`.
pub fn canonical(method: &str, target: &str, ts: &str, nonce: &str, body: &[u8]) -> String {
    format!("PROFITO1\n{method}\n{target}\n{ts}\n{nonce}\n{}", hex(&sha256(body)))
}
/// The proof a phone sends: its device key `k`, masked with `HMAC(SHA-256(k), message)`.
pub fn make_proof(k: &[u8; 32], message: &str) -> [u8; 32] {
    let mask = hmac256(&sha256(k), message.as_bytes());
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = k[i] ^ mask[i];
    }
    out
}
/// Server side: does `proof` open to a key whose hash is `sk`?
pub fn check_proof(sk: &[u8], message: &str, proof: &[u8]) -> bool {
    if sk.len() != 32 || proof.len() != 32 {
        return false;
    }
    let mask = hmac256(sk, message.as_bytes());
    let mut k = [0u8; 32];
    for i in 0..32 {
        k[i] = proof[i] ^ mask[i];
    }
    ct_eq(&sha256(&k), sk)
}
fn pair_mac(token: &[u8], name: &str, sk_b64: &str) -> [u8; 32] {
    hmac256(token, format!("pair1\n{name}\n{sk_b64}").as_bytes())
}
fn pair_reply_mac(token: &[u8], id: &str, computer: &str) -> [u8; 32] {
    hmac256(token, format!("ok1\n{id}\n{computer}").as_bytes())
}
/// What a phone sends to `POST /r/pair` (used by the tests; the web client does the same in JS).
pub fn pair_request(token_b64: &str, name: &str, k: &[u8; 32]) -> Option<Value> {
    let token = unb64(token_b64)?;
    let sk = b64(&sha256(k));
    let mac = b64(&pair_mac(&token, name, &sk));
    Some(json!({"name": name, "sk": sk, "mac": mac}))
}

// ───────────────────────── rate limiting ─────────────────────────

/// Fixed-window counters keyed by string (an IP, a device).
#[derive(Default)]
pub struct Limiter {
    map: HashMap<String, (u64, u32)>,
}
impl Limiter {
    /// Counts one hit; returns how many hits the key has in the current window.
    pub fn bump(&mut self, key: &str, now: u64, window_ms: u64) -> u32 {
        if self.map.len() > 4096 {
            self.map.retain(|_, (start, _)| now.saturating_sub(*start) < window_ms * 2);
        }
        let e = self.map.entry(key.to_string()).or_insert((now, 0));
        if now.saturating_sub(e.0) >= window_ms {
            *e = (now, 0);
        }
        e.1 += 1;
        e.1
    }
    pub fn peek(&self, key: &str, now: u64, window_ms: u64) -> u32 {
        match self.map.get(key) {
            Some((start, n)) if now.saturating_sub(*start) < window_ms => *n,
            _ => 0,
        }
    }
}

// ───────────────────────── devices and pairing ─────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// `base64url(SHA-256(device key))`: the key itself is only on the phone.
    pub sk: String,
    pub created_ms: u64,
    pub last_seen_ms: u64,
}

struct Pairing {
    token: [u8; 16],
    expires_ms: u64,
    tries: u8,
}

#[derive(Debug, PartialEq)]
pub enum AuthError {
    /// Wrong or missing credentials (also: unknown or revoked device). Deliberately not more specific.
    Unauthorized,
    /// The timestamp is off: the client should adjust its clock offset to `server_ms` and retry once.
    Stale { server_ms: u64 },
    Locked,
    TooMany,
}
#[derive(Debug, PartialEq)]
pub enum PairError {
    NoPairing,
    Expired,
    BadMac,
    Full,
    BadInput,
    TooMany,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

pub struct Remote {
    store: Option<Arc<Store>>,
    pub cfg: RemoteCfg,
    computer: String,
    devices: Mutex<Vec<Device>>,
    pairing: Mutex<Option<Pairing>>,
    nonces: Mutex<HashMap<String, VecDeque<(u64, String)>>>,
    limiter: Mutex<Limiter>,
    ws_open: Mutex<HashMap<String, u32>>,
    enabled: watch::Sender<bool>,
    /// Bumped when the daemon restarts its engine (mode switch): open phone sockets belong to the old engine and must reconnect.
    epoch: watch::Sender<u64>,
    listening: AtomicBool,
    listen_error: Mutex<Option<String>>,
    last_persist: Mutex<u64>,
    clock: Clock,
}

impl Remote {
    pub fn new(store: Option<Arc<Store>>, cfg: RemoteCfg) -> Arc<Remote> {
        let name = cfg.computer_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(detect_computer_name);
        Self::with_clock(store, cfg, name, Box::new(profito_core::now_ms))
    }
    pub fn with_clock(store: Option<Arc<Store>>, cfg: RemoteCfg, computer: String, clock: Clock) -> Arc<Remote> {
        let devices: Vec<Device> = store
            .as_ref()
            .and_then(|s| s.get_setting(SETTING_DEVICES).ok().flatten())
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        let saved = store.as_ref().and_then(|s| s.get_setting(SETTING_ENABLED).ok().flatten());
        let on = match saved.as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => cfg.enabled,
        };
        Arc::new(Remote {
            store,
            cfg,
            computer: clean_text(&computer, 40).unwrap_or_else(|| "tu ordenador".into()),
            devices: Mutex::new(devices),
            pairing: Mutex::new(None),
            nonces: Mutex::default(),
            limiter: Mutex::default(),
            ws_open: Mutex::default(),
            enabled: watch::channel(on).0,
            epoch: watch::channel(0).0,
            listening: AtomicBool::new(false),
            listen_error: Mutex::new(None),
            last_persist: Mutex::new(0),
            clock,
        })
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }
    pub fn computer(&self) -> &str {
        &self.computer
    }
    pub fn enabled(&self) -> bool {
        *self.enabled.borrow()
    }
    pub fn listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }
    pub fn listen_error(&self) -> Option<String> {
        self.listen_error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// Switch the phone listener on or off (remembered across restarts). Switching off also drops the pairing QR and every open socket.
    pub fn set_enabled(&self, on: bool) {
        if let Some(s) = &self.store {
            let _ = s.set_setting(SETTING_ENABLED, if on { "1" } else { "0" });
        }
        if !on {
            *self.pairing.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        self.enabled.send_replace(on);
    }
    /// The phone listener's task was aborted (engine restart or quit).
    pub fn mark_stopped(&self) {
        self.listening.store(false, Ordering::Relaxed);
    }
    /// On for this run only (`--remote`): not remembered.
    pub fn force_enabled(&self) {
        self.enabled.send_replace(true);
    }
    /// The engine restarted: open phone sockets are stale.
    pub fn new_session(&self) {
        self.epoch.send_modify(|e| *e += 1);
    }

    fn save_devices(&self, devs: &[Device]) {
        if let Some(s) = &self.store {
            if let Ok(j) = serde_json::to_string(devs) {
                let _ = s.set_setting(SETTING_DEVICES, &j);
            }
        }
    }
    pub fn devices(&self) -> Vec<Device> {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn device_exists(&self, id: &str) -> bool {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|d| d.id == id)
    }
    pub fn revoke(&self, id: &str) -> bool {
        let mut d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        let n = d.len();
        d.retain(|x| x.id != id);
        let removed = d.len() != n;
        if removed {
            self.save_devices(&d);
            self.nonces.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        }
        removed
    }

    /// A fresh single-use pairing token (replaces any older one). Returns `(token, seconds valid)`.
    pub fn new_pairing(&self) -> (String, u64) {
        let token = random_bytes::<16>();
        let secs = self.cfg.pairing_secs;
        *self.pairing.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pairing { token, expires_ms: self.now() + secs * 1000, tries: 0 });
        (b64(&token), secs)
    }
    pub fn cancel_pairing(&self) {
        *self.pairing.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    pub fn pairing_left_secs(&self) -> Option<u64> {
        let p = self.pairing.lock().unwrap_or_else(|e| e.into_inner());
        p.as_ref().filter(|p| p.expires_ms > self.now()).map(|p| (p.expires_ms - self.now()).div_ceil(1000))
    }

    /// Phone side of the handshake arrives here. On success returns the new device id and the server's proof of the token.
    pub fn pair(&self, name: &str, sk_b64: &str, mac_b64: &str, ip: &str) -> Result<(String, String), PairError> {
        let now = self.now();
        if self.limiter.lock().unwrap_or_else(|e| e.into_inner()).bump(&format!("pair:{ip}"), now, 60_000) > IP_PAIR_PER_MIN {
            return Err(PairError::TooMany);
        }
        let sk = unb64(sk_b64).filter(|b| b.len() == 32).ok_or(PairError::BadInput)?;
        let mac = unb64(mac_b64).filter(|b| b.len() == 32).ok_or(PairError::BadInput)?;
        let name = clean_text(name, 40).ok_or(PairError::BadInput)?;
        let mut p = self.pairing.lock().unwrap_or_else(|e| e.into_inner());
        let pr = p.as_mut().ok_or(PairError::NoPairing)?;
        if pr.expires_ms <= now {
            *p = None;
            return Err(PairError::Expired);
        }
        // the phone MACs its name after cleaning it with the same rules as `clean_text`
        let want = pair_mac(&pr.token, &name, sk_b64);
        if !ct_eq(&want, &mac) {
            pr.tries += 1;
            if pr.tries >= PAIR_TRIES {
                *p = None;
            }
            return Err(PairError::BadMac);
        }
        let mut devs = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        if devs.len() >= self.cfg.max_devices {
            return Err(PairError::Full);
        }
        let id = hex(&random_bytes::<8>());
        let reply = b64(&pair_reply_mac(&pr.token, &id, &self.computer));
        *p = None; // single use
        devs.push(Device { id: id.clone(), name, sk: b64(&sk), created_ms: now, last_seen_ms: now });
        self.save_devices(&devs);
        Ok((id, reply))
    }

    /// Checks one signed request. `target` is path+query as sent (`/ws` for sockets), `body` the raw body.
    #[allow(clippy::too_many_arguments)]
    pub fn authenticate(&self, ip: &str, method: &str, target: &str, device: &str, ts: &str, nonce: &str, sig: &str, body: &[u8]) -> Result<DeviceInfo, AuthError> {
        let now = self.now();
        let mut lim = self.limiter.lock().unwrap_or_else(|e| e.into_inner());
        if lim.peek(&format!("fail:{ip}"), now, 60_000) >= AUTH_FAILS_BEFORE_LOCK {
            return Err(AuthError::Locked);
        }
        let fail = |lim: &mut Limiter| {
            lim.bump(&format!("fail:{ip}"), now, 60_000);
            Err(AuthError::Unauthorized)
        };
        let dev = self.devices.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|d| d.id == device).cloned();
        let Some(dev) = dev else { return fail(&mut lim) };
        let (Some(sk), Some(proof)) = (unb64(&dev.sk), unb64(sig)) else { return fail(&mut lim) };
        if nonce.len() < 8 || nonce.len() > 64 || !nonce.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return fail(&mut lim);
        }
        if !check_proof(&sk, &canonical(method, target, ts, nonce, body), &proof) {
            return fail(&mut lim);
        }
        // From here the signature is genuine: only now spend memory on the nonce and look at the clock.
        let Ok(t) = ts.parse::<u64>() else { return fail(&mut lim) };
        if t.abs_diff(now) > MAX_SKEW_MS {
            return Err(AuthError::Stale { server_ms: now });
        }
        if lim.bump(&format!("dev:{}", dev.id), now, 60_000) > DEVICE_REQ_PER_MIN {
            return Err(AuthError::TooMany);
        }
        {
            let mut all = self.nonces.lock().unwrap_or_else(|e| e.into_inner());
            let q = all.entry(dev.id.clone()).or_default();
            while q.front().is_some_and(|(at, _)| now.saturating_sub(*at) > NONCE_KEEP_MS) {
                q.pop_front();
            }
            if q.iter().any(|(_, n)| n == nonce) {
                drop(all);
                return fail(&mut lim); // replay
            }
            q.push_back((now, nonce.to_string()));
        }
        drop(lim);
        self.touch(&dev.id, now);
        Ok(DeviceInfo { id: dev.id, name: dev.name })
    }

    fn touch(&self, id: &str, now: u64) {
        let mut d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(x) = d.iter_mut().find(|x| x.id == id) {
            x.last_seen_ms = now;
        }
        let mut lp = self.last_persist.lock().unwrap_or_else(|e| e.into_inner());
        if now.saturating_sub(*lp) > 60_000 {
            *lp = now;
            self.save_devices(&d);
        }
    }

    /// One IP may not hammer the listener at all (applies to every request, signed or not).
    pub fn ip_allowed(&self, ip: &str) -> bool {
        let now = self.now();
        self.limiter.lock().unwrap_or_else(|e| e.into_inner()).bump(&format!("ip:{ip}"), now, 60_000) <= IP_REQ_PER_MIN
    }

    /// The URL a phone should open (no token). `None` when this computer has no network address.
    pub fn base_url(&self) -> Option<String> {
        match &self.cfg.public_url {
            Some(u) => Some(u.trim_end_matches('/').to_string()),
            None => lan_ip().map(|ip| format!("http://{ip}:{}", self.cfg.port)),
        }
    }
    pub fn status_json(&self) -> Value {
        let now = self.now();
        json!({
            "enabled": self.enabled(), "listening": self.listening(), "error": self.listen_error(),
            "port": self.cfg.port, "computer": self.computer, "url": self.base_url(), "viaPublicUrl": self.cfg.public_url.is_some(),
            "devices": self.devices().iter().map(|d| json!({"id": d.id, "name": d.name, "createdMs": d.created_ms, "lastSeenMs": d.last_seen_ms})).collect::<Vec<_>>(),
            "maxDevices": self.cfg.max_devices, "pairingLeftSecs": self.pairing_left_secs(), "now": now,
        })
    }
}

/// Printable text only, trimmed, at most `max` characters (names come from a phone: never trusted).
pub fn clean_text(s: &str, max: usize) -> Option<String> {
    let t: String = s.chars().filter(|c| !c.is_control() && !matches!(c, '<' | '>' | '&' | '"' | '\'' | '`')).collect();
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    Some(t.chars().take(max).collect())
}

/// The computer's friendly name for "Conectado a ...".
pub fn detect_computer_name() -> String {
    let run = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd).args(args).output().ok().filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    };
    if cfg!(target_os = "macos") { run("scutil", &["--get", "ComputerName"]) } else { None }
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| run("hostname", &[]))
        .unwrap_or_else(|| "tu ordenador".into())
}

/// The address of this computer on the local network (the interface the OS would use to reach the Internet).
/// A UDP "connect" sends nothing: it only makes the OS pick a route.
pub fn lan_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// QR as `{size, bits}` for the sheet, or as terminal text for `profito pair`.
pub fn qr_json(text: &str) -> Value {
    use qrcode::{Color, QrCode};
    match QrCode::new(text.as_bytes()) {
        Ok(c) => {
            let bits: String = c.to_colors().iter().map(|k| if *k == Color::Dark { '1' } else { '0' }).collect();
            json!({"size": c.width(), "bits": bits})
        }
        Err(_) => Value::Null,
    }
}
pub fn qr_text(text: &str) -> String {
    use qrcode::{Color, QrCode};
    let Ok(c) = QrCode::new(text.as_bytes()) else { return String::new() };
    let n = c.width();
    let colors = c.to_colors();
    let dark = |x: i64, y: i64| x >= 0 && y >= 0 && (x as usize) < n && (y as usize) < n && colors[y as usize * n + x as usize] == Color::Dark;
    let mut out = String::new();
    let mut y = -2i64;
    while y < n as i64 + 2 {
        for x in -2i64..n as i64 + 2 {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
        y += 2;
    }
    out
}

// ───────────────────────── the listener ─────────────────────────

/// Runs the phone listener for one engine session: waits until the user switches it on, binds, serves, unbinds when switched off.
pub async fn serve_remote(remote: Arc<Remote>, router: Router) {
    let mut rx = remote.enabled.subscribe();
    loop {
        if !*rx.borrow() {
            if rx.changed().await.is_err() {
                return;
            }
            continue;
        }
        let addr = format!("{}:{}", remote.cfg.bind, remote.cfg.port);
        let listener = match bind_retry(&addr).await {
            Ok(l) => l,
            Err(e) => {
                let msg = format!("No se pudo abrir el puerto {} para el móvil ({e}). ¿Otra copia de Profito?", remote.cfg.port);
                tracing::warn!("{msg}");
                *remote.listen_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg);
                if rx.changed().await.is_err() {
                    return;
                }
                continue;
            }
        };
        *remote.listen_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
        remote.listening.store(true, Ordering::Relaxed);
        tracing::info!("phone remote listening on {addr} (only paired phones can use it)");
        let mut stop = rx.clone();
        let server = axum::serve(listener, router.clone().into_make_service_with_connect_info::<SocketAddr>());
        tokio::select! {
            r = server => { if let Err(e) = r { tracing::warn!("phone listener ended: {e}"); } }
            _ = async { let _ = stop.wait_for(|v| !*v).await; } => {}
        }
        remote.listening.store(false, Ordering::Relaxed);
        tracing::info!("phone remote stopped listening");
    }
}

async fn bind_retry(addr: &str) -> std::io::Result<tokio::net::TcpListener> {
    let mut last = None;
    for _ in 0..12 {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => return Ok(l),
            Err(e) => {
                last = Some(e);
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        }
    }
    Err(last.expect("one attempt at least"))
}

// ───────────────────────── remote router ─────────────────────────

#[derive(Clone, Debug)]
struct ClientIp(String);

const DESKTOP_ONLY: &str = "Esto solo se puede hacer desde tu ordenador.";

fn json_code(status: StatusCode, code: &str, msg: &str, extra: Value) -> Response {
    let mut v = json!({"ok": false, "error": msg, "code": code});
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    (status, Json(v)).into_response()
}

pub(crate) fn remote_router(st: AppState, ui_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/api/health", get(crate::health))
        .route("/api/state", get(crate::state))
        .route("/api/pause", post(crate::pause))
        .route("/api/resume", post(crate::resume))
        .route("/api/sell_all", post(crate::sell_all))
        .route("/api/sell/:id", post(crate::sell))
        .route("/api/risk", post(crate::risk))
        .route("/api/remote/me", get(me))
        .route("/api/remote/disconnect", post(disconnect))
        .route("/ws", get(remote_ws))
        // anything else under /api: withdraw, mode, wallet, settings, phrase... never from a phone
        .route("/api/*rest", any(desktop_only))
        .layer(middleware::from_fn_with_state(st.clone(), auth_mw));
    let mut app = Router::new().route("/r/pair", post(pair_handler)).route("/r/ping", get(|| async { Json(json!({"ok": true})) })).merge(api);
    app = match ui_dir.clone() {
        Some(d) => app.route("/", get(index)).route("/index.html", get(index)).fallback_service(ServeDir::new(d).append_index_html_on_directories(false)),
        None => app,
    };
    app.layer(middleware::from_fn_with_state(st.clone(), edge_mw)).with_state(st)
}

/// Outermost layer: client IP, per-IP rate limit, CORS (the Android app's page has another origin; auth is by signature, never cookies),
/// the server clock in every answer and a few hardening headers.
async fn edge_mw(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let remote = st.remote.clone();
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    let ip = client_ip(peer, req.headers(), remote.cfg.client_ip_header.as_deref());
    let mut resp = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else if !remote.ip_allowed(&ip) {
        json_code(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "Demasiadas peticiones. Espera un momento.", json!({}))
    } else {
        req.extensions_mut().insert(ClientIp(ip));
        next.run(req).await
    };
    let h = resp.headers_mut();
    h.insert("access-control-allow-origin", HeaderValue::from_static("*"));
    h.insert("access-control-allow-headers", HeaderValue::from_static("content-type, x-p-device, x-p-ts, x-p-nonce, x-p-sig"));
    h.insert("access-control-allow-methods", HeaderValue::from_static("GET, POST, OPTIONS"));
    h.insert("access-control-expose-headers", HeaderValue::from_static("x-p-time"));
    if let Ok(v) = HeaderValue::from_str(&remote.now().to_string()) {
        h.insert("x-p-time", v);
    }
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-cache"));
    resp
}

/// The address rate limits are keyed by: the TCP peer, or (only when that peer is this machine, i.e. a local tunnel / proxy) the
/// configured header. A phone on the LAN can never choose its own address this way.
fn client_ip(peer: Option<std::net::IpAddr>, headers: &HeaderMap, header: Option<&str>) -> String {
    let Some(peer) = peer else { return "unknown".into() };
    if peer.is_loopback() {
        if let Some(v) = header.and_then(|h| headers.get(h)).and_then(|v| v.to_str().ok()) {
            if let Some(ip) = v.split(',').next().and_then(|s| s.trim().parse::<std::net::IpAddr>().ok()) {
                return ip.to_string();
            }
        }
    }
    peer.to_string()
}

fn query_param(q: &str, key: &str) -> Option<String> {
    q.split('&').find_map(|kv| kv.strip_prefix(key).and_then(|r| r.strip_prefix('=')).map(|v| v.to_string()))
}

/// Verifies the signature of every `/api/*` call and of the WebSocket; on success the request carries the device and `X-Profito: 1`
/// (the signature is stronger than that header, and it lets the existing guarded handlers, e.g. selling in live mode, accept it).
async fn auth_mw(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let remote = st.remote.clone();
    let (mut parts, body) = req.into_parts();
    let ip = parts.extensions.get::<ClientIp>().map(|c| c.0.clone()).unwrap_or_default();
    let is_ws = parts.uri.path() == "/ws";
    let bytes = match to_bytes(body, BODY_LIMIT).await {
        Ok(b) => b,
        Err(_) => return json_code(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "Petición demasiado grande", json!({})),
    };
    let hv = |h: &str| parts.headers.get(h).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (device, ts, nonce, sig, target) = if is_ws {
        let q = parts.uri.query().unwrap_or("");
        (query_param(q, "d").unwrap_or_default(), query_param(q, "t").unwrap_or_default(), query_param(q, "n").unwrap_or_default(), query_param(q, "p").unwrap_or_default(), "/ws".to_string())
    } else {
        (hv("x-p-device"), hv("x-p-ts"), hv("x-p-nonce"), hv("x-p-sig"), parts.uri.path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default())
    };
    match remote.authenticate(&ip, parts.method.as_str(), &target, &device, &ts, &nonce, &sig, &bytes) {
        Ok(info) => {
            parts.extensions.insert(info);
            parts.headers.insert("x-profito", HeaderValue::from_static("1"));
            next.run(Request::from_parts(parts, Body::from(bytes))).await
        }
        Err(AuthError::Stale { server_ms }) => json_code(StatusCode::UNAUTHORIZED, "stale", "El reloj del móvil no coincide con el del ordenador", json!({"serverTime": server_ms})),
        Err(AuthError::Locked) => json_code(StatusCode::TOO_MANY_REQUESTS, "locked", "Demasiados intentos fallidos. Espera un minuto.", json!({})),
        Err(AuthError::TooMany) => json_code(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "Demasiadas peticiones. Espera un momento.", json!({})),
        Err(AuthError::Unauthorized) => json_code(StatusCode::UNAUTHORIZED, "unauthorized", "Este móvil ya no está conectado. Vuelve a escanear el código en tu ordenador.", json!({})),
    }
}

async fn desktop_only() -> Response {
    json_code(StatusCode::FORBIDDEN, "desktop_only", DESKTOP_ONLY, json!({}))
}

async fn me(State(st): State<AppState>, Extension(d): Extension<DeviceInfo>) -> Response {
    ok(json!({"ok": true, "deviceId": d.id, "name": d.name, "computer": st.remote.computer(), "mode": st.engine.hub().mode().key(),
        "allowed": ["state", "pause", "resume", "sell", "sell_all", "risk"], "desktopOnly": ["withdraw", "mode", "phrase", "settings", "wallet"]}))
}

async fn disconnect(State(st): State<AppState>, Extension(d): Extension<DeviceInfo>) -> Response {
    st.remote.revoke(&d.id);
    ok(json!({"ok": true}))
}

#[derive(Deserialize)]
struct PairBody {
    name: String,
    sk: String,
    mac: String,
}
async fn pair_handler(State(st): State<AppState>, Extension(ip): Extension<ClientIp>, Json(b): Json<PairBody>) -> Response {
    let r = &st.remote;
    if !r.enabled() {
        return json_code(StatusCode::SERVICE_UNAVAILABLE, "off", "Conectar móvil está desactivado en el ordenador", json!({}));
    }
    match r.pair(&b.name, &b.sk, &b.mac, &ip.0) {
        Ok((id, mac)) => {
            tracing::info!("a phone was paired");
            ok(json!({"ok": true, "deviceId": id, "computer": r.computer(), "mac": mac}))
        }
        Err(PairError::TooMany) => json_code(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "Demasiados intentos. Espera un minuto.", json!({})),
        Err(PairError::Full) => json_code(StatusCode::CONFLICT, "full", "Ya hay el máximo de móviles conectados. Desconecta alguno en el ordenador.", json!({})),
        Err(PairError::Expired) => json_code(StatusCode::GONE, "expired", "El código caducó. Genera otro en tu ordenador.", json!({})),
        Err(PairError::NoPairing) => json_code(StatusCode::GONE, "no_pairing", "No hay ningún código activo. Pulsa Conectar móvil en tu ordenador.", json!({})),
        Err(PairError::BadInput) => json_code(StatusCode::BAD_REQUEST, "bad_input", "Datos de emparejamiento no válidos", json!({})),
        Err(PairError::BadMac) => json_code(StatusCode::FORBIDDEN, "bad_code", "Código incorrecto", json!({})),
    }
}

/// `index.html` for phones: the same page, flagged as the remote layout and installable (manifest, icons, service worker).
async fn index(State(st): State<AppState>) -> Response {
    let Some(dir) = st.ui_dir.clone() else { return StatusCode::NOT_FOUND.into_response() };
    let Ok(html) = tokio::fs::read_to_string(dir.join("index.html")).await else { return StatusCode::NOT_FOUND.into_response() };
    const INJECT: &str = r##"<link rel="manifest" href="manifest.webmanifest"><meta name="theme-color" content="#000000"><meta name="mobile-web-app-capable" content="yes"><meta name="apple-mobile-web-app-capable" content="yes"><meta name="apple-mobile-web-app-status-bar-style" content="black"><meta name="apple-mobile-web-app-title" content="Profito"><link rel="apple-touch-icon" href="brand/icon-180.png"><script src="remote-flag.js"></script>"##;
    let html = html.replacen("</head>", &format!("{INJECT}</head>"), 1);
    let mut r = (StatusCode::OK, html).into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    r
}

async fn remote_ws(State(st): State<AppState>, Extension(d): Extension<DeviceInfo>, up: WebSocketUpgrade) -> Response {
    {
        let mut open = st.remote.ws_open.lock().unwrap_or_else(|e| e.into_inner());
        let n = open.entry(d.id.clone()).or_insert(0);
        if *n >= MAX_WS_PER_DEVICE {
            return json_code(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "Demasiadas conexiones abiertas de este móvil", json!({}));
        }
        *n += 1;
    }
    let remote = st.remote.clone();
    up.on_upgrade(move |sock| async move {
        let mut en = remote.enabled.subscribe();
        let mut ep = remote.epoch.subscribe();
        ep.mark_unchanged();
        let id = d.id.clone();
        let r2 = remote.clone();
        tokio::select! {
            _ = crate::pump(st, sock) => {}
            _ = async { let _ = en.wait_for(|v| !*v).await; } => {}
            _ = async { let _ = ep.changed().await; } => {}
            _ = async { loop { tokio::time::sleep(std::time::Duration::from_secs(3)).await; if !r2.device_exists(&id) { break; } } } => {}
        }
        let mut open = remote.ws_open.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = open.get_mut(&d.id) {
            *n = n.saturating_sub(1);
        }
    })
}

// ───────────────────────── desktop side: the "Conectar móvil" sheet ─────────────────────────

pub(crate) fn desktop_routes() -> Router<AppState> {
    Router::new()
        .route("/api/remote", get(status))
        .route("/api/remote/enable", post(enable))
        .route("/api/remote/pair", post(start_pairing))
        .route("/api/remote/cancel_pair", post(cancel_pairing))
        .route("/api/remote/revoke", post(revoke))
}

async fn status(State(st): State<AppState>) -> Response {
    ok(st.remote.status_json())
}
#[derive(Deserialize)]
struct EnableBody {
    enabled: bool,
}
async fn enable(State(st): State<AppState>, h: HeaderMap, Json(b): Json<EnableBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    st.remote.set_enabled(b.enabled);
    if b.enabled {
        // give the listener a moment so the sheet can show "listening" or the port error at once
        for _ in 0..20 {
            if st.remote.listening() || st.remote.listen_error().is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
    ok(st.remote.status_json())
}
async fn start_pairing(State(st): State<AppState>, h: HeaderMap) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let r = &st.remote;
    if !r.enabled() {
        return err(StatusCode::CONFLICT, "Primero activa Conectar móvil");
    }
    if r.devices().len() >= r.cfg.max_devices {
        return err(StatusCode::CONFLICT, "Ya hay el máximo de móviles conectados. Desconecta alguno.");
    }
    let Some(base) = r.base_url() else {
        return err(StatusCode::CONFLICT, "Este ordenador no está en ninguna red. Conéctalo al Wi-Fi.");
    };
    let (token, secs) = r.new_pairing();
    let url = format!("{base}/#p={token}");
    ok(json!({"ok": true, "url": url, "qr": qr_json(&url), "expiresInSecs": secs}))
}
async fn cancel_pairing(State(st): State<AppState>, h: HeaderMap) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    st.remote.cancel_pairing();
    ok(json!({"ok": true}))
}
#[derive(Deserialize)]
struct RevokeBody {
    id: String,
}
async fn revoke(State(st): State<AppState>, h: HeaderMap, Json(b): Json<RevokeBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    if st.remote.revoke(&b.id) {
        ok(st.remote.status_json())
    } else {
        err(StatusCode::NOT_FOUND, "Ese móvil ya no está en la lista")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    pub(crate) fn clocked(cfg: RemoteCfg) -> (Arc<Remote>, Arc<AtomicU64>) {
        let t = Arc::new(AtomicU64::new(1_700_000_000_000));
        let t2 = t.clone();
        (Remote::with_clock(None, cfg, "MacBook de casa".into(), Box::new(move || t2.load(Ordering::SeqCst))), t)
    }
    fn vectors() -> Value {
        serde_json::from_str(include_str!("../tests/remote-vectors.json")).unwrap()
    }

    #[test]
    fn rust_agrees_with_the_javascript_phone() {
        let v = vectors();
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        let k: [u8; 32] = unb64(&s("k_b64")).unwrap().try_into().unwrap();
        assert_eq!(b64(&sha256(&k)), s("sk_b64"));
        let msg = canonical("POST", "/api/risk", "1700000000000", "abcdef0123456789", br#"{"level":"suave"}"#);
        assert_eq!(msg, s("canonical"));
        assert_eq!(b64(&make_proof(&k, &msg)), s("proof_b64"));
        assert!(check_proof(&sha256(&k), &msg, &unb64(&s("proof_b64")).unwrap()));
        let token = unb64(&s("token_b64")).unwrap();
        assert_eq!(b64(&pair_mac(&token, "iPhone", &s("sk_b64"))), s("pair_mac_b64"));
        assert_eq!(b64(&pair_reply_mac(&token, "0011223344556677", "MacBook de casa")), s("reply_mac_b64"));
    }

    #[test]
    fn proof_is_bound_to_the_message_and_the_key() {
        let k = [7u8; 32];
        let sk = sha256(&k);
        let p = make_proof(&k, "m1");
        assert!(check_proof(&sk, "m1", &p));
        assert!(!check_proof(&sk, "m2", &p), "another message");
        assert!(!check_proof(&sha256(&[8u8; 32]), "m1", &p), "another key");
        let mut bad = p;
        bad[0] ^= 1;
        assert!(!check_proof(&sk, "m1", &bad));
        assert!(!check_proof(&sk, "m1", &p[..31]));
    }

    #[test]
    fn the_forwarded_address_is_trusted_only_from_this_machine() {
        let mut h = HeaderMap::new();
        h.insert("cf-connecting-ip", "203.0.113.9".parse().unwrap());
        let lo: std::net::IpAddr = "127.0.0.1".parse().unwrap();
        let lan: std::net::IpAddr = "192.168.1.20".parse().unwrap();
        assert_eq!(client_ip(Some(lo), &h, Some("cf-connecting-ip")), "203.0.113.9");
        assert_eq!(client_ip(Some(lan), &h, Some("cf-connecting-ip")), "192.168.1.20", "a LAN phone cannot pick its own address");
        assert_eq!(client_ip(Some(lo), &h, None), "127.0.0.1");
        h.insert("cf-connecting-ip", "not an ip".parse().unwrap());
        assert_eq!(client_ip(Some(lo), &h, Some("cf-connecting-ip")), "127.0.0.1");
        assert_eq!(client_ip(None, &h, None), "unknown");
    }

    #[test]
    fn limiter_counts_in_windows() {
        let mut l = Limiter::default();
        assert_eq!((l.bump("a", 0, 1000), l.bump("a", 10, 1000), l.bump("b", 10, 1000)), (1, 2, 1));
        assert_eq!(l.peek("a", 500, 1000), 2);
        assert_eq!(l.peek("a", 1000, 1000), 0, "window over");
        assert_eq!(l.bump("a", 1500, 1000), 1);
    }

    #[test]
    fn clean_text_drops_markup_and_control_chars() {
        assert_eq!(clean_text("  <b>iPhone</b> de Ana\u{7} ", 40).as_deref(), Some("biPhone/b de Ana"));
        assert_eq!(clean_text("<>", 10), None);
        assert_eq!(clean_text(&"x".repeat(100), 40).unwrap().len(), 40);
    }

    /// The phone side of pairing, as the web client does it.
    fn phone_pair(r: &Remote, token: &str, name: &str, k: &[u8; 32]) -> Result<(String, String), PairError> {
        let b = pair_request(token, name, k).unwrap();
        r.pair(name, b["sk"].as_str().unwrap(), b["mac"].as_str().unwrap(), "10.0.0.5")
    }

    #[test]
    fn pairing_is_single_use_expires_and_burns_after_wrong_tries() {
        let (r, clock) = clocked(RemoteCfg::default());
        let k = [1u8; 32];
        assert_eq!(phone_pair(&r, &b64(&[0u8; 16]), "iPhone", &k), Err(PairError::NoPairing));

        let (token, secs) = r.new_pairing();
        assert_eq!(secs, 120);
        let (id, reply) = phone_pair(&r, &token, "iPhone", &k).unwrap();
        // the computer proves it knew the token
        assert_eq!(reply, b64(&pair_reply_mac(&unb64(&token).unwrap(), &id, "MacBook de casa")));
        assert_eq!(r.devices().len(), 1);
        assert_eq!(r.devices()[0].sk, b64(&sha256(&k)), "only the hash of the key is kept");
        assert_eq!(phone_pair(&r, &token, "iPhone", &[2u8; 32]), Err(PairError::NoPairing), "single use");

        // expiry
        let (token, _) = r.new_pairing();
        clock.fetch_add(121_000, Ordering::SeqCst);
        assert_eq!(phone_pair(&r, &token, "iPhone 2", &[3u8; 32]), Err(PairError::Expired));

        // wrong token five times burns the pairing, even for the right token afterwards
        let (token, _) = r.new_pairing();
        let wrong = b64(&[9u8; 16]);
        for _ in 0..PAIR_TRIES {
            assert_eq!(phone_pair(&r, &wrong, "x", &[4u8; 32]), Err(PairError::BadMac));
        }
        assert_eq!(phone_pair(&r, &token, "iPhone 3", &[4u8; 32]), Err(PairError::NoPairing));
    }

    #[test]
    fn pairing_limits_devices_and_attempts_per_ip() {
        let (r, _) = clocked(RemoteCfg { max_devices: 2, ..Default::default() });
        for i in 0..2u8 {
            let (t, _) = r.new_pairing();
            phone_pair(&r, &t, &format!("p{i}"), &[i + 1; 32]).unwrap();
        }
        let (t, _) = r.new_pairing();
        assert_eq!(phone_pair(&r, &t, "p3", &[9u8; 32]), Err(PairError::Full));
        let (r, _) = clocked(RemoteCfg::default());
        let mut last = Ok(());
        for _ in 0..(IP_PAIR_PER_MIN + 2) {
            last = r.pair("x", "AA", "AA", "1.2.3.4").map(|_| ());
        }
        assert_eq!(last, Err(PairError::TooMany));
    }

    struct Phone {
        k: [u8; 32],
        id: String,
    }
    fn paired(r: &Remote) -> Phone {
        let k = [5u8; 32];
        let (t, _) = r.new_pairing();
        let (id, _) = phone_pair(r, &t, "iPhone", &k).unwrap();
        Phone { k, id }
    }
    fn call(r: &Remote, p: &Phone, ts: u64, nonce: &str, method: &str, target: &str, body: &str) -> Result<DeviceInfo, AuthError> {
        let proof = b64(&make_proof(&p.k, &canonical(method, target, &ts.to_string(), nonce, body.as_bytes())));
        r.authenticate("10.0.0.5", method, target, &p.id, &ts.to_string(), nonce, &proof, body.as_bytes())
    }

    #[test]
    fn signed_requests_pass_and_replays_clock_skew_and_tampering_do_not() {
        let (r, clock) = clocked(RemoteCfg::default());
        let p = paired(&r);
        let now = clock.load(Ordering::SeqCst);
        assert_eq!(call(&r, &p, now, "nonce00000001", "GET", "/api/state", "").unwrap().name, "iPhone");
        // the very same request again = a replay
        assert_eq!(call(&r, &p, now, "nonce00000001", "GET", "/api/state", ""), Err(AuthError::Unauthorized));
        // a fresh nonce is fine
        assert!(call(&r, &p, now + 5_000, "nonce00000002", "POST", "/api/pause", "").is_ok());
        // too old / too new: the client is told the server's clock
        assert_eq!(call(&r, &p, now - 61_000, "nonce00000003", "GET", "/api/state", ""), Err(AuthError::Stale { server_ms: now }));
        assert_eq!(call(&r, &p, now + 61_000, "nonce00000004", "GET", "/api/state", ""), Err(AuthError::Stale { server_ms: now }));
        // a proof made for one request does not open another (different path / body / method)
        let proof = b64(&make_proof(&p.k, &canonical("POST", "/api/risk", &now.to_string(), "nonce00000005", br#"{"level":"suave"}"#)));
        let go = |m: &str, t: &str, b: &str, n: &str| r.authenticate("10.0.0.5", m, t, &p.id, &now.to_string(), n, &proof, b.as_bytes());
        assert_eq!(go("POST", "/api/risk", r#"{"level":"fuerte"}"#, "nonce00000005"), Err(AuthError::Unauthorized), "body changed");
        assert_eq!(go("POST", "/api/sell_all", r#"{"level":"suave"}"#, "nonce00000005"), Err(AuthError::Unauthorized), "path changed");
        assert_eq!(go("GET", "/api/risk", r#"{"level":"suave"}"#, "nonce00000005"), Err(AuthError::Unauthorized), "method changed");
        assert!(go("POST", "/api/risk", r#"{"level":"suave"}"#, "nonce00000005").is_ok());
        // unknown device
        let ghost = Phone { k: p.k, id: "ffffffffffffffff".into() };
        assert_eq!(call(&r, &ghost, now, "nonce00000009", "GET", "/api/state", ""), Err(AuthError::Unauthorized));
        // a wrong key
        let thief = Phone { k: [6u8; 32], id: p.id.clone() };
        assert_eq!(call(&r, &thief, now, "nonce00000010", "GET", "/api/state", ""), Err(AuthError::Unauthorized));
    }

    #[test]
    fn bad_signatures_lock_the_ip_and_revoking_cuts_the_phone_off() {
        let (r, clock) = clocked(RemoteCfg::default());
        let p = paired(&r);
        let now = clock.load(Ordering::SeqCst);
        let thief = Phone { k: [6u8; 32], id: p.id.clone() };
        for i in 0..AUTH_FAILS_BEFORE_LOCK {
            assert_eq!(call(&r, &thief, now, &format!("nonce1000{i:04}"), "GET", "/api/state", ""), Err(AuthError::Unauthorized));
        }
        // locked: even the genuine phone from that IP is refused for a minute
        assert_eq!(call(&r, &p, now, "nonce20000001", "GET", "/api/state", ""), Err(AuthError::Locked));
        clock.fetch_add(61_000, Ordering::SeqCst);
        let now = clock.load(Ordering::SeqCst);
        assert!(call(&r, &p, now, "nonce20000002", "GET", "/api/state", "").is_ok());
        // revoke = gone at once, and it stays gone
        assert!(r.revoke(&p.id));
        assert_eq!(call(&r, &p, now, "nonce20000003", "GET", "/api/state", ""), Err(AuthError::Unauthorized));
        assert!(!r.revoke(&p.id));
    }

    #[test]
    fn a_device_cannot_exceed_its_request_budget() {
        let (r, clock) = clocked(RemoteCfg::default());
        let p = paired(&r);
        let now = clock.load(Ordering::SeqCst);
        let mut last = Ok(DeviceInfo { id: String::new(), name: String::new() });
        for i in 0..(DEVICE_REQ_PER_MIN + 2) {
            last = call(&r, &p, now, &format!("nonce3{i:07}"), "GET", "/api/state", "");
        }
        assert_eq!(last, Err(AuthError::TooMany));
    }

    #[test]
    fn devices_survive_a_restart_and_the_switch_is_remembered() {
        let store = Arc::new(Store::open_memory().unwrap());
        let cfg = RemoteCfg::default();
        let r = Remote::with_clock(Some(store.clone()), cfg.clone(), "PC".into(), Box::new(profito_core::now_ms));
        assert!(!r.enabled(), "off by default: nothing listens on the network");
        let (t, _) = r.new_pairing();
        phone_pair(&r, &t, "Android Pixel", &[1u8; 32]).unwrap();
        r.set_enabled(true);
        let again = Remote::with_clock(Some(store.clone()), cfg.clone(), "PC".into(), Box::new(profito_core::now_ms));
        assert!(again.enabled());
        assert_eq!(again.devices().len(), 1);
        assert!(!store.get_setting(SETTING_DEVICES).unwrap().unwrap().contains(&b64(&[1u8; 32])), "the device key itself is never stored");
        again.set_enabled(false);
        assert!(!Remote::with_clock(Some(store), RemoteCfg { enabled: true, ..cfg }, "PC".into(), Box::new(profito_core::now_ms)).enabled(), "the user's switch beats the config file");
    }
}
