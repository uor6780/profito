//! Anti-herding. If thousands of installs follow the same wallets they all buy the same coin in the same second and
//! become the exit liquidity of the very traders they copy. Each install therefore gets a random seed (kept in its
//! database) and, from it:
//!  * a fixed subset of the callers it acts on (`subset_pct`, at least `min_callers`),
//!  * a small random wait before each buy (`entry_delay_max_secs`),
//!  * a slightly smaller size (`size_jitter_pct`; never above what the risk level allows).
//!
//! All of it is configurable in `[diversity]`, and can be switched off.
use async_trait::async_trait;
use profito_config::{Caller, Config, DiversityCfg};
use profito_core::{Callout, CalloutSource};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

pub struct Diversity {
    seed: u64,
    rng: Mutex<u64>,
}

impl Diversity {
    pub fn new(seed: u64) -> Arc<Self> {
        Arc::new(Self { seed, rng: Mutex::new(splitmix(seed ^ 0xA5A5)) })
    }
    pub fn seed(&self) -> u64 {
        self.seed
    }
    /// A fresh random seed (OS time + process id mixed; it only has to differ between installs).
    pub fn random_seed() -> u64 {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        splitmix(t ^ (std::process::id() as u64).rotate_left(32) ^ fnv(&format!("{:p}", &t)))
    }
    fn unit(&self) -> f64 {
        let mut s = self.rng.lock().unwrap_or_else(|e| e.into_inner());
        *s = splitmix(*s);
        (*s >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The callers (by id) this install follows. Stable for a given seed and list.
    pub fn subset(&self, callers: &[Caller], c: &DiversityCfg) -> HashSet<String> {
        if !c.enabled || callers.is_empty() {
            return callers.iter().map(|x| x.id.clone()).collect();
        }
        let want = ((callers.len() as f64 * c.subset_pct).ceil() as usize).max(c.min_callers as usize).min(callers.len());
        let mut ranked: Vec<(&str, u64)> = callers.iter().map(|x| (x.id.as_str(), splitmix(self.seed ^ fnv(&x.id)))).collect();
        ranked.sort_by_key(|(_, h)| *h);
        ranked.into_iter().take(want).map(|(id, _)| id.to_string()).collect()
    }
    pub fn entry_delay(&self, c: &DiversityCfg) -> Duration {
        if !c.enabled || c.entry_delay_max_secs <= 0.0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(self.unit() * c.entry_delay_max_secs)
    }
    /// `usd` scaled by a random factor in `[1 - size_jitter_pct, 1]`: never more than the risk level allowed.
    pub fn size(&self, usd: f64, c: &DiversityCfg) -> f64 {
        if !c.enabled || c.size_jitter_pct <= 0.0 {
            return usd;
        }
        usd * (1.0 - self.unit() * c.size_jitter_pct)
    }
}

/// Wraps a callout source: drops callouts of callers outside this install's subset and delays the rest a little.
pub struct DiversifiedSource {
    inner: Box<dyn CalloutSource>,
    div: Arc<Diversity>,
    cfg: Arc<dyn Fn() -> Arc<Config> + Send + Sync>,
    callers: Arc<dyn Fn() -> Vec<Caller> + Send + Sync>,
}
impl DiversifiedSource {
    pub fn new(inner: Box<dyn CalloutSource>, div: Arc<Diversity>, cfg: Arc<dyn Fn() -> Arc<Config> + Send + Sync>, callers: Arc<dyn Fn() -> Vec<Caller> + Send + Sync>) -> Self {
        Self { inner, div, cfg, callers }
    }
}
#[async_trait]
impl CalloutSource for DiversifiedSource {
    fn name(&self) -> &str {
        self.inner.name()
    }
    async fn next(&mut self) -> Option<Callout> {
        loop {
            let c = self.inner.next().await?;
            let cfg = (self.cfg)();
            if !cfg.diversity.enabled {
                return Some(c);
            }
            if !self.div.subset(&(self.callers)(), &cfg.diversity).contains(&c.caller.id) {
                tracing::debug!("diversity: {} is outside this install's subset, ignored", c.caller.handle);
                continue;
            }
            tokio::time::sleep(self.div.entry_delay(&cfg.diversity)).await;
            return Some(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use profito_core::{now_ms, Coin};

    fn callers(n: usize) -> Vec<Caller> {
        (0..n).map(|i| Caller { id: format!("c{i}"), handle: format!("@c{i}"), ..Default::default() }).collect()
    }
    fn cfg() -> DiversityCfg {
        DiversityCfg { enabled: true, subset_pct: 0.5, min_callers: 3, entry_delay_max_secs: 4.0, size_jitter_pct: 0.2 }
    }

    #[test]
    fn the_subset_is_stable_per_seed_sized_by_the_config_and_different_between_installs() {
        let list = callers(20);
        let a = Diversity::new(1).subset(&list, &cfg());
        assert_eq!(a.len(), 10);
        assert_eq!(a, Diversity::new(1).subset(&list, &cfg()), "same seed, same subset");
        let distinct = (2..12).filter(|s| Diversity::new(*s).subset(&list, &cfg()) != a).count();
        assert!(distinct >= 9, "other installs follow other callers ({distinct}/10 differ)");
        // never fewer than min_callers, never more than the list
        assert_eq!(Diversity::new(1).subset(&callers(4), &cfg()).len(), 3);
        assert_eq!(Diversity::new(1).subset(&callers(2), &cfg()).len(), 2);
        // disabled = everyone
        assert_eq!(Diversity::new(1).subset(&list, &DiversityCfg { enabled: false, ..cfg() }).len(), 20);
        // across many installs every caller is followed by a fair share of them (no caller is favoured)
        let mut count = vec![0; 20];
        for s in 0..400u64 {
            for id in Diversity::new(s * 7919).subset(&list, &cfg()) {
                count[id[1..].parse::<usize>().unwrap()] += 1;
            }
        }
        assert!(count.iter().all(|c| (140..=260).contains(c)), "{count:?}");
    }

    #[test]
    fn delay_and_size_stay_inside_their_limits() {
        let d = Diversity::new(5);
        for _ in 0..500 {
            assert!(d.entry_delay(&cfg()) <= Duration::from_secs(4));
            let s = d.size(100.0, &cfg());
            assert!((80.0..=100.0).contains(&s), "{s}: never above the risk level, at most 20 % below");
        }
        let spread: HashSet<u64> = (0..50).map(|_| d.size(100.0, &cfg()).to_bits()).collect();
        assert!(spread.len() > 40, "sizes actually vary");
        let off = DiversityCfg { enabled: false, ..cfg() };
        assert_eq!((d.size(100.0, &off), d.entry_delay(&off)), (100.0, Duration::ZERO));
        assert_ne!(Diversity::random_seed(), Diversity::random_seed().wrapping_add(0), "seeds are random per call");
    }

    #[tokio::test(start_paused = true)]
    async fn the_source_wrapper_filters_and_delays() {
        struct Fixed(Vec<Callout>);
        #[async_trait]
        impl CalloutSource for Fixed {
            fn name(&self) -> &str { "fixed" }
            async fn next(&mut self) -> Option<Callout> { if self.0.is_empty() { None } else { Some(self.0.remove(0)) } }
        }
        let list = callers(10);
        let div = Diversity::new(9);
        let sub = div.subset(&list, &cfg());
        let (inside, outside) = (list.iter().find(|c| sub.contains(&c.id)).unwrap().clone(), list.iter().find(|c| !sub.contains(&c.id)).unwrap().clone());
        let mk = |c: &Caller| Callout { coin: Coin { mint: "M".into(), symbol: "M".into(), name: "M".into(), logo: "".into() }, caller: c.clone(), ts_ms: now_ms() };
        let config = Arc::new(Config { diversity: cfg(), ..Default::default() });
        let l2 = list.clone();
        let mut s = DiversifiedSource::new(Box::new(Fixed(vec![mk(&outside), mk(&inside)])), div, Arc::new(move || config.clone()), Arc::new(move || l2.clone()));
        let t0 = tokio::time::Instant::now();
        let c = s.next().await.unwrap();
        assert_eq!(c.caller.id, inside.id, "the callout from outside the subset was dropped");
        assert!(t0.elapsed() <= Duration::from_secs(4));
        assert!(s.next().await.is_none());
    }
}
