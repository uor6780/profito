//! profito-store: SQLite persistence in the OS app-data folder.
//!
//! Stores trades, feed rows, markers, equity candles, agent state, settings and money movements, so a restart
//! restores everything. **Paper and live accounts are kept apart**: every table is keyed by `mode`.
//! The hub knows nothing about the database: `spawn_persister` listens to its event stream and writes.
use profito_core::hub::Event;
use profito_core::{Candle, ClosedTrade, FeedRow, Hub, Marker, PersistedState, Restored};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("data: {0}")]
    Data(String),
    #[error("{0}")]
    Io(String),
}
pub type Result<T> = std::result::Result<T, Error>;

const SCHEMA_VERSION: i64 = 1;
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS settings (k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS agent_state (mode TEXT NOT NULL, k TEXT NOT NULL, v TEXT NOT NULL, PRIMARY KEY (mode, k));
CREATE TABLE IF NOT EXISTS trades (mode TEXT NOT NULL, id INTEGER NOT NULL, closed_at INTEGER NOT NULL, json TEXT NOT NULL, PRIMARY KEY (mode, id));
CREATE INDEX IF NOT EXISTS trades_time ON trades (mode, closed_at);
CREATE TABLE IF NOT EXISTS feed (mode TEXT NOT NULL, id INTEGER NOT NULL, ts INTEGER NOT NULL, json TEXT NOT NULL, PRIMARY KEY (mode, id));
CREATE INDEX IF NOT EXISTS feed_time ON feed (mode, ts);
CREATE TABLE IF NOT EXISTS markers (n INTEGER PRIMARY KEY AUTOINCREMENT, mode TEXT NOT NULL, json TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS markers_mode ON markers (mode, n);
CREATE TABLE IF NOT EXISTS equity (mode TEXT NOT NULL, minute INTEGER NOT NULL, o REAL NOT NULL, h REAL NOT NULL, l REAL NOT NULL, c REAL NOT NULL, v REAL NOT NULL, PRIMARY KEY (mode, minute));
CREATE TABLE IF NOT EXISTS movements (id INTEGER PRIMARY KEY AUTOINCREMENT, mode TEXT NOT NULL, ts INTEGER NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, sub TEXT NOT NULL, amount REAL NOT NULL, fee REAL NOT NULL DEFAULT 0, status TEXT NOT NULL, sig TEXT);
CREATE INDEX IF NOT EXISTS movements_time ON movements (mode, ts);
";

/// The usage meter keeps its monthly counters in the settings table.
impl profito_core::UsageSink for Store {
    fn add(&self, month: &str, kind: &str, amount: f64) {
        if let Err(e) = self.add_number(&format!("usage:{month}:{kind}"), amount) {
            tracing::warn!("cannot save usage: {e}");
        }
    }
    fn get(&self, month: &str, kind: &str) -> f64 {
        self.get_number(&format!("usage:{month}:{kind}"))
    }
}

/// Deposits and withdrawals (trades are listed from the `trades` table).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Movement {
    #[serde(default)]
    pub id: i64,
    pub ts: u64,
    /// "dep" | "wd"
    pub kind: String,
    pub title: String,
    pub sub: String,
    /// Positive in, negative out (USD).
    pub amount: f64,
    pub fee: f64,
    /// "pending" | "ok" | "fail"
    pub status: String,
    pub sig: Option<String>,
}

pub struct Store {
    conn: Mutex<Connection>,
}

/// The OS app-data folder for Profito (macOS: ~/Library/Application Support/Profito).
pub fn default_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Profito")
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::Io(format!("cannot create {}: {e}", dir.display())))?;
        }
        let conn = Connection::open(path)?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        Self::init(conn)
    }
    pub fn open_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(conn: Connection) -> Result<Store> {
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v > SCHEMA_VERSION {
            return Err(Error::Data(format!("the database was made by a newer Profito (schema {v})")));
        }
        conn.execute_batch(SCHEMA)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Store { conn: Mutex::new(conn) })
    }
    fn c(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ───────── settings (global) ─────────
    pub fn get_setting(&self, k: &str) -> Result<Option<String>> {
        Ok(self.c().query_row("SELECT v FROM settings WHERE k = ?1", [k], |r| r.get(0)).optional()?)
    }
    pub fn set_setting(&self, k: &str, v: &str) -> Result<()> {
        self.c().execute("INSERT INTO settings (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v", params![k, v])?;
        Ok(())
    }
    /// Adds to a numeric setting in one statement (usage counters).
    pub fn add_number(&self, k: &str, delta: f64) -> Result<()> {
        self.c().execute("INSERT INTO settings (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = CAST(CAST(v AS REAL) + CAST(?2 AS REAL) AS TEXT)", params![k, delta.to_string()])?;
        Ok(())
    }
    pub fn get_number(&self, k: &str) -> f64 {
        self.get_setting(k).ok().flatten().and_then(|v| v.parse().ok()).unwrap_or(0.0)
    }
    pub fn del_setting(&self, k: &str) -> Result<()> {
        self.c().execute("DELETE FROM settings WHERE k = ?1", [k])?;
        Ok(())
    }

    // ───────── agent state ─────────
    pub fn save_state(&self, mode: &str, st: &PersistedState) -> Result<()> {
        let json = serde_json::to_string(st).map_err(|e| Error::Data(e.to_string()))?;
        self.c().execute("INSERT INTO agent_state (mode, k, v) VALUES (?1, 'state', ?2) ON CONFLICT(mode, k) DO UPDATE SET v = excluded.v", params![mode, json])?;
        Ok(())
    }
    pub fn load_state(&self, mode: &str) -> Result<Option<PersistedState>> {
        let json: Option<String> = self.c().query_row("SELECT v FROM agent_state WHERE mode = ?1 AND k = 'state'", [mode], |r| r.get(0)).optional()?;
        match json {
            Some(j) => Ok(Some(serde_json::from_str(&j).map_err(|e| Error::Data(format!("stored agent state is unreadable: {e}")))?)),
            None => Ok(None),
        }
    }

    // ───────── trades · feed · markers · candles ─────────
    pub fn put_trade(&self, mode: &str, t: &ClosedTrade) -> Result<()> {
        let json = serde_json::to_string(t).map_err(|e| Error::Data(e.to_string()))?;
        self.c().execute("INSERT OR REPLACE INTO trades (mode, id, closed_at, json) VALUES (?1, ?2, ?3, ?4)", params![mode, t.id as i64, t.closed_at as i64, json])?;
        Ok(())
    }
    /// Newest first.
    pub fn trades(&self, mode: &str, limit: usize) -> Result<Vec<ClosedTrade>> {
        self.rows("SELECT json FROM trades WHERE mode = ?1 ORDER BY closed_at DESC, id DESC LIMIT ?2", mode, limit)
    }
    pub fn put_feed(&self, mode: &str, r: &FeedRow) -> Result<()> {
        let json = serde_json::to_string(r).map_err(|e| Error::Data(e.to_string()))?;
        self.c().execute("INSERT OR REPLACE INTO feed (mode, id, ts, json) VALUES (?1, ?2, ?3, ?4)", params![mode, r.id as i64, r.ts as i64, json])?;
        Ok(())
    }
    /// Newest first.
    pub fn feed(&self, mode: &str, limit: usize) -> Result<Vec<FeedRow>> {
        self.rows("SELECT json FROM feed WHERE mode = ?1 ORDER BY ts DESC, id DESC LIMIT ?2", mode, limit)
    }
    pub fn put_marker(&self, mode: &str, m: &Marker) -> Result<()> {
        let json = serde_json::to_string(m).map_err(|e| Error::Data(e.to_string()))?;
        self.c().execute("INSERT INTO markers (mode, json) VALUES (?1, ?2)", params![mode, json])?;
        Ok(())
    }
    /// Oldest first.
    pub fn markers(&self, mode: &str, limit: usize) -> Result<Vec<Marker>> {
        let mut v: Vec<Marker> = self.rows("SELECT json FROM markers WHERE mode = ?1 ORDER BY n DESC LIMIT ?2", mode, limit)?;
        v.reverse();
        Ok(v)
    }
    pub fn put_candles(&self, mode: &str, candles: &[Candle]) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        {
            let mut st = tx.prepare("INSERT OR REPLACE INTO equity (mode, minute, o, h, l, c, v) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
            for k in candles {
                st.execute(params![mode, k.0, k.1, k.2, k.3, k.4, k.5])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    /// Oldest first.
    pub fn candles(&self, mode: &str, limit: usize) -> Result<Vec<Candle>> {
        let c = self.c();
        let mut st = c.prepare("SELECT minute, o, h, l, c, v FROM equity WHERE mode = ?1 ORDER BY minute DESC LIMIT ?2")?;
        let mut v: Vec<Candle> = st.query_map(params![mode, limit as i64], |r| Ok(Candle(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<std::result::Result<_, _>>()?;
        v.reverse();
        Ok(v)
    }
    fn rows<T: serde::de::DeserializeOwned>(&self, sql: &str, mode: &str, limit: usize) -> Result<Vec<T>> {
        let c = self.c();
        let mut st = c.prepare(sql)?;
        let raw: Vec<String> = st.query_map(params![mode, limit as i64], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
        // One unreadable row must not hide the rest of the history.
        Ok(raw.iter().filter_map(|j| serde_json::from_str(j).ok()).collect())
    }

    // ───────── money movements ─────────
    pub fn add_movement(&self, mode: &str, m: &Movement) -> Result<i64> {
        let c = self.c();
        c.execute("INSERT INTO movements (mode, ts, kind, title, sub, amount, fee, status, sig) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![mode, m.ts as i64, m.kind, m.title, m.sub, m.amount, m.fee, m.status, m.sig])?;
        Ok(c.last_insert_rowid())
    }
    pub fn set_movement_status(&self, id: i64, status: &str, sig: Option<&str>) -> Result<()> {
        self.c().execute("UPDATE movements SET status = ?2, sig = COALESCE(?3, sig) WHERE id = ?1", params![id, status, sig])?;
        Ok(())
    }
    /// Newest first.
    pub fn movements(&self, mode: &str, limit: usize) -> Result<Vec<Movement>> {
        let c = self.c();
        let mut st = c.prepare("SELECT id, ts, kind, title, sub, amount, fee, status, sig FROM movements WHERE mode = ?1 ORDER BY ts DESC, id DESC LIMIT ?2")?;
        let v = st.query_map(params![mode, limit as i64], |r| Ok(Movement { id: r.get(0)?, ts: r.get::<_, i64>(1)? as u64, kind: r.get(2)?, title: r.get(3)?, sub: r.get(4)?, amount: r.get(5)?, fee: r.get(6)?, status: r.get(7)?, sig: r.get(8)? }))?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    /// Everything the hub needs to resume one account.
    pub fn restore(&self, mode: &str) -> Result<Restored> {
        Ok(Restored {
            state: self.load_state(mode)?,
            closed: self.trades(mode, 500)?,
            feed: self.feed(mode, 80)?,
            candles: self.candles(mode, 20 * 1440)?,
            markers: self.markers(mode, 600)?,
        })
    }
}

/// Writes the hub's state to the database as it happens. Trades, feed rows and markers are written at once;
/// agent state and the latest candles every 5 s when something changed (and by `persist_now` on shutdown).
pub fn spawn_persister(hub: Arc<Hub>, store: Arc<Store>) -> tokio::task::JoinHandle<()> {
    let mode = hub.mode().key().to_string();
    let mut rx = hub.subscribe();
    tokio::spawn(async move {
        let mut dirty = true;
        let mut iv = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(Event::Feed { row }) => { log(store.put_feed(&mode, &row)); dirty = true; }
                    Ok(Event::Trade { trade }) => { log(store.put_trade(&mode, &trade)); log(store.save_state(&mode, &hub.export_state())); }
                    Ok(Event::Marker { marker }) => log(store.put_marker(&mode, &marker)),
                    Ok(Event::Status { .. }) => dirty = true,
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => dirty = true,
                    Err(RecvError::Closed) => break,
                },
                _ = iv.tick() => if std::mem::take(&mut dirty) { persist_now(&hub, &store); }
            }
        }
    })
}

/// Saves agent state and the recent candles now.
pub fn persist_now(hub: &Hub, store: &Store) {
    let mode = hub.mode().key();
    log(store.save_state(mode, &hub.export_state()));
    log(store.put_candles(mode, &hub.recent_candles(5)));
}

fn log(r: Result<()>) {
    if let Err(e) = r {
        tracing::warn!("could not save: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use profito_config::{Caller, Config, RiskLevel};
    use profito_core::{now_ms, Coin, Mode, Quote, SellReason};

    fn quote(sym: &str) -> Quote {
        Quote { coin: Coin { mint: format!("M_{sym}"), symbol: sym.into(), name: sym.into(), logo: "x.svg".into() }, price_usd: 0.01, liquidity_usd: 100_000.0, mcap_usd: 1e6, volume_5m_usd: 1.0, change_5m_pct: 1.0, change_1h_pct: 1.0, buys_5m: 5, sells_5m: 3, age_secs: Some(999), ts_ms: now_ms() }
    }

    #[test]
    fn settings_round_trip_and_overwrite() {
        let s = Store::open_memory().unwrap();
        assert_eq!(s.get_setting("mode").unwrap(), None);
        s.set_setting("mode", "paper").unwrap();
        s.set_setting("mode", "live").unwrap();
        assert_eq!(s.get_setting("mode").unwrap().as_deref(), Some("live"));
        s.del_setting("mode").unwrap();
        assert_eq!(s.get_setting("mode").unwrap(), None);
    }

    #[test]
    fn usage_counters_accumulate_and_survive_in_the_database() {
        use profito_core::{Usage, UsageSink};
        let s = Arc::new(Store::open_memory().unwrap());
        s.add("2026-12", "ai_in", 1000.0);
        s.add("2026-12", "ai_in", 500.0);
        assert_eq!(s.get("2026-12", "ai_in"), 1500.0);
        assert_eq!(s.get("2026-11", "ai_in"), 0.0);
        let u = Usage::new(s.clone());
        u.record_ai(1_000_000, 0);
        assert!(u.report().ai_usd > 0.04);
    }

    #[test]
    fn a_whole_account_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profito.sqlite");
        // session 1: trade, close, keep one open, change settings
        let (id_open, id_closed, cash, uid) = {
            let hub = Hub::new(Config::default());
            let caller = Caller { id: "kofi-mensah".into(), handle: "@kofi".into(), ..Default::default() };
            let a = hub.open(&quote("AAA"), &caller, 200.0);
            let b = hub.open(&quote("BBB"), &caller, 100.0);
            hub.assign(a.id, 1);
            hub.assign(b.id, 1);
            hub.close(a.id, SellReason::Manual, "test").unwrap();
            hub.set_level(RiskLevel::Strong);
            hub.set_paused(true);
            hub.tick();
            let store = Store::open(&path).unwrap();
            // what the persister writes, written by hand
            let snap = hub.snapshot();
            for t in &snap.closed { store.put_trade("paper", t).unwrap(); }
            for r in &snap.feed { store.put_feed("paper", r).unwrap(); }
            persist_now(&hub, &store);
            let st = hub.export_state();
            (b.id, a.id, st.cash, st.uid)
        };
        // session 2: new process, new hub, same file
        let store = Store::open(&path).unwrap();
        let hub = Hub::new(Config::default());
        hub.restore(store.restore("paper").unwrap());
        let snap = hub.snapshot();
        assert_eq!(snap.positions.len(), 1);
        assert_eq!(snap.positions[0].id, id_open);
        assert_eq!(snap.positions[0].mgr, 1);
        assert!(snap.positions[0].seen_ms_is_fresh());
        assert_eq!(snap.closed.len(), 1);
        assert_eq!(snap.closed[0].id, id_closed);
        assert!((snap.status.cash - cash).abs() < 1e-9);
        assert_eq!(snap.status.risk, "strong");
        assert!(snap.status.paused);
        assert!(!snap.feed.is_empty());
        assert!(snap.base.len() >= 90);
        // ids keep growing instead of colliding with stored rows
        assert!(hub.export_state().uid >= uid);
    }

    trait Fresh {
        fn seen_ms_is_fresh(&self) -> bool;
    }
    impl Fresh for profito_core::Position {
        fn seen_ms_is_fresh(&self) -> bool {
            now_ms().saturating_sub(self.seen_ms) < 5_000
        }
    }

    #[test]
    fn paper_and_live_accounts_are_separate() {
        let s = Store::open_memory().unwrap();
        let hub = Hub::with_mode(Config::default(), Mode::Live, 0.0);
        let caller = Caller { id: "x".into(), handle: "@x".into(), ..Default::default() };
        let p = hub.open(&quote("AAA"), &caller, 50.0);
        let t = hub.close(p.id, SellReason::Manual, "t").unwrap();
        s.put_trade("live", &t).unwrap();
        s.save_state("live", &hub.export_state()).unwrap();
        assert_eq!(s.trades("live", 10).unwrap().len(), 1);
        assert!(s.trades("paper", 10).unwrap().is_empty());
        assert!(s.load_state("paper").unwrap().is_none());
        assert!(s.load_state("live").unwrap().is_some());
        let r = s.restore("paper").unwrap();
        assert!(r.state.is_none() && r.closed.is_empty() && r.candles.is_empty());
    }

    #[test]
    fn candles_upsert_and_movements() {
        let s = Store::open_memory().unwrap();
        s.put_candles("paper", &[Candle(60, 1.0, 1.0, 1.0, 1.0, 0.0), Candle(120, 1.0, 2.0, 1.0, 2.0, 5.0)]).unwrap();
        s.put_candles("paper", &[Candle(120, 1.0, 3.0, 1.0, 3.0, 9.0)]).unwrap(); // same minute: replaced
        let c = s.candles("paper", 10).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[1].4, 3.0);
        assert_eq!(c[0].0, 60);
        let id = s.add_movement("live", &Movement { id: 0, ts: 10, kind: "wd".into(), title: "Withdrawal".into(), sub: "USDC".into(), amount: -25.0, fee: 0.01, status: "pending".into(), sig: None }).unwrap();
        s.set_movement_status(id, "ok", Some("5xSig")).unwrap();
        let m = s.movements("live", 10).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].status.as_str(), m[0].sig.as_deref(), m[0].amount), ("ok", Some("5xSig"), -25.0));
        assert!(s.movements("paper", 10).unwrap().is_empty());
    }

    #[test]
    fn a_newer_schema_is_refused_and_a_bad_row_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.sqlite");
        {
            let c = Connection::open(&p).unwrap();
            c.pragma_update(None, "user_version", 99).unwrap();
        }
        assert!(Store::open(&p).is_err());
        let s = Store::open_memory().unwrap();
        s.c().execute("INSERT INTO feed (mode, id, ts, json) VALUES ('paper', 1, 1, 'not json')", []).unwrap();
        assert!(s.feed("paper", 10).unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_persister_writes_trades_as_they_happen() {
        let store = Arc::new(Store::open_memory().unwrap());
        let hub = Hub::new(Config::default());
        let h = spawn_persister(hub.clone(), store.clone());
        let caller = Caller { id: "x".into(), handle: "@x".into(), ..Default::default() };
        let p = hub.open(&quote("AAA"), &caller, 50.0);
        hub.close(p.id, SellReason::Manual, "t").unwrap();
        for _ in 0..100 {
            if !store.trades("paper", 5).unwrap().is_empty() { break; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(store.trades("paper", 5).unwrap().len(), 1);
        assert!(store.load_state("paper").unwrap().is_some());
        assert!(!store.feed("paper", 5).unwrap().is_empty());
        h.abort();
    }
}
