//! Advanced settings, Usage and the traders list: the settings endpoints of M3.
//! Everything that changes a setting is written to the real files (`profito.toml`, `callers.toml`) or to the database, and
//! applied right away where it can be (strategy, callers, spending cap, AI key and model). Secrets are write-only:
//! the AI key goes to the OS keychain (or the encrypted file) and no endpoint ever returns it.
use crate::{err, ok, sensitive, AppState};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use profito_agents::{Advisor, DynamicAdvisor, Diversity, RuleAdvisor, TypesafeAdvisor};
use profito_config::{is_solana_address, AdvisorKind, Caller, ConfigManager, Patch, Val};
use profito_core::{Hub, Usage};
use profito_live::Services;
use profito_wallet::{KeyStore, Secret};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SETTING_MODEL: &str = "ai_model";
pub const SETTING_CAP: &str = "usage_cap";
pub const SETTING_SEED: &str = "install_seed";

/// The last log lines, kept in memory for the Logs sheet. Secrets are never logged, so there is nothing to scrub.
pub struct LogRing(Mutex<VecDeque<String>>);
impl LogRing {
    pub const CAP: usize = 400;
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(VecDeque::new())))
    }
    pub fn push(&self, line: String) {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(line);
        while q.len() > Self::CAP {
            q.pop_front();
        }
    }
    pub fn last(&self, n: usize) -> Vec<String> {
        let q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        q.iter().rev().take(n).rev().cloned().collect()
    }
}

pub struct Admin {
    pub cfg: Arc<ConfigManager>,
    pub usage: Arc<Usage>,
    pub advisor: Arc<DynamicAdvisor>,
    pub diversity: Arc<Diversity>,
    pub logs: Arc<LogRing>,
    ai_key: Arc<dyn KeyStore>,
    passphrase: Box<dyn Fn() -> Option<String> + Send + Sync>,
    /// Tests turn this off so they do not open Finder windows.
    pub can_open_folder: bool,
    /// Where the optional paid data key is checked (tests point it at a mock).
    pub helius_base: String,
    /// The desktop shell (updates, open at login). Inert in a browser / headless run.
    pub bridge: std::sync::RwLock<Arc<crate::AppBridge>>,
    last_rev: Mutex<u64>,
}

impl Admin {
    pub fn new(cfg: Arc<ConfigManager>, usage: Arc<Usage>, diversity: Arc<Diversity>, logs: Arc<LogRing>, ai_key: Arc<dyn KeyStore>, passphrase: Box<dyn Fn() -> Option<String> + Send + Sync>) -> Arc<Admin> {
        Arc::new(Admin { cfg, usage, advisor: DynamicAdvisor::new(Arc::new(RuleAdvisor)), diversity, logs, ai_key, passphrase, can_open_folder: true, helius_base: "https://mainnet.helius-rpc.com".into(), bridge: std::sync::RwLock::new(crate::AppBridge::none()), last_rev: Mutex::new(0) })
    }

    fn stored_key(&self) -> Option<Secret> {
        if !self.ai_key.exists().unwrap_or(false) {
            return None;
        }
        self.ai_key.load((self.passphrase)().as_deref()).ok()
    }
    /// (key, where it came from). The saved key wins over the environment variable.
    fn find_key(&self) -> Option<(String, &'static str)> {
        if let Some(k) = self.stored_key() {
            return Some((k.expose().to_string(), self.ai_key.kind()));
        }
        let var = self.cfg.cfg().typesafe.api_key_env.clone();
        std::env::var(var).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).map(|k| (k, "env"))
    }
    pub fn set_bridge(&self, b: Arc<crate::AppBridge>) {
        *self.bridge.write().unwrap_or_else(|e| e.into_inner()) = b;
    }
    pub(crate) fn bridge(&self) -> Arc<crate::AppBridge> {
        self.bridge.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub(crate) fn has_ai_key(&self) -> bool {
        self.find_key().is_some()
    }
    fn model(&self, svc: &Services) -> String {
        svc.store.get_setting(SETTING_MODEL).ok().flatten().filter(|m| !m.is_empty()).unwrap_or_else(|| self.cfg.cfg().typesafe.model.clone())
    }
    fn client(&self, key: &str) -> Result<profito_typesafe::Client, String> {
        let t = &self.cfg.cfg().typesafe;
        profito_typesafe::Client::new(&t.base_url, profito_typesafe::Secret::new(key), Duration::from_secs(t.timeout_secs)).map_err(|e| e.to_string())
    }

    /// (Re)builds the buyer's advisor from the saved key / environment, the chosen model and the settings.
    pub fn rebuild_ai(&self, svc: &Services) {
        let cfg = self.cfg.cfg();
        let next: Arc<dyn Advisor> = match (cfg.agents.advisor, self.find_key()) {
            (AdvisorKind::Rules, _) => Arc::new(RuleAdvisor),
            (_, Some((key, src))) => match self.client(&key) {
                Ok(c) => {
                    tracing::info!("the AI will vote on every buy (key from {src}, value not shown)");
                    Arc::new(TypesafeAdvisor::new(c, &self.model(svc)).with_usage(self.usage.clone()))
                }
                Err(_) => Arc::new(RuleAdvisor),
            },
            (_, None) => Arc::new(RuleAdvisor),
        };
        self.advisor.set(next);
    }

    /// Spending cap + RPC pricing from the saved choice, else from the config file.
    pub fn apply_usage_settings(&self, svc: &Services) {
        let cfg = self.cfg.cfg();
        let cap = match svc.store.get_setting(SETTING_CAP).ok().flatten().as_deref() {
            Some("none") => None,
            Some(v) => v.parse::<f64>().ok(),
            None => cfg.usage.monthly_cap_usd,
        };
        self.usage.set_cap(cap);
        self.usage.set_rpc_pricing(svc.rpc_is_custom(), cfg.usage.rpc_usd_per_million_calls);
    }

    /// Called about once a second: notices hand edits of the files, pushes new settings into the running engine.
    pub fn tick(&self, hub: &Hub, svc: &Services) {
        let level_before = self.cfg.cfg().risk.level;
        if let Some(r) = self.cfg.reload_if_changed() {
            // A hand edit of `level` in profito.toml applies at once, like a click in the app.
            let level_now = self.cfg.cfg().risk.level;
            if r.is_ok() && level_now != level_before {
                hub.set_cfg(self.cfg.cfg());
                hub.set_level(level_now);
            }
            let row = match r {
                Ok(what) => profito_core::hub::info_row("buyer", "Settings reloaded", format!("{what}: applied without restarting")),
                Err(e) => profito_core::hub::info_row("buyer", "Invalid settings", format!("{e}. Keeping the previous ones")),
            };
            hub.push_feed(row);
        }
        let rev = self.cfg.rev();
        let mut last = self.last_rev.lock().unwrap_or_else(|e| e.into_inner());
        if *last != rev {
            *last = rev;
            hub.set_cfg(self.cfg.cfg());
            drop(last);
            self.apply_usage_settings(svc);
            self.rebuild_ai(svc);
        }
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/callers", get(callers_get).post(callers_post))
        .route("/api/strategy", get(strategy_get).post(strategy_post))
        .route("/api/ai", get(ai_get))
        .route("/api/ai/key", post(ai_key))
        .route("/api/ai/model", post(ai_model))
        .route("/api/usage", get(usage_get))
        .route("/api/usage/cap", post(usage_cap))
        .route("/api/logs", get(logs_get))
        .route("/api/open_config", post(open_config))
        .route("/api/lang", get(lang_get).post(lang_post))
}

// ───────── language ─────────
/// Every `ui/i18n/<code>.json` is a language: its `_name` is what the picker shows. English is built in and always listed.
pub(crate) fn languages(ui: Option<&std::path::Path>) -> Vec<Value> {
    let mut out: Vec<(String, String)> = vec![("en".into(), "English".into())];
    if let Some(dir) = ui.map(|d| d.join("i18n")) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            let code = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            if path.extension().and_then(|s| s.to_str()) != Some("json") || !profito_config::is_language_code(&code) || code == "en" {
                continue;
            }
            if std::fs::metadata(&path).map_or(true, |m| m.len() > 2_000_000) {
                continue;
            }
            let name = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["_name"].as_str().map(String::from));
            if let Some(name) = name {
                out.push((code, name));
            }
        }
    }
    out.sort_by(|a, b| (a.0 != "en", &a.1).cmp(&(b.0 != "en", &b.1)));
    out.into_iter().map(|(code, name)| json!({"code": code, "name": name})).collect()
}

pub(crate) async fn lang_get(State(st): State<AppState>) -> Response {
    ok(json!({"language": st.admin.cfg.cfg().ui.language, "available": languages(st.ui_dir.as_deref())}))
}

#[derive(Deserialize)]
struct LangBody {
    language: String,
}
async fn lang_post(State(st): State<AppState>, h: HeaderMap, Json(b): Json<LangBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let known = languages(st.ui_dir.as_deref()).iter().any(|l| l["code"] == b.language.as_str());
    if !profito_config::is_language_code(&b.language) || !known {
        return err(StatusCode::BAD_REQUEST, "Unknown language");
    }
    match st.admin.cfg.patch(&Patch::default().set("ui", "language", Val::S(b.language))) {
        Ok(()) => {
            st.engine.hub().set_cfg(st.admin.cfg.cfg());
            lang_get(State(st)).await
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

fn caller_json(c: &Caller, followed: bool) -> Value {
    json!({"id": c.id, "handle": c.handle, "crit": c.crit, "address": c.address, "source": c.source, "why": c.why, "enabled": c.enabled, "placeholder": c.placeholder, "avatar": c.avatar, "followed": followed})
}

// ───────── traders ─────────
async fn callers_get(State(st): State<AppState>) -> Response {
    let a = &st.admin;
    let cfg = a.cfg.cfg();
    let all = a.cfg.callers();
    let enabled = a.cfg.enabled_callers();
    let subset = a.diversity.subset(&enabled, &cfg.diversity);
    ok(json!({
        "callers": all.iter().map(|c| caller_json(c, c.enabled && !c.placeholder && subset.contains(&c.id))).collect::<Vec<_>>(),
        "enabled": enabled.len(), "followed": subset.len(),
        "diversity": {"enabled": cfg.diversity.enabled, "subsetPct": cfg.diversity.subset_pct, "minCallers": cfg.diversity.min_callers},
        "source": format!("{:?}", cfg.callouts.source).to_lowercase(),
        "instant": st.svc.ws_url().is_some(),
        "file": "callers.toml",
    }))
}

#[derive(Deserialize)]
struct CallerBody {
    action: String,
    id: Option<String>,
    handle: Option<String>,
    address: Option<String>,
    crit: Option<String>,
    source: Option<String>,
    why: Option<String>,
    enabled: Option<bool>,
}

fn slug(s: &str) -> String {
    let t: String = s.trim().trim_start_matches('@').to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let t = t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if t.is_empty() { "trader".into() } else { t.chars().take(40).collect() }
}

/// Pure list edit (so it can be tested without HTTP).
fn edit_callers(mut list: Vec<Caller>, b: &CallerBody) -> Result<Vec<Caller>, String> {
    let pos = |id: &str, l: &[Caller]| l.iter().position(|c| c.id == id);
    match b.action.as_str() {
        "toggle" => {
            let i = b.id.as_deref().and_then(|id| pos(id, &list)).ok_or("Trader not found")?;
            list[i].enabled = b.enabled.ok_or("falta enabled")?;
        }
        "remove" => {
            let i = b.id.as_deref().and_then(|id| pos(id, &list)).ok_or("Trader not found")?;
            list.remove(i);
        }
        "upsert" => {
            let handle = b.handle.as_deref().map(str::trim).filter(|h| !h.is_empty()).ok_or("Type a name or @username")?;
            let address = b.address.as_deref().map(str::trim).filter(|a| !a.is_empty()).ok_or("Paste the wallet address")?;
            if !is_solana_address(address) {
                return Err("That does not look like a Solana address (32–44 characters, no 0 O I l)".into());
            }
            if handle.chars().count() > 40 || b.crit.as_deref().is_some_and(|c| c.chars().count() > 120) || b.why.as_deref().is_some_and(|c| c.chars().count() > 300) {
                return Err("Text too long".into());
            }
            if let Some(o) = list.iter().find(|c| c.address == address && Some(&c.id) != b.id.as_ref()) {
                return Err(format!("That wallet is already in the list as {}", o.handle));
            }
            match b.id.as_deref().and_then(|id| pos(id, &list)) {
                Some(i) => {
                    let c = &mut list[i];
                    c.handle = handle.into();
                    c.address = address.into();
                    c.placeholder = false;
                    if let Some(v) = &b.crit { c.crit = v.trim().into(); }
                    if let Some(v) = &b.source { c.source = v.trim().into(); }
                    if let Some(v) = &b.why { c.why = v.trim().into(); }
                    if let Some(v) = b.enabled { c.enabled = v; }
                }
                None => {
                    let base = slug(handle);
                    let mut id = base.clone();
                    let mut n = 2;
                    while list.iter().any(|c| c.id == id) {
                        id = format!("{base}-{n}");
                        n += 1;
                    }
                    list.push(Caller { id: id.clone(), handle: handle.into(), address: address.into(), crit: b.crit.clone().unwrap_or_else(|| "added by you".into()).trim().into(), source: b.source.clone().unwrap_or_default().trim().into(), why: b.why.clone().unwrap_or_default().trim().into(), enabled: b.enabled.unwrap_or(true), avatar: format!("vendor/avatars/{id}.svg"), ..Default::default() });
                }
            }
        }
        _ => return Err("unknown action".into()),
    }
    Ok(list)
}

async fn callers_post(State(st): State<AppState>, h: HeaderMap, Json(b): Json<CallerBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let list = match edit_callers(st.admin.cfg.callers(), &b) {
        Ok(l) => l,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    match st.admin.cfg.set_callers(list) {
        Ok(()) => callers_get(State(st)).await,
        Err(e) => err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

// ───────── strategy ─────────
async fn strategy_get(State(st): State<AppState>) -> Response {
    let cfg = st.admin.cfg.cfg();
    let level = st.engine.hub().snapshot().status.risk;
    let lv = profito_config::RiskLevel::from_key(&level).unwrap_or_default();
    ok(json!({
        "level": level,
        "risk": {"takeProfitPct": cfg.risk.take_profit_pct, "stopLossPct": cfg.stop_loss(lv), "stopLossIsDefault": cfg.risk.stop_loss_pct.is_none(), "trailingArmPct": cfg.risk.trailing_arm_pct, "trailingPct": cfg.risk.trailing_pct,
                 "maxHoldSecs": cfg.risk.max_hold_secs, "minLiquidityUsd": cfg.risk.min_liquidity_usd, "minAgeSecs": cfg.risk.min_age_secs},
        "rug": {"dropPct": cfg.rug.drop_pct, "windowSecs": cfg.rug.window_secs, "liquidityDropPct": cfg.rug.liquidity_drop_pct},
        "antirug": {"enabled": cfg.antirug.enabled, "requireNoMintAuthority": cfg.antirug.require_no_mint_authority, "requireNoFreezeAuthority": cfg.antirug.require_no_freeze_authority,
                    "maxTopHolderPct": cfg.antirug.max_top_holder_pct, "maxTop10Pct": cfg.antirug.max_top10_pct, "blockRiskyExtensions": cfg.antirug.block_risky_extensions, "failOpen": cfg.antirug.fail_open},
        "callouts": {"minBuyUsd": cfg.callouts.min_buy_usd, "maxTokenAgeHours": cfg.callouts.max_token_age_hours, "pollSecs": cfg.callouts.poll_secs},
        "diversity": {"enabled": cfg.diversity.enabled, "subsetPct": cfg.diversity.subset_pct, "minCallers": cfg.diversity.min_callers, "entryDelayMaxSecs": cfg.diversity.entry_delay_max_secs, "sizeJitterPct": cfg.diversity.size_jitter_pct},
        "file": "profito.toml",
    }))
}

#[derive(Clone, Copy)]
enum T {
    F,
    I,
    B,
}
/// (group, json name, toml section, toml key, type). Only these can be changed from the app.
const FIELDS: &[(&str, &str, &str, &str, T)] = &[
    ("risk", "takeProfitPct", "risk", "take_profit_pct", T::F),
    ("risk", "stopLossPct", "risk", "stop_loss_pct", T::F),
    ("risk", "trailingArmPct", "risk", "trailing_arm_pct", T::F),
    ("risk", "trailingPct", "risk", "trailing_pct", T::F),
    ("risk", "maxHoldSecs", "risk", "max_hold_secs", T::I),
    ("risk", "minLiquidityUsd", "risk", "min_liquidity_usd", T::F),
    ("risk", "minAgeSecs", "risk", "min_age_secs", T::I),
    ("rug", "dropPct", "rug", "drop_pct", T::F),
    ("rug", "windowSecs", "rug", "window_secs", T::I),
    ("rug", "liquidityDropPct", "rug", "liquidity_drop_pct", T::F),
    ("antirug", "enabled", "antirug", "enabled", T::B),
    ("antirug", "requireNoMintAuthority", "antirug", "require_no_mint_authority", T::B),
    ("antirug", "requireNoFreezeAuthority", "antirug", "require_no_freeze_authority", T::B),
    ("antirug", "maxTopHolderPct", "antirug", "max_top_holder_pct", T::F),
    ("antirug", "maxTop10Pct", "antirug", "max_top10_pct", T::F),
    ("antirug", "blockRiskyExtensions", "antirug", "block_risky_extensions", T::B),
    ("antirug", "failOpen", "antirug", "fail_open", T::B),
    ("callouts", "minBuyUsd", "callouts", "min_buy_usd", T::F),
    ("callouts", "maxTokenAgeHours", "callouts", "max_token_age_hours", T::F),
    ("callouts", "pollSecs", "callouts", "poll_secs", T::F),
    ("diversity", "enabled", "diversity", "enabled", T::B),
    ("diversity", "subsetPct", "diversity", "subset_pct", T::F),
    ("diversity", "minCallers", "diversity", "min_callers", T::I),
    ("diversity", "entryDelayMaxSecs", "diversity", "entry_delay_max_secs", T::F),
    ("diversity", "sizeJitterPct", "diversity", "size_jitter_pct", T::F),
];

/// Turns `{"risk": {"takeProfitPct": 0.2}, ...}` into a patch; unknown names are an error (never silently ignored).
fn strategy_patch(body: &Value) -> Result<Patch, String> {
    let obj = body.as_object().ok_or("expected an object")?;
    let mut p = Patch::default();
    for (group, vals) in obj {
        let vals = vals.as_object().ok_or_else(|| format!("{group}: expected an object"))?;
        for (name, v) in vals {
            let &(_, _, section, key, t) = FIELDS.iter().find(|f| f.0 == group && f.1 == name).ok_or_else(|| format!("unknown setting: {group}.{name}"))?;
            let val = match (v, t) {
                (Value::Null, _) => Val::Unset,
                (Value::Bool(b), T::B) => Val::B(*b),
                (Value::Number(n), T::F) => Val::F(n.as_f64().ok_or("invalid number")?),
                (Value::Number(n), T::I) => Val::I(n.as_i64().ok_or_else(|| format!("{group}.{name} must be a whole number"))?),
                _ => return Err(format!("{group}.{name}: invalid value")),
            };
            p = p.set(section, key, val);
        }
    }
    Ok(p)
}

async fn strategy_post(State(st): State<AppState>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let patch = match strategy_patch(&b) {
        Ok(p) => p,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    match st.admin.cfg.patch(&patch) {
        Ok(()) => {
            // Apply now instead of waiting for the next tick.
            st.engine.hub().set_cfg(st.admin.cfg.cfg());
            strategy_get(State(st)).await
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

// ───────── AI: key (write-only) and model ─────────
fn model_ids(v: &Value) -> Vec<String> {
    let arr = v.as_array().or_else(|| v["data"].as_array()).or_else(|| v["models"].as_array());
    let mut out: Vec<String> = arr
        .into_iter()
        .flatten()
        .filter_map(|m| m.as_str().or_else(|| m["id"].as_str()).or_else(|| m["name"].as_str()).or_else(|| m["model"].as_str()).map(String::from))
        .collect();
    out.sort();
    out.dedup();
    out
}

async fn ai_get(State(st): State<AppState>) -> Response {
    let a = &st.admin;
    let key = a.find_key();
    let model = a.model(&st.svc);
    let mut models = vec![];
    if let Some((k, _)) = &key {
        if let Ok(c) = a.client(k) {
            if let Ok(Ok(v)) = tokio::time::timeout(Duration::from_secs(5), c.models()).await {
                models = model_ids(&v);
            }
        }
    }
    if !models.contains(&model) {
        models.insert(0, model.clone());
    }
    ok(json!({
        "hasKey": key.is_some(),
        "keySource": key.as_ref().map(|(_, s)| *s),
        "storage": a.ai_key.kind(),
        "model": model, "models": models,
        "advisor": a.advisor.name(),
        "advisorKind": format!("{:?}", a.cfg.cfg().agents.advisor).to_lowercase(),
        "envVar": a.cfg.cfg().typesafe.api_key_env,
    }))
}

#[derive(Deserialize)]
struct KeyBody {
    key: String,
}
async fn ai_key(State(st): State<AppState>, h: HeaderMap, Json(b): Json<KeyBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let a = st.admin.clone();
    let key = b.key.trim();
    if key.is_empty() {
        // An empty key forgets the saved one (the environment variable, if any, still works).
        if let Err(e) = a.ai_key.delete() {
            return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        a.rebuild_ai(&st.svc);
        return ok(json!({"ok": true, "hasKey": a.find_key().is_some()}));
    }
    if key.len() > 400 || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return err(StatusCode::BAD_REQUEST, "That key does not have a valid format");
    }
    // Check it with the cheapest call before saving: a wrong key would silently turn the AI off.
    let mut warning = None;
    match a.client(key) {
        Ok(c) => match tokio::time::timeout(Duration::from_secs(8), c.models()).await {
            Ok(Ok(_)) => {}
            Ok(Err(profito_typesafe::Error::Http(401 | 403, _))) => return err(StatusCode::BAD_REQUEST, "Typesafe does not accept that key. Check it at console.typesafe.ai/keys"),
            _ => warning = Some("Saved, but I could not verify it now (no connection to Typesafe)"),
        },
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    }
    let pass = (a.passphrase)();
    if let Err(e) = a.ai_key.save(&Secret::new(key), pass.as_deref()) {
        let hint = if a.ai_key.needs_passphrase() { " Set the wallet passphrase variable (PROFITO_WALLET_PASSPHRASE) or use the TYPESAFE_API_KEY variable." } else { "" };
        return err(StatusCode::CONFLICT, format!("Could not save the key safely: {e}.{hint}"));
    }
    a.rebuild_ai(&st.svc);
    ok(json!({"ok": true, "hasKey": true, "warning": warning, "storage": a.ai_key.kind()}))
}

#[derive(Deserialize)]
struct ModelBody {
    model: String,
}
async fn ai_model(State(st): State<AppState>, h: HeaderMap, Json(b): Json<ModelBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let m = b.model.trim();
    if m.is_empty() || m.len() > 80 || !m.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/".contains(c)) {
        return err(StatusCode::BAD_REQUEST, "Invalid model name");
    }
    if let Err(e) = st.svc.store.set_setting(SETTING_MODEL, m) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    st.admin.rebuild_ai(&st.svc);
    ok(json!({"ok": true, "model": m}))
}

// ───────── usage ─────────
async fn usage_get(State(st): State<AppState>) -> Response {
    let a = &st.admin;
    a.apply_usage_settings(&st.svc);
    let r = a.usage.report();
    ok(json!({"usage": r, "rpcHost": st.svc.rpc_host(), "aiPricePerMillion": profito_core::usage::AI_USD_PER_M_INPUT, "advisor": a.advisor.name()}))
}

#[derive(Deserialize)]
struct CapBody {
    /// USD per month; `null` or 0 = no cap.
    cap: Option<f64>,
}
async fn usage_cap(State(st): State<AppState>, h: HeaderMap, Json(b): Json<CapBody>) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let v = match b.cap.filter(|c| *c > 0.0) {
        Some(c) if c.is_finite() && c <= 100_000.0 => c.to_string(),
        Some(_) => return err(StatusCode::BAD_REQUEST, "Invalid limit"),
        None => "none".into(),
    };
    if let Err(e) = st.svc.store.set_setting(SETTING_CAP, &v) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    st.admin.apply_usage_settings(&st.svc);
    usage_get(State(st)).await
}

// ───────── logs, config folder ─────────
async fn logs_get(State(st): State<AppState>, Query(q): Query<std::collections::HashMap<String, String>>) -> Response {
    let n = q.get("n").and_then(|n| n.parse().ok()).unwrap_or(150usize).min(LogRing::CAP);
    ok(json!({"lines": st.admin.logs.last(n)}))
}

async fn open_config(State(st): State<AppState>, h: HeaderMap) -> Response {
    if let Err(r) = sensitive(&h) {
        return r;
    }
    let dir = st.admin.cfg.dir();
    let shown = dir.canonicalize().unwrap_or(dir.clone());
    if st.admin.can_open_folder {
        let cmd = if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" };
        if std::process::Command::new(cmd).arg(&dir).spawn().is_err() {
            return err(StatusCode::INTERNAL_SERVER_ERROR, format!("Could not open the folder. It is at {}", shown.display()));
        }
    }
    ok(json!({"ok": true, "path": shown.display().to_string()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A1: &str = "5B79fMkcFeRTiwm7ehsZsFiKsC7m7n1Bgv9yLxPp9q2X";
    const A2: &str = "4Be9CvxqHW6BYiRAxW9Q3xu1ycTMWaL5z8NX4HR3ha7t";
    fn body(action: &str) -> CallerBody {
        CallerBody { action: action.into(), id: None, handle: None, address: None, crit: None, source: None, why: None, enabled: None }
    }

    #[test]
    fn adding_editing_toggling_and_removing_traders() {
        let list = vec![];
        let add = CallerBody { handle: Some("@Mitch".into()), address: Some(A1.into()), ..body("upsert") };
        let list = edit_callers(list, &add).unwrap();
        assert_eq!((list[0].id.as_str(), list[0].handle.as_str(), list[0].enabled), ("mitch", "@Mitch", true));
        // same handle, other wallet: unique id
        let list = edit_callers(list, &CallerBody { handle: Some("Mitch".into()), address: Some(A2.into()), ..body("upsert") }).unwrap();
        assert_eq!(list[1].id, "mitch-2");
        // the same wallet twice is refused, a bad address too
        assert!(edit_callers(list.clone(), &CallerBody { handle: Some("x".into()), address: Some(A1.into()), ..body("upsert") }).unwrap_err().contains("already in"));
        assert!(edit_callers(list.clone(), &CallerBody { handle: Some("x".into()), address: Some("hola".into()), ..body("upsert") }).is_err());
        assert!(edit_callers(list.clone(), &CallerBody { address: Some(A1.into()), ..body("upsert") }).is_err());
        // edit keeps the id; toggle; remove
        let list = edit_callers(list, &CallerBody { id: Some("mitch".into()), handle: Some("@Mitch2".into()), address: Some(A1.into()), crit: Some("anything".into()), ..body("upsert") }).unwrap();
        assert_eq!((list[0].id.as_str(), list[0].handle.as_str(), list[0].crit.as_str()), ("mitch", "@Mitch2", "anything"));
        let list = edit_callers(list, &CallerBody { id: Some("mitch".into()), enabled: Some(false), ..body("toggle") }).unwrap();
        assert!(!list[0].enabled);
        let list = edit_callers(list, &CallerBody { id: Some("mitch-2".into()), ..body("remove") }).unwrap();
        assert_eq!(list.len(), 1);
        assert!(edit_callers(list, &CallerBody { id: Some("nope".into()), ..body("remove") }).is_err());
    }

    #[test]
    fn strategy_edits_only_touch_known_settings() {
        let p = strategy_patch(&json!({"risk": {"takeProfitPct": 0.2, "maxHoldSecs": 600, "stopLossPct": null}, "antirug": {"failOpen": true}})).unwrap();
        assert_eq!(p.0.len(), 4);
        assert!(p.0.contains(&("risk".into(), "stop_loss_pct".into(), Val::Unset)));
        assert!(strategy_patch(&json!({"risk": {"nope": 1}})).is_err(), "unknown settings are rejected, not ignored");
        assert!(strategy_patch(&json!({"live": {"max_sol_per_tx": 5}})).is_err(), "the real-money limits are not editable from here");
        assert!(strategy_patch(&json!({"risk": {"maxHoldSecs": 1.5}})).is_err());
        assert!(strategy_patch(&json!({"antirug": {"enabled": 1}})).is_err());
    }

    #[test]
    fn model_lists_are_read_whatever_their_shape() {
        assert_eq!(model_ids(&json!({"data": [{"id": "jev-latest"}, {"id": "jev-mini"}]})), vec!["jev-latest", "jev-mini"]);
        assert_eq!(model_ids(&json!(["b", "a", "a"])), vec!["a", "b"]);
        assert!(model_ids(&json!({"weird": 1})).is_empty());
    }

    #[test]
    fn log_ring_keeps_only_the_last_lines() {
        let r = LogRing::new();
        for i in 0..(LogRing::CAP + 50) {
            r.push(format!("l{i}"));
        }
        assert_eq!(r.last(2), vec![format!("l{}", LogRing::CAP + 48), format!("l{}", LogRing::CAP + 49)]);
        assert_eq!(r.last(10_000).len(), LogRing::CAP);
    }
}
