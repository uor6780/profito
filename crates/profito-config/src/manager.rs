//! The live copy of `profito.toml` and `callers.toml`: edits from the app are written back to the files (comments in
//! `profito.toml` survive), edits made by hand in the files are noticed within a couple of seconds. Everyone else asks
//! this object for the current values, so most settings apply without a restart.
use crate::{Caller, CallersFile, Config, ConfigError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::SystemTime;

/// One value to write into `profito.toml`.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    F(f64),
    I(i64),
    B(bool),
    S(String),
    /// Remove the key (back to its default).
    Unset,
}
/// A set of `(section, key, value)` edits, applied together or not at all.
#[derive(Debug, Clone, Default)]
pub struct Patch(pub Vec<(String, String, Val)>);
impl Patch {
    pub fn set(mut self, section: &str, key: &str, v: Val) -> Self {
        self.0.push((section.into(), key.into(), v));
        self
    }
}

/// What the user chose in the risk sheet. Fractions, like the rest of the config (0.20 = 20 %).
/// For a quick pick only `level` matters; for Custom the other fields are the user's numbers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RiskChoice {
    pub level: Option<crate::RiskLevel>,
    pub pct: Option<f64>,
    pub max_coins: Option<u32>,
    pub daily_stop_pct: Option<f64>,
    pub stop_loss_pct: Option<f64>,
    pub take_profit_pct: Option<f64>,
}

impl RiskChoice {
    /// Friendly, range-checked errors (the config validator is the last line of defence, this gives the user a clear message).
    pub fn validate(&self) -> Result<(), String> {
        use crate::{CUSTOM_PCT_MAX, CUSTOM_PCT_MIN, MAX_COINS_LIMIT};
        let frac = |name: &str, v: Option<f64>| match v {
            Some(x) if !(x.is_finite() && x > 0.0 && x <= 1.0) => Err(format!("{name} must be between 1 % and 100 %")),
            _ => Ok(()),
        };
        if let Some(p) = self.pct {
            if !(p.is_finite() && (CUSTOM_PCT_MIN..=CUSTOM_PCT_MAX).contains(&p)) { return Err("Per buy must be between 1 % and 100 % of your total".into()); }
        }
        if let Some(m) = self.max_coins {
            if m == 0 || m > MAX_COINS_LIMIT { return Err(format!("Max coins must be between 1 and {MAX_COINS_LIMIT}")); }
        }
        frac("Daily stop", self.daily_stop_pct)?;
        frac("Stop loss", self.stop_loss_pct)?;
        frac("Take profit", self.take_profit_pct)
    }

    /// The edits for `profito.toml`. A quick pick clears the custom overrides (its own defaults apply again);
    /// Custom writes the user's numbers, and a number left out goes back to the default (so nothing stale survives).
    pub fn patch(&self) -> Patch {
        use crate::RiskLevel;
        let level = self.level.unwrap_or_default();
        let mut p = Patch::default().set("risk", "level", Val::S(level.key().into()));
        if level == RiskLevel::Custom {
            p = p.set("risk", "custom_pct", Val::F(self.pct.unwrap_or(crate::CUSTOM_PCT_DEFAULT)));
            p = p.set("risk", "max_coins", self.max_coins.map_or(Val::Unset, |v| Val::I(v as i64)));
            p = p.set("risk", "daily_stop_pct", self.daily_stop_pct.map_or(Val::Unset, Val::F));
            p = p.set("risk", "stop_loss_pct", self.stop_loss_pct.map_or(Val::Unset, Val::F));
        } else {
            for k in ["max_coins", "daily_stop_pct", "stop_loss_pct"] {
                p = p.set("risk", k, Val::Unset);
            }
        }
        if let Some(tp) = self.take_profit_pct {
            p = p.set("risk", "take_profit_pct", Val::F(tp));
        }
        p
    }
}

pub struct ConfigManager {
    path: PathBuf,
    callers_path: PathBuf,
    cfg: RwLock<Arc<Config>>,
    callers: RwLock<Vec<Caller>>,
    rev: AtomicU64,
    mtimes: Mutex<(Option<SystemTime>, Option<SystemTime>)>,
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl ConfigManager {
    pub fn load(path: &Path, callers_path: &Path) -> Result<Arc<Self>, ConfigError> {
        let cfg = Config::load(path)?;
        let callers = CallersFile::load(callers_path)?.callers;
        Ok(Arc::new(Self { path: path.into(), callers_path: callers_path.into(), cfg: RwLock::new(Arc::new(cfg)), callers: RwLock::new(callers), rev: AtomicU64::new(1), mtimes: Mutex::new((mtime(path), mtime(callers_path))) }))
    }
    /// Files live in `dir` (tests).
    pub fn for_tests(dir: &Path, cfg: Config, callers: Vec<Caller>) -> Arc<Self> {
        Arc::new(Self { path: dir.join("profito.toml"), callers_path: dir.join("callers.toml"), cfg: RwLock::new(Arc::new(cfg)), callers: RwLock::new(callers), rev: AtomicU64::new(1), mtimes: Mutex::new((None, None)) })
    }
    pub fn cfg(&self) -> Arc<Config> {
        self.cfg.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// Every caller in the list, enabled or not.
    pub fn callers(&self) -> Vec<Caller> {
        self.callers.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// The ones the buyer actually follows: switched on, real (not a fictional placeholder), with an address.
    pub fn enabled_callers(&self) -> Vec<Caller> {
        self.callers().into_iter().filter(|c| c.enabled && !c.placeholder && !c.address.is_empty()).collect()
    }
    /// Bumped on every change: watchers compare it to know when to re-read.
    pub fn rev(&self) -> u64 {
        self.rev.load(Ordering::Relaxed)
    }
    /// The folder that holds the two files.
    pub fn dir(&self) -> PathBuf {
        let d = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        if d.as_os_str().is_empty() { PathBuf::from(".") } else { d }
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn callers_path(&self) -> &Path {
        &self.callers_path
    }
    fn bump(&self) {
        self.rev.fetch_add(1, Ordering::Relaxed);
    }
    fn remember_mtimes(&self) {
        *self.mtimes.lock().unwrap_or_else(|e| e.into_inner()) = (mtime(&self.path), mtime(&self.callers_path));
    }

    /// Looks at the two files; if one changed by hand, parses it. `Some(Err)` = it changed but is invalid (the old
    /// values stay in force). `Some(Ok(what))` = reloaded.
    pub fn reload_if_changed(&self) -> Option<Result<String, String>> {
        let now = (mtime(&self.path), mtime(&self.callers_path));
        let before = *self.mtimes.lock().unwrap_or_else(|e| e.into_inner());
        if now == before {
            return None;
        }
        *self.mtimes.lock().unwrap_or_else(|e| e.into_inner()) = now;
        let mut done = vec![];
        if now.0 != before.0 {
            match Config::load(&self.path) {
                Ok(c) => {
                    *self.cfg.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(c);
                    done.push("profito.toml");
                }
                Err(e) => return Some(Err(format!("profito.toml: {e}"))),
            }
        }
        if now.1 != before.1 {
            match CallersFile::load(&self.callers_path) {
                Ok(f) => {
                    *self.callers.write().unwrap_or_else(|e| e.into_inner()) = f.callers;
                    done.push("callers.toml");
                }
                Err(e) => return Some(Err(format!("callers.toml: {e}"))),
            }
        }
        self.bump();
        Some(Ok(done.join(" + ")))
    }

    /// Replaces the caller list and writes `callers.toml`.
    pub fn set_callers(&self, list: Vec<Caller>) -> Result<(), ConfigError> {
        let f = CallersFile { callers: list };
        // Validate exactly what would be read back.
        let parsed = CallersFile::parse(&f.to_toml(), "callers")?;
        f.save(&self.callers_path)?;
        *self.callers.write().unwrap_or_else(|e| e.into_inner()) = parsed.callers;
        self.remember_mtimes();
        self.bump();
        Ok(())
    }

    /// Applies edits to `profito.toml` (comments preserved), validates the result, writes it, and makes it current.
    pub fn patch(&self, p: &Patch) -> Result<(), ConfigError> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(ConfigError::Io(self.path.display().to_string(), e.to_string())),
        };
        let new_text = apply_patch(&text, p).map_err(|e| ConfigError::Parse(self.path.display().to_string(), e))?;
        let cfg = Config::parse(&new_text, &self.path.display().to_string())?;
        let io = |e: std::io::Error| ConfigError::Io(self.path.display().to_string(), e.to_string());
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, &new_text).map_err(io)?;
        std::fs::rename(&tmp, &self.path).map_err(io)?;
        *self.cfg.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(cfg);
        self.remember_mtimes();
        self.bump();
        Ok(())
    }
}

/// Pure text edit, exposed for tests.
pub fn apply_patch(text: &str, p: &Patch) -> Result<String, String> {
    use toml_edit::{value, DocumentMut, Item, Table};
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    for (section, key, v) in &p.0 {
        if !doc.contains_key(section) {
            doc[section.as_str()] = Item::Table(Table::new());
        }
        let Some(t) = doc[section.as_str()].as_table_mut() else { return Err(format!("[{section}] is not a table")) };
        match v {
            Val::Unset => {
                t.remove(key);
            }
            Val::F(x) => t[key.as_str()] = value(*x),
            Val::I(x) => t[key.as_str()] = value(*x),
            Val::B(x) => t[key.as_str()] = value(*x),
            Val::S(x) => t[key.as_str()] = value(x.as_str()),
        }
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("profito-mgr-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    const CALLERS: &str = "[[callers]]\nid='a'\nhandle='@a'\naddress='5B79fMkcFeRTiwm7ehsZsFiKsC7m7n1Bgv9yLxPp9q2X'\n";

    #[test]
    fn patch_keeps_comments_and_validates() {
        let t = "# my notes\n[risk]\ntake_profit_pct = 0.12   # sell here\n";
        let out = apply_patch(t, &Patch::default().set("risk", "take_profit_pct", Val::F(0.2)).set("rug", "drop_pct", Val::F(0.3))).unwrap();
        assert!(out.contains("# my notes") && out.contains("0.2") && out.contains("[rug]"));
        let c = Config::parse(&out, "t").unwrap();
        assert_eq!((c.risk.take_profit_pct, c.rug.drop_pct), (0.2, 0.3));
        let back = apply_patch(&out, &Patch::default().set("risk", "take_profit_pct", Val::Unset)).unwrap();
        assert_eq!(Config::parse(&back, "t").unwrap().risk.take_profit_pct, Config::default().risk.take_profit_pct);
    }

    #[test]
    fn a_bad_patch_changes_nothing() {
        let d = tmp("bad");
        std::fs::write(d.join("callers.toml"), CALLERS).unwrap();
        std::fs::write(d.join("profito.toml"), "[risk]\nlevel='medium'\n").unwrap();
        let m = ConfigManager::load(&d.join("profito.toml"), &d.join("callers.toml")).unwrap();
        let r0 = m.rev();
        assert!(m.patch(&Patch::default().set("risk", "take_profit_pct", Val::F(7.0))).is_err());
        assert_eq!((m.rev(), m.cfg().risk.take_profit_pct), (r0, 0.12));
        assert!(!std::fs::read_to_string(d.join("profito.toml")).unwrap().contains("take_profit"));
        m.patch(&Patch::default().set("risk", "take_profit_pct", Val::F(0.2))).unwrap();
        assert_eq!(m.cfg().risk.take_profit_pct, 0.2);
        assert!(m.rev() > r0);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn hand_edits_are_picked_up_and_broken_ones_are_ignored() {
        let d = tmp("hot");
        std::fs::write(d.join("callers.toml"), CALLERS).unwrap();
        let m = ConfigManager::load(&d.join("profito.toml"), &d.join("callers.toml")).unwrap();
        assert!(m.reload_if_changed().is_none());
        std::thread::sleep(std::time::Duration::from_millis(1100)); // mtime granularity
        std::fs::write(d.join("profito.toml"), "[risk]\ntake_profit_pct = 0.3\n").unwrap();
        assert!(matches!(m.reload_if_changed(), Some(Ok(_))));
        assert_eq!(m.cfg().risk.take_profit_pct, 0.3);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(d.join("profito.toml"), "[risk]\ntake_profit_pct = 99\n").unwrap();
        assert!(matches!(m.reload_if_changed(), Some(Err(_))));
        assert_eq!(m.cfg().risk.take_profit_pct, 0.3, "the last good values stay");
        assert!(m.reload_if_changed().is_none(), "an invalid file is reported once, not every second");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn callers_are_saved_and_disabled_ones_are_not_tracked() {
        let d = tmp("callers");
        std::fs::write(d.join("callers.toml"), CALLERS).unwrap();
        let m = ConfigManager::load(&d.join("profito.toml"), &d.join("callers.toml")).unwrap();
        assert_eq!(m.enabled_callers().len(), 1);
        let mut l = m.callers();
        l[0].enabled = false;
        l.push(Caller { id: "b".into(), handle: "@b".into(), address: "4Be9CvxqHW6BYiRAxW9Q3xu1ycTMWaL5z8NX4HR3ha7t".into(), ..Default::default() });
        m.set_callers(l).unwrap();
        assert_eq!(m.enabled_callers().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(CallersFile::load(&d.join("callers.toml")).unwrap().callers.len(), 2);
        assert!(m.reload_if_changed().is_none(), "our own write is not a hand edit");
        assert!(m.set_callers(vec![Caller { id: "x".into(), handle: "@x".into(), address: "nope".into(), ..Default::default() }]).is_err());
        std::fs::remove_dir_all(&d).ok();
    }
}
