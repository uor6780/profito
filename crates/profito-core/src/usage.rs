//! What this month's AI and RPC use costs, and the spending cap that pauses the AI when reached.
//! Persistence is behind `UsageSink` (the SQLite store implements it), so the meter itself is plain logic.
use crate::types::now_ms;
use serde::Serialize;
use std::sync::{Arc, Mutex};

/// Typesafe price per million INPUT tokens (output is free). Source: docs.typesafe.ai pricing.
pub const AI_USD_PER_M_INPUT: f64 = 0.042;

pub trait UsageSink: Send + Sync {
    fn add(&self, month: &str, kind: &str, amount: f64);
    fn get(&self, month: &str, kind: &str) -> f64;
}

/// In-memory sink (tests, and the fallback when there is no database).
#[derive(Default)]
pub struct MemorySink(Mutex<std::collections::HashMap<String, f64>>);
impl UsageSink for MemorySink {
    fn add(&self, month: &str, kind: &str, amount: f64) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()).entry(format!("{month}/{kind}")).or_default() += amount;
    }
    fn get(&self, month: &str, kind: &str) -> f64 {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&format!("{month}/{kind}")).copied().unwrap_or(0.0)
    }
}

/// "2026-12" for a unix time in ms (UTC).
pub fn month_key(ms: u64) -> String {
    let z = (ms / 86_400_000) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}")
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub month: String,
    pub ai_calls: u64,
    pub ai_input_tokens: u64,
    pub ai_usd: f64,
    pub rpc_calls: u64,
    pub rpc_usd: f64,
    /// True when the user's RPC is a custom (probably paid) one: only then is the RPC line shown.
    pub rpc_paid: bool,
    pub rpc_priced: bool,
    pub total_usd: f64,
    pub cap_usd: Option<f64>,
    /// The cap is reached: AI calls are paused and the fixed rule decides.
    pub blocked: bool,
}

struct Settings {
    cap: Option<f64>,
    rpc_usd_per_m: f64,
    rpc_paid: bool,
}

pub struct Usage {
    sink: Arc<dyn UsageSink>,
    s: Mutex<Settings>,
}

impl Usage {
    pub fn new(sink: Arc<dyn UsageSink>) -> Arc<Usage> {
        Arc::new(Usage { sink, s: Mutex::new(Settings { cap: None, rpc_usd_per_m: 0.0, rpc_paid: false }) })
    }
    pub fn in_memory() -> Arc<Usage> {
        Usage::new(Arc::new(MemorySink::default()))
    }
    fn st(&self) -> std::sync::MutexGuard<'_, Settings> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set_cap(&self, cap: Option<f64>) {
        self.st().cap = cap.filter(|c| *c > 0.0);
    }
    pub fn cap(&self) -> Option<f64> {
        self.st().cap
    }
    pub fn set_rpc_pricing(&self, paid: bool, usd_per_million_calls: f64) {
        let mut s = self.st();
        s.rpc_paid = paid;
        s.rpc_usd_per_m = usd_per_million_calls.max(0.0);
    }
    pub fn record_ai(&self, input_tokens: u64, _output_tokens: u64) {
        let m = month_key(now_ms());
        self.sink.add(&m, "ai_calls", 1.0);
        self.sink.add(&m, "ai_in", input_tokens as f64);
    }
    pub fn record_rpc(&self, calls: u64) {
        if calls > 0 {
            self.sink.add(&month_key(now_ms()), "rpc_calls", calls as f64);
        }
    }
    pub fn report(&self) -> UsageReport {
        self.report_at(now_ms())
    }
    pub fn report_at(&self, ms: u64) -> UsageReport {
        let m = month_key(ms);
        let s = self.st();
        let ai_in = self.sink.get(&m, "ai_in");
        let ai_usd = ai_in / 1e6 * AI_USD_PER_M_INPUT;
        let rpc_calls = self.sink.get(&m, "rpc_calls");
        let rpc_usd = if s.rpc_paid { rpc_calls / 1e6 * s.rpc_usd_per_m } else { 0.0 };
        let total = ai_usd + rpc_usd;
        UsageReport {
            month: m.clone(),
            ai_calls: self.sink.get(&m, "ai_calls") as u64,
            ai_input_tokens: ai_in as u64,
            ai_usd,
            rpc_calls: rpc_calls as u64,
            rpc_usd,
            rpc_paid: s.rpc_paid,
            rpc_priced: s.rpc_usd_per_m > 0.0,
            total_usd: total,
            cap_usd: s.cap,
            blocked: s.cap.is_some_and(|c| total >= c),
        }
    }
    /// True once this month's spend reached the cap: the AI must not be called.
    pub fn ai_blocked(&self) -> bool {
        self.report().blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_keys_are_utc() {
        assert_eq!(month_key(0), "1970-01");
        assert_eq!(month_key(1_700_000_000_000), "2023-11");
        assert_eq!(month_key(1_709_164_800_000), "2024-02");
        assert_eq!(month_key(1_798_761_600_000 - 1), "2026-12"); // the last millisecond of 2026
        assert_eq!(month_key(1_798_761_600_000), "2027-01");
    }

    #[test]
    fn typesafe_price_is_0_042_per_million_input_tokens() {
        let u = Usage::in_memory();
        u.record_ai(1_000_000, 500);
        u.record_ai(1_000_000, 0);
        let r = u.report();
        assert_eq!((r.ai_calls, r.ai_input_tokens), (2, 2_000_000));
        assert!((r.ai_usd - 0.084).abs() < 1e-9, "{}", r.ai_usd);
        assert!(!r.blocked && r.cap_usd.is_none());
    }

    #[test]
    fn the_cap_blocks_the_ai_and_a_new_month_starts_clean() {
        let u = Usage::in_memory();
        u.set_cap(Some(0.05));
        u.record_ai(1_000_000, 0);
        assert!(!u.ai_blocked(), "0.042 < 0.05");
        u.record_ai(500_000, 0);
        assert!(u.ai_blocked(), "0.063 >= 0.05");
        u.set_cap(None);
        assert!(!u.ai_blocked());
        u.set_cap(Some(0.05));
        let next_month = now_ms() + 40 * 86_400_000;
        assert_eq!(u.report_at(next_month).total_usd, 0.0);
        assert!(!u.report_at(next_month).blocked);
    }

    #[test]
    fn rpc_calls_cost_money_only_with_a_paid_provider_and_a_price() {
        let u = Usage::in_memory();
        u.record_rpc(2_000_000);
        assert_eq!(u.report().rpc_usd, 0.0);
        u.set_rpc_pricing(true, 5.0);
        let r = u.report();
        assert!((r.rpc_usd - 10.0).abs() < 1e-9 && r.rpc_paid && r.rpc_priced);
        u.set_cap(Some(5.0));
        assert!(u.ai_blocked(), "paid RPC counts towards the cap");
    }
}
