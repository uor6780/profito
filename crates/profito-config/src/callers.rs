use crate::ConfigError;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A big trader whose buys the buyer follows. The shipped `callers.toml` holds real PUBLIC Solana wallets published on
/// public leaderboards, identified only by their on-chain / public handle (see the header of that file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Caller {
    pub id: String,
    pub handle: String,
    /// Why this caller counts (shown on the feed row), e.g. "30 d: +1.599 SOL" or "1,2 M $ en cartera".
    pub crit: String,
    /// Solana wallet address tracked on-chain.
    pub address: String,
    /// Fictional entry (offline demos only): never tracked on-chain.
    pub placeholder: bool,
    /// UI avatar path; filled from `id` when empty.
    pub avatar: String,
    /// Where the wallet was found (public page URL).
    pub source: String,
    /// Why it was included, in one line (numbers and date).
    pub why: String,
    /// Switch off to keep the entry in the list but stop following it.
    pub enabled: bool,
}
impl Default for Caller {
    fn default() -> Self {
        Self { id: String::new(), handle: String::new(), crit: String::new(), address: String::new(), placeholder: false, avatar: String::new(), source: String::new(), why: String::new(), enabled: true }
    }
}

/// Header written on top of `callers.toml` every time the app saves it.
pub const CALLERS_HEADER: &str = "\
# Who the buyer agent listens to: public Solana wallets of consistently profitable memecoin traders.
#
# THIS LIST IS TUNABLE. Add, remove or switch off (enabled = false) any entry, here or in
# Ajustes avanzados > Wallets de traders. Changes are picked up without a restart.
#
# Rules for the shipped list:
#  * only addresses that are already public on a leaderboard, identified by their on-chain / public handle
#    (never a real name, never inferred identities). Open an issue to have an entry removed.
#  * each entry says where it was found (`source`) and why it was included (`why`).
#  * past profit does NOT promise future profit: a followed wallet can be wrong, early, or exit before you.
";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CallersFile {
    #[serde(default)]
    pub callers: Vec<Caller>,
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

impl CallersFile {
    pub fn parse(text: &str, origin: &str) -> Result<Self, ConfigError> {
        let mut f: CallersFile = toml::from_str(text).map_err(|e| ConfigError::Parse(origin.into(), e.to_string()))?;
        let mut seen = std::collections::HashSet::new();
        for c in &mut f.callers {
            if c.id.is_empty() || c.handle.is_empty() {
                return Err(ConfigError::Invalid("each caller needs id and handle".into()));
            }
            if !seen.insert(c.id.clone()) {
                return Err(ConfigError::Invalid(format!("duplicated caller id {}", c.id)));
            }
            if !c.placeholder && !c.address.is_empty() && !is_solana_address(&c.address) {
                return Err(ConfigError::Invalid(format!("caller {}: {:?} is not a Solana address", c.id, c.address)));
            }
            if c.avatar.is_empty() {
                c.avatar = format!("vendor/avatars/{}.svg", c.id);
            }
        }
        Ok(f)
    }
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let t = std::fs::read_to_string(path).map_err(|e| ConfigError::Io(path.display().to_string(), e.to_string()))?;
        Self::parse(&t, &path.display().to_string())
    }
    /// The file as text: the shipped header, then one block per caller.
    pub fn to_toml(&self) -> String {
        let mut out = String::from(CALLERS_HEADER);
        for c in &self.callers {
            out.push_str("\n[[callers]]\n");
            out.push_str(&format!("id = {}\nhandle = {}\n", q(&c.id), q(&c.handle)));
            out.push_str(&format!("address = {}\ncrit = {}\n", q(&c.address), q(&c.crit)));
            if !c.source.is_empty() {
                out.push_str(&format!("source = {}\n", q(&c.source)));
            }
            if !c.why.is_empty() {
                out.push_str(&format!("why = {}\n", q(&c.why)));
            }
            if !c.enabled {
                out.push_str("enabled = false\n");
            }
            if c.placeholder {
                out.push_str("placeholder = true\n");
            }
            if c.avatar != format!("vendor/avatars/{}.svg", c.id) && !c.avatar.is_empty() {
                out.push_str(&format!("avatar = {}\n", q(&c.avatar)));
            }
        }
        out
    }
    /// Atomic write (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let io = |e: std::io::Error| ConfigError::Io(path.display().to_string(), e.to_string());
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml()).map_err(io)?;
        std::fs::rename(&tmp, path).map_err(io)
    }
}

/// The fictional callers of the offline demo (`--simulated`, `callouts.source = "replay"`). They are invented on purpose and
/// not real wallets: real handles must never be shown buying coins they did not buy.
pub fn demo_callers() -> Vec<Caller> {
    [("kofi-mensah", "@kofi_mensah", "482 k seguidores"), ("valeria-cruz", "@valecruz", "1,2 M $ en cartera"), ("bastian-keller", "@bastikeller", "215 k seguidores"), ("nadia-belkacem", "@nadia_bk", "640 k $ en cartera"),
     ("ibai-etxeberria", "@ibai_eh", "318 k seguidores"), ("freya-holm", "@freyaholm", "2,4 M $ en cartera"), ("dario-esposito", "@darioesp", "151 k seguidores"), ("mina-park", "@mina_park", "890 k $ en cartera")]
        .iter()
        .map(|(id, handle, crit)| Caller { id: (*id).into(), handle: (*handle).into(), crit: (*crit).into(), placeholder: true, avatar: format!("vendor/avatars/{id}.svg"), why: "personaje ficticio de la demostración sin conexión".into(), ..Default::default() })
        .collect()
}

/// Base58, 32..=44 chars, decodes to 32 bytes.
pub fn is_solana_address(s: &str) -> bool {
    const A: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    if !(32..=44).contains(&s.len()) || !s.chars().all(|c| A.contains(c)) {
        return false;
    }
    let mut bytes: Vec<u8> = vec![];
    for c in s.bytes() {
        let mut carry = A.bytes().position(|a| a == c).unwrap_or(0) as u32;
        for b in bytes.iter_mut() {
            carry += *b as u32 * 58;
            *b = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let zeros = s.bytes().take_while(|c| *c == b'1').count();
    bytes.len() + zeros == 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_fills_avatar() {
        let f = CallersFile::parse("[[callers]]\nid='kofi-mensah'\nhandle='@kofi'\ncrit='482 k seguidores'\nplaceholder=true\naddress='PLACEHOLDER_FAKE_1'\n", "t").unwrap();
        assert_eq!(f.callers.len(), 1);
        assert_eq!(f.callers[0].avatar, "vendor/avatars/kofi-mensah.svg");
        assert!(f.callers[0].placeholder && f.callers[0].enabled);
    }

    #[test]
    fn rejects_caller_without_id_duplicates_and_bad_addresses() {
        assert!(CallersFile::parse("[[callers]]\nhandle='@x'\n", "t").is_err());
        assert!(CallersFile::parse("[[callers]]\nid='a'\nhandle='@a'\n[[callers]]\nid='a'\nhandle='@b'\n", "t").is_err());
        assert!(CallersFile::parse("[[callers]]\nid='a'\nhandle='@a'\naddress='not-an-address'\n", "t").is_err());
    }

    #[test]
    fn solana_addresses_are_checked() {
        assert!(is_solana_address("So11111111111111111111111111111111111111112"));
        assert!(is_solana_address("5B79fMkcFeRTiwm7ehsZsFiKsC7m7n1Bgv9yLxPp9q2X"));
        assert!(!is_solana_address("5B79fMkcFeRTiwm7ehsZsFiKs"), "too short");
        assert!(!is_solana_address("0B79fMkcFeRTiwm7ehsZsFiKsC7m7n1Bgv9yLxPp9q2X"), "0 is not base58");
        assert!(!is_solana_address(""));
    }

    #[test]
    fn save_round_trips_and_keeps_the_header() {
        let c = Caller { id: "bandit".into(), handle: "bandit".into(), crit: "30 d: +129 SOL".into(), address: "5B79fMkcFeRTiwm7ehsZsFiKsC7m7n1Bgv9yLxPp9q2X".into(), source: "https://kolscan.io/leaderboard".into(), why: "a \"quoted\" reason".into(), enabled: false, avatar: "vendor/avatars/bandit.svg".into(), ..Default::default() };
        let f = CallersFile { callers: vec![c.clone()] };
        let t = f.to_toml();
        assert!(t.starts_with("# Who the buyer agent listens to") && t.contains("TUNABLE"));
        let back = CallersFile::parse(&t, "t").unwrap();
        assert_eq!(back.callers, vec![c]);
        let dir = std::env::temp_dir().join(format!("profito-callers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("callers.toml");
        f.save(&p).unwrap();
        assert_eq!(CallersFile::load(&p).unwrap().callers.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
