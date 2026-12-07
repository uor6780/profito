//! profito-config: `profito.toml` (settings) and `callers.toml` (who we listen to).
//! Everything has a safe default so an empty file (or no file) works.

mod callers;
mod manager;
pub use callers::{demo_callers, is_solana_address, Caller, CallersFile, CALLERS_HEADER};
pub use manager::{apply_patch, ConfigManager, Patch, RiskChoice, Val};

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {0}: {1}")]
    Io(String, String),
    #[error("invalid TOML in {0}: {1}")]
    Parse(String, String),
    #[error("invalid setting: {0}")]
    Invalid(String),
}

/// How much of the total each buy uses. Mild 10 %, Medium 20 %, Strong 30 %, or Custom (`risk.custom_pct`, 1..=100 %).
/// The old Spanish names (suave / medio / fuerte) are still read from `profito.toml` and from saved state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    #[serde(alias = "suave")]
    Mild,
    #[default]
    #[serde(alias = "medio")]
    Medium,
    #[serde(alias = "fuerte")]
    Strong,
    Custom,
}

/// The three quick picks. `Custom` is the user's own number and is not in this list.
pub const CUSTOM_PCT_MIN: f64 = 0.01;
pub const CUSTOM_PCT_MAX: f64 = 1.0;
pub const CUSTOM_PCT_DEFAULT: f64 = 0.20;
pub const MAX_COINS_LIMIT: u32 = 50;

impl RiskLevel {
    /// The quick picks, in display order.
    pub const PRESETS: [RiskLevel; 3] = [RiskLevel::Mild, RiskLevel::Medium, RiskLevel::Strong];
    pub const ALL: [RiskLevel; 4] = [RiskLevel::Mild, RiskLevel::Medium, RiskLevel::Strong, RiskLevel::Custom];
    pub fn key(self) -> &'static str {
        match self {
            RiskLevel::Mild => "mild",
            RiskLevel::Medium => "medium",
            RiskLevel::Strong => "strong",
            RiskLevel::Custom => "custom",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            RiskLevel::Mild => "Mild",
            RiskLevel::Medium => "Medium",
            RiskLevel::Strong => "Strong",
            RiskLevel::Custom => "Custom",
        }
    }
    /// English keys, plus the old Spanish ones (suave / medio / fuerte).
    pub fn from_key(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        match s.as_str() {
            "mild" | "suave" => Some(RiskLevel::Mild),
            "medium" | "medio" => Some(RiskLevel::Medium),
            "strong" | "fuerte" => Some(RiskLevel::Strong),
            "custom" => Some(RiskLevel::Custom),
            _ => None,
        }
    }
    /// Fraction of total equity per buy for a preset. `Custom` has no fixed value: use [`Config::buy_pct`].
    pub fn pct(self) -> f64 {
        match self {
            RiskLevel::Mild => 0.10,
            RiskLevel::Medium | RiskLevel::Custom => CUSTOM_PCT_DEFAULT,
            RiskLevel::Strong => 0.30,
        }
    }
    pub fn default_max_coins(self) -> u32 {
        match self {
            RiskLevel::Mild => 5,
            RiskLevel::Medium | RiskLevel::Custom => 4,
            RiskLevel::Strong => 3,
        }
    }
    /// Daily stop (fraction of start-of-day equity) when not set explicitly.
    pub fn default_daily_stop(self) -> f64 {
        match self {
            RiskLevel::Mild => 0.05,
            RiskLevel::Medium | RiskLevel::Custom => 0.10,
            RiskLevel::Strong => 0.15,
        }
    }
    /// Per-coin stop loss (price move since entry) when not set explicitly.
    pub fn default_stop_loss(self) -> f64 {
        match self {
            RiskLevel::Mild => 0.05,
            RiskLevel::Medium | RiskLevel::Custom => 0.07,
            RiskLevel::Strong => 0.10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PaperCfg {
    pub starting_cash_usd: f64,
    /// DEX/protocol fee per swap, basis points (100 = 1 %).
    pub fee_bps: f64,
    /// Base slippage per swap, basis points.
    pub slippage_bps: f64,
    /// Extra slippage = impact_factor * (order size / pool liquidity).
    pub impact_factor: f64,
    /// A coin that vanished from the data source is closed at its last price minus this fraction (we cannot know the real exit).
    pub stale_exit_penalty_pct: f64,
}
impl Default for PaperCfg {
    fn default() -> Self {
        Self { starting_cash_usd: 1000.0, fee_bps: 100.0, slippage_bps: 150.0, impact_factor: 1.0, stale_exit_penalty_pct: 0.20 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RiskCfg {
    pub level: RiskLevel,
    /// Share of your total used per buy when `level = "custom"` (0.01..=1.0). Ignored for the quick picks.
    pub custom_pct: f64,
    /// Max coins held at once. Default depends on the level.
    pub max_coins: Option<u32>,
    /// Buys stop for the day when total falls this fraction below the start of the day. Default depends on the level.
    pub daily_stop_pct: Option<f64>,
    /// Sell when the price is this fraction above the entry price.
    pub take_profit_pct: f64,
    /// Sell when the price is this fraction below the entry price. Default depends on the level.
    pub stop_loss_pct: Option<f64>,
    /// Trailing stop: once the price was `trailing_arm_pct` above entry, sell if it falls `trailing_pct` from its peak.
    pub trailing_arm_pct: f64,
    pub trailing_pct: f64,
    /// Sell a coin that went nowhere after this many seconds.
    pub max_hold_secs: u64,
    /// Never buy below this pool liquidity (USD).
    pub min_liquidity_usd: f64,
    /// Never buy a coin whose pool is younger than this (seconds): the first minute is pure sniping.
    pub min_age_secs: u64,
    /// Try to exit a coin whose price has not refreshed (or that vanished from the data source) for this many minutes.
    pub stale_exit_mins: f64,
}
impl Default for RiskCfg {
    fn default() -> Self {
        Self {
            level: RiskLevel::Medium,
            custom_pct: CUSTOM_PCT_DEFAULT,
            max_coins: None,
            daily_stop_pct: None,
            take_profit_pct: 0.12,
            stop_loss_pct: None,
            trailing_arm_pct: 0.06,
            trailing_pct: 0.04,
            max_hold_secs: 900,
            min_liquidity_usd: 15_000.0,
            min_age_secs: 60,
            stale_exit_mins: 3.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RugCfg {
    /// Sell at once if the price falls this fraction from its recent high...
    pub drop_pct: f64,
    /// ...within this many seconds.
    pub window_secs: u64,
    /// Or if pool liquidity falls this fraction from its recent high.
    pub liquidity_drop_pct: f64,
}
impl Default for RugCfg {
    fn default() -> Self {
        Self { drop_pct: 0.25, window_secs: 45, liquidity_drop_pct: 0.40 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AdvisorKind {
    /// Typesafe if TYPESAFE_API_KEY is set, otherwise the deterministic rule.
    #[default]
    Auto,
    Rules,
    Typesafe,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AgentsCfg {
    /// Open volume (USD at cost) above which a second manager appears.
    pub second_manager_threshold_usd: f64,
    /// One "watching" feed row per coin at most every this many ms.
    pub watch_row_ms: u64,
    pub advisor: AdvisorKind,
}
impl Default for AgentsCfg {
    fn default() -> Self {
        Self { second_manager_threshold_usd: 250.0, watch_row_ms: 6000, advisor: AdvisorKind::Auto }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MarketSource {
    /// Free public DexScreener API (no key). Falls back to `simulated` if unreachable.
    #[default]
    Dexscreener,
    /// Fictional coins with scripted price paths. Works offline.
    Simulated,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MarketCfg {
    pub source: MarketSource,
    pub base_url: String,
    pub poll_ms: u64,
}
impl Default for MarketCfg {
    fn default() -> Self {
        Self { source: MarketSource::Dexscreener, base_url: "https://api.dexscreener.com".into(), poll_ms: 1500 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CalloutKind {
    /// Simulated callouts (random caller + coin from the market universe), or a replay file. Offline demos only.
    Replay,
    /// On-chain tracking of the wallets in callers.toml: the real source.
    #[default]
    Wallets,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CalloutsCfg {
    pub source: CalloutKind,
    pub callers_file: String,
    pub min_interval_secs: f64,
    pub max_interval_secs: f64,
    /// Optional JSON-lines file: {"after_secs":5,"mint":"...","caller":"kofi-mensah"}
    pub replay_file: Option<String>,
    /// A wallet buy counts as a callout only if it spent at least this much (USD).
    pub min_buy_usd: f64,
    /// ...and only if the coin's pool is not older than this (hours; 0 = any age). We follow fresh memecoins.
    pub max_token_age_hours: f64,
    /// Seconds between two looks at the same wallet when polling. Default: 15 on the free public RPC, 4 with your own RPC.
    pub poll_secs: Option<f64>,
    /// The same wallet buying the same coin again within this many hours is not a new callout.
    pub dedupe_hours: f64,
}
impl Default for CalloutsCfg {
    fn default() -> Self {
        Self { source: CalloutKind::Wallets, callers_file: "callers.toml".into(), min_interval_secs: 11.0, max_interval_secs: 17.0, replay_file: None, min_buy_usd: 300.0, max_token_age_hours: 24.0, poll_secs: None, dedupe_hours: 6.0 }
    }
}

/// Free on-chain checks made before a buy (RPC `getAccountInfo` on the mint, `getTokenLargestAccounts`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AntiRugCfg {
    pub enabled: bool,
    /// Refuse a coin whose creator can still mint more supply.
    pub require_no_mint_authority: bool,
    /// Refuse a coin whose creator can freeze your tokens.
    pub require_no_freeze_authority: bool,
    /// Refuse if one real wallet (pools and program accounts excluded) holds more than this share of the supply.
    pub max_top_holder_pct: f64,
    /// ...or the 10 biggest real wallets together hold more than this share.
    pub max_top10_pct: f64,
    /// Refuse Token-2022 coins with dangerous extensions (permanent delegate, transfer hook, non-transferable...).
    pub block_risky_extensions: bool,
    /// If the checks cannot be made (RPC down): false = do not buy (safe), true = buy anyway.
    pub fail_open: bool,
}
impl Default for AntiRugCfg {
    fn default() -> Self {
        Self { enabled: true, require_no_mint_authority: true, require_no_freeze_authority: true, max_top_holder_pct: 0.25, max_top10_pct: 0.60, block_risky_extensions: true, fail_open: false }
    }
}

/// Anti-herding: every install is a little different, so thousands of bots do not all buy the same coin in the same block.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DiversityCfg {
    pub enabled: bool,
    /// Fraction of the (enabled) callers this install acts on; chosen from the random per-install seed.
    pub subset_pct: f64,
    /// ...but never fewer than this many callers.
    pub min_callers: u32,
    /// A random wait before buying, 0..this many seconds.
    pub entry_delay_max_secs: f64,
    /// Each buy is scaled by a random factor in 1 +/- this fraction.
    pub size_jitter_pct: f64,
}
impl Default for DiversityCfg {
    fn default() -> Self {
        Self { enabled: true, subset_pct: 0.7, min_callers: 5, entry_delay_max_secs: 4.0, size_jitter_pct: 0.15 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct UsageCfg {
    /// Monthly spending cap in USD (AI + paid RPC). At the cap the AI calls pause and the fixed rule decides. The app's
    /// "Uso" sheet can set it too (that choice wins). None = no cap.
    pub monthly_cap_usd: Option<f64>,
    /// Price of your RPC provider per million calls, to turn the call counter into dollars. 0 = unknown (count only).
    pub rpc_usd_per_million_calls: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TypesafeCfg {
    pub base_url: String,
    pub model: String,
    /// Name of the environment variable holding the API key. The key itself never goes in this file.
    pub api_key_env: String,
    pub timeout_secs: u64,
    /// Do not buy if the AI puts the chance of a scam above this.
    pub max_rug_prob: f64,
    /// Do not buy if the AI momentum score (0..1) is below this.
    pub min_momentum: f64,
    /// The AI is asked about the same coin at most once in this many seconds (events only; never on a timer).
    pub min_secs_between_calls_per_coin: u64,
    /// Held coins: ask the AI again only if the price moved at least this much (fraction) since the last question.
    pub held_move_pct: f64,
}
impl Default for TypesafeCfg {
    fn default() -> Self {
        Self { base_url: "https://api.typesafe.ai".into(), model: "jev-latest".into(), api_key_env: "TYPESAFE_API_KEY".into(), timeout_secs: 8, max_rug_prob: 0.35, min_momentum: 0.5, min_secs_between_calls_per_coin: 60, held_move_pct: 0.08 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ServerCfg {
    pub host: String,
    pub port: u16,
}
impl Default for ServerCfg {
    fn default() -> Self {
        Self { host: "127.0.0.1".into(), port: 8787 }
    }
}

/// Phone remote (M5). Off by default: nothing listens on the network until the user enables "Connect phone".
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RemoteCfg {
    /// Start the phone-remote listener at launch (the app's "Connect phone" switch is remembered separately).
    pub enabled: bool,
    /// Port of the remote listener (the loopback UI keeps `server.port`).
    pub port: u16,
    /// Address the remote listener binds to. `0.0.0.0` = every network interface (your LAN).
    pub bind: String,
    /// Address phones should use, if the computer's own LAN address is not it (VPS, Tailscale name, tunnel). `https://...` works.
    pub public_url: Option<String>,
    /// How long a pairing QR stays valid.
    pub pairing_secs: u64,
    /// Most phones paired at once.
    pub max_devices: usize,
    /// Name shown on the phone ("Conectado a ..."). Default: the computer's name.
    pub computer_name: Option<String>,
    /// Behind a tunnel or reverse proxy on this same machine every request comes from 127.0.0.1: name the header that carries the real
    /// client address (`cf-connecting-ip`, `x-forwarded-for`) so rate limits and lockouts are per client. Only honoured for peers on loopback.
    pub client_ip_header: Option<String>,
}
impl Default for RemoteCfg {
    fn default() -> Self {
        Self { enabled: false, port: 8788, bind: "0.0.0.0".into(), public_url: None, pairing_secs: 120, max_devices: 5, computer_name: None, client_ip_header: None }
    }
}

/// Hard ceiling for any slippage setting. Code clamps to it whatever the file says.
pub const HARD_MAX_SLIPPAGE_BPS: u32 = 2500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SolanaCfg {
    /// Solana JSON-RPC endpoint. The default is the public mainnet RPC (rate limited: use your own for serious use).
    pub rpc_url: String,
    /// Jupiter swap API base (quote + swap). The default (api.jup.ag, free) needs no key; `lite-api.jup.ag` is retired and is rewritten.
    pub jupiter_url: String,
    /// Name of the environment variable that may hold a FREE Jupiter key (developers.jup.ag): doubles the rate limit. Optional; never stored here.
    pub jupiter_api_key_env: String,
    /// Optional WebSocket endpoint (wss://...) for instant wallet tracking. Derived from `rpc_url` when you use your own RPC.
    pub ws_url: Option<String>,
}
impl Default for SolanaCfg {
    fn default() -> Self {
        Self { rpc_url: "https://api.mainnet-beta.solana.com".into(), jupiter_url: "https://api.jup.ag/swap/v1".into(), jupiter_api_key_env: "JUPITER_API_KEY".into(), ws_url: None }
    }
}

/// Limits for REAL trading. Live mode itself is switched on in the app (Ajustes avanzados), never in this file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LiveCfg {
    /// Slippage tolerated on a normal buy / sell, in basis points.
    pub buy_slippage_bps: u32,
    pub sell_slippage_bps: u32,
    /// Slippage tolerated when leaving in a hurry (rug, stale coin, "Vender todo").
    pub exit_slippage_bps: u32,
    /// A buy is refused if Jupiter reports a price impact above this fraction.
    pub max_price_impact_pct: f64,
    /// Most SOL that may leave the wallet in ONE transaction (swaps wrap SOL for fees/rent; withdrawals are separate).
    pub max_sol_per_tx: f64,
    /// Never buy if the wallet holds less SOL than this (it pays network fees and rent).
    pub min_sol_reserve: f64,
    /// Extra cap on the size of one buy in USD, on top of the % of your total from the risk level.
    pub max_usd_per_buy: f64,
    /// Priority fee: "min" (default) and "low" pay a small fixed fee of `priority_fee_max_lamports` (5000 = ~0,001 $);
    /// medium | high | veryHigh use Jupiter's dynamic level, capped at `priority_fee_max_lamports`. No Jito tip is ever added.
    pub priority_level: String,
    pub priority_fee_max_lamports: u64,
    /// Wait this long for a transaction to confirm before declaring it expired.
    pub confirm_timeout_secs: u64,
    /// A failed sell is retried this many times (fresh quote each time) before waiting for the next cycle.
    pub sell_retries: u32,
    /// Programs allowed in a swap transaction besides Jupiter, System, Token, Token-2022, ATA and ComputeBudget (base58).
    pub extra_allowed_programs: Vec<String>,
}
impl Default for LiveCfg {
    fn default() -> Self {
        Self {
            buy_slippage_bps: 300,
            sell_slippage_bps: 500,
            exit_slippage_bps: 1500,
            max_price_impact_pct: 0.08,
            max_sol_per_tx: 0.1,
            min_sol_reserve: 0.01,
            max_usd_per_buy: 500.0,
            priority_level: "min".into(),
            priority_fee_max_lamports: 5_000,
            confirm_timeout_secs: 60,
            sell_retries: 3,
            extra_allowed_programs: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WalletStorage {
    /// OS keychain if it works on this machine, otherwise the encrypted file.
    #[default]
    Auto,
    Keychain,
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct WalletCfg {
    pub storage: WalletStorage,
    /// Name of the environment variable that holds the wallet passphrase on headless machines (file storage).
    /// The passphrase itself never goes in this file.
    pub passphrase_env: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct StorageCfg {
    /// Where the database and the wallet file live. Default: the OS app-data folder (e.g. ~/Library/Application Support/Profito).
    pub data_dir: Option<String>,
}

/// "Add money": an external on-ramp opened in the browser (no embedded widget, no partner account, no KYB).
/// `{address}` is replaced by your wallet address (public). Change it to any provider you prefer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FundingCfg {
    pub onramp_url: String,
}
impl Default for FundingCfg {
    fn default() -> Self {
        Self { onramp_url: "https://global.transak.com/?cryptoCurrencyCode=USDC&network=solana&walletAddress={address}&disableWalletAddressForm=true".into() }
    }
}

/// Look and wording of the app.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UiCfg {
    /// Language code of a file in `ui/i18n/` (en, es, ...). English is the default whatever the system language is.
    pub language: String,
}
impl Default for UiCfg {
    fn default() -> Self {
        Self { language: "en".into() }
    }
}
/// True for codes like `en`, `es`, `pt-BR`: a file name in `ui/i18n/`, never a path.
pub fn is_language_code(c: &str) -> bool {
    let (a, b) = c.split_once('-').map_or((c, None), |(a, b)| (a, Some(b)));
    (2..=3).contains(&a.len()) && a.bytes().all(|x| x.is_ascii_lowercase()) && b.map_or(true, |b| (2..=8).contains(&b.len()) && b.bytes().all(|x| x.is_ascii_alphanumeric()))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Config {
    pub ui: UiCfg,
    pub paper: PaperCfg,
    pub risk: RiskCfg,
    pub rug: RugCfg,
    pub agents: AgentsCfg,
    pub market: MarketCfg,
    pub callouts: CalloutsCfg,
    pub typesafe: TypesafeCfg,
    pub server: ServerCfg,
    pub solana: SolanaCfg,
    pub live: LiveCfg,
    pub wallet: WalletCfg,
    pub storage: StorageCfg,
    pub antirug: AntiRugCfg,
    pub diversity: DiversityCfg,
    pub usage: UsageCfg,
    pub funding: FundingCfg,
    pub remote: RemoteCfg,
}

impl Config {
    pub fn parse(text: &str, origin: &str) -> Result<Self, ConfigError> {
        let c: Config = toml::from_str(text).map_err(|e| ConfigError::Parse(origin.into(), e.to_string()))?;
        c.validate()?;
        Ok(c)
    }
    /// Missing file = defaults. A present but broken file is an error (never silently ignored).
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(t) => Self::parse(&t, &path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ConfigError::Io(path.display().to_string(), e.to_string())),
        }
    }
    pub fn validate(&self) -> Result<(), ConfigError> {
        let bad = |m: &str| Err(ConfigError::Invalid(m.into()));
        if !self.funding.onramp_url.starts_with("https://") { return bad("funding.onramp_url must start with https://"); }
        if self.remote.port == 0 || self.remote.port == self.server.port { return bad("remote.port must be a free port different from server.port"); }
        if !(10..=3600).contains(&self.remote.pairing_secs) { return bad("remote.pairing_secs must be between 10 and 3600"); }
        if self.remote.max_devices == 0 || self.remote.max_devices > 20 { return bad("remote.max_devices must be between 1 and 20"); }
        if self.remote.bind.parse::<std::net::IpAddr>().is_err() { return bad("remote.bind must be an IP address such as 0.0.0.0"); }
        if let Some(u) = &self.remote.public_url { if !(u.starts_with("http://") || u.starts_with("https://")) { return bad("remote.public_url must start with http:// or https://"); } }
        if !is_language_code(&self.ui.language) { return bad("ui.language must be a language code such as en or es"); }
        let frac = |x: f64| x > 0.0 && x <= 1.0;
        if self.paper.starting_cash_usd <= 0.0 { return bad("paper.starting_cash_usd must be > 0"); }
        if !(0.0..=2000.0).contains(&self.paper.fee_bps) || !(0.0..=5000.0).contains(&self.paper.slippage_bps) { return bad("paper.fee_bps / slippage_bps out of range"); }
        if !frac(self.risk.take_profit_pct) { return bad("risk.take_profit_pct must be in (0, 1]"); }
        if let Some(s) = self.risk.stop_loss_pct { if !frac(s) { return bad("risk.stop_loss_pct must be in (0, 1]"); } }
        if let Some(s) = self.risk.daily_stop_pct { if !frac(s) { return bad("risk.daily_stop_pct must be in (0, 1]"); } }
        if self.risk.max_coins.is_some_and(|m| m == 0 || m > MAX_COINS_LIMIT) { return bad("risk.max_coins must be 1..=50"); }
        if !(CUSTOM_PCT_MIN..=CUSTOM_PCT_MAX).contains(&self.risk.custom_pct) { return bad("risk.custom_pct must be between 0.01 (1 %) and 1.0 (100 %)"); }
        if !frac(self.risk.trailing_pct) || !frac(self.risk.trailing_arm_pct) { return bad("risk.trailing_* must be in (0, 1]"); }
        if !frac(self.rug.drop_pct) || !frac(self.rug.liquidity_drop_pct) { return bad("rug.* must be in (0, 1]"); }
        if self.market.poll_ms < 250 { return bad("market.poll_ms must be >= 250 (free APIs rate-limit)"); }
        if self.callouts.min_interval_secs <= 0.0 || self.callouts.max_interval_secs < self.callouts.min_interval_secs { return bad("callouts intervals invalid"); }
        if !(0.0..=1.0).contains(&self.typesafe.max_rug_prob) || !(0.0..=1.0).contains(&self.typesafe.min_momentum) { return bad("typesafe thresholds must be in [0, 1]"); }
        if !(0.0..=0.9).contains(&self.paper.stale_exit_penalty_pct) { return bad("paper.stale_exit_penalty_pct must be in [0, 0.9]"); }
        if self.callouts.min_buy_usd < 0.0 || self.callouts.max_token_age_hours < 0.0 || self.callouts.dedupe_hours < 0.0 { return bad("callouts.min_buy_usd / max_token_age_hours / dedupe_hours must be >= 0"); }
        if self.callouts.poll_secs.is_some_and(|p| !(1.0..=600.0).contains(&p)) { return bad("callouts.poll_secs must be 1..=600"); }
        if !(0.0..=1.0).contains(&self.antirug.max_top_holder_pct) || !(0.0..=1.0).contains(&self.antirug.max_top10_pct) { return bad("antirug.max_top_* must be in [0, 1]"); }
        let d = &self.diversity;
        if !(0.05..=1.0).contains(&d.subset_pct) || !(0.0..=60.0).contains(&d.entry_delay_max_secs) || !(0.0..=0.5).contains(&d.size_jitter_pct) { return bad("diversity.* out of range (subset 0.05..1, delay 0..60 s, jitter 0..0.5)"); }
        if self.usage.monthly_cap_usd.is_some_and(|c| c < 0.0) || self.usage.rpc_usd_per_million_calls < 0.0 { return bad("usage.* must be >= 0"); }
        if self.solana.ws_url.as_ref().is_some_and(|u| !(u.starts_with("wss://") || u.starts_with("ws://127.0.0.1") || u.starts_with("ws://localhost"))) { return bad("solana.ws_url must be wss:// (or a localhost URL)"); }
        if self.risk.stale_exit_mins < 0.5 { return bad("risk.stale_exit_mins must be >= 0.5"); }
        let l = &self.live;
        for (n, v) in [("buy_slippage_bps", l.buy_slippage_bps), ("sell_slippage_bps", l.sell_slippage_bps), ("exit_slippage_bps", l.exit_slippage_bps)] {
            if v == 0 || v > HARD_MAX_SLIPPAGE_BPS { return Err(ConfigError::Invalid(format!("live.{n} must be 1..={HARD_MAX_SLIPPAGE_BPS}"))); }
        }
        if !frac(l.max_price_impact_pct) { return bad("live.max_price_impact_pct must be in (0, 1]"); }
        if !(l.max_sol_per_tx > 0.0 && l.max_sol_per_tx <= 5.0) { return bad("live.max_sol_per_tx must be in (0, 5]"); }
        if l.min_sol_reserve < 0.0 || l.max_usd_per_buy <= 0.0 { return bad("live.min_sol_reserve / max_usd_per_buy invalid"); }
        if l.priority_fee_max_lamports > 5_000_000 { return bad("live.priority_fee_max_lamports must be <= 5000000"); }
        if !["min", "low", "medium", "high", "veryHigh"].contains(&l.priority_level.as_str()) { return bad("live.priority_level must be min, low, medium, high or veryHigh"); }
        if !(5..=300).contains(&l.confirm_timeout_secs) { return bad("live.confirm_timeout_secs must be 5..=300"); }
        if !self.solana.rpc_url.starts_with("https://") && !self.solana.rpc_url.starts_with("http://127.0.0.1") && !self.solana.rpc_url.starts_with("http://localhost") { return bad("solana.rpc_url must be https (or a localhost URL)"); }
        Ok(())
    }
    /// Fraction of your total spent on one buy: the quick pick's value, or `risk.custom_pct` for Custom.
    pub fn buy_pct(&self, level: RiskLevel) -> f64 {
        if level == RiskLevel::Custom { self.risk.custom_pct } else { level.pct() }
    }
    pub fn max_coins(&self, level: RiskLevel) -> u32 {
        self.risk.max_coins.unwrap_or_else(|| level.default_max_coins())
    }
    pub fn daily_stop(&self, level: RiskLevel) -> f64 {
        self.risk.daily_stop_pct.unwrap_or_else(|| level.default_daily_stop())
    }
    pub fn stop_loss(&self, level: RiskLevel) -> f64 {
        self.risk.stop_loss_pct.unwrap_or_else(|| level.default_stop_loss())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_remote_is_off_by_default_and_validated() {
        let d = Config::default();
        assert!(!d.remote.enabled, "nothing listens on the network unless the user asks");
        assert_eq!((d.remote.port, d.remote.pairing_secs, d.remote.max_devices), (8788, 120, 5));
        assert!(Config::parse("[remote]\nenabled = true\nport = 9000\npublic_url = \"https://p.example.com\"", "t").is_ok());
        for bad in ["[remote]\nport = 8787", "[remote]\nbind = \"not-an-ip\"", "[remote]\npairing_secs = 1", "[remote]\nmax_devices = 0", "[remote]\npublic_url = \"ftp://x\""] {
            assert!(Config::parse(bad, "t").is_err(), "{bad}");
        }
        // the shipped profito.toml still parses (the [remote] section is all comments)
        assert!(Config::parse(include_str!("../../../profito.toml"), "profito.toml").is_ok());
    }

    #[test]
    fn risk_levels_are_10_20_30() {
        assert_eq!(RiskLevel::Mild.pct(), 0.10);
        assert_eq!(RiskLevel::Medium.pct(), 0.20);
        assert_eq!(RiskLevel::Strong.pct(), 0.30);
        assert_eq!(RiskLevel::from_key("STRONG"), Some(RiskLevel::Strong));
        assert_eq!(RiskLevel::from_key("wild"), None);
    }

    #[test]
    fn custom_risk_is_read_and_validated() {
        let c = Config::parse("[risk]\nlevel='custom'\ncustom_pct=0.35\nmax_coins=8\ndaily_stop_pct=0.2\nstop_loss_pct=0.12\ntake_profit_pct=0.3\n", "t").unwrap();
        assert_eq!(c.risk.level, RiskLevel::Custom);
        assert_eq!(c.buy_pct(RiskLevel::Custom), 0.35);
        assert_eq!((c.max_coins(RiskLevel::Custom), c.daily_stop(RiskLevel::Custom), c.stop_loss(RiskLevel::Custom)), (8, 0.2, 0.12));
        // the quick picks never use custom_pct
        assert_eq!(c.buy_pct(RiskLevel::Strong), 0.30);
        // defaults of Custom = the Medium numbers, custom_pct defaults to 20 %
        let d = Config::default();
        assert_eq!(d.buy_pct(RiskLevel::Custom), 0.20);
        assert_eq!((d.max_coins(RiskLevel::Custom), d.daily_stop(RiskLevel::Custom), d.stop_loss(RiskLevel::Custom)), (4, 0.10, 0.07));
        for bad in ["[risk]\ncustom_pct=0\n", "[risk]\ncustom_pct=0.005\n", "[risk]\ncustom_pct=1.01\n", "[risk]\nmax_coins=51\n", "[risk]\nmax_coins=0\n", "[risk]\ndaily_stop_pct=1.5\n", "[risk]\nstop_loss_pct=0\n", "[risk]\ntake_profit_pct=2\n"] {
            assert!(Config::parse(bad, "t").is_err(), "{bad}");
        }
        assert!(Config::parse("[risk]\ncustom_pct=1.0\nmax_coins=50\n", "t").is_ok(), "the edges are allowed");
    }

    #[test]
    fn old_spanish_level_names_still_work() {
        for (old, new) in [("suave", RiskLevel::Mild), ("medio", RiskLevel::Medium), ("fuerte", RiskLevel::Strong)] {
            assert_eq!(Config::parse(&format!("[risk]\nlevel='{old}'\n"), "t").unwrap().risk.level, new);
            assert_eq!(RiskLevel::from_key(old), Some(new));
        }
        assert_eq!(RiskLevel::from_key("Custom"), Some(RiskLevel::Custom));
        assert_eq!(RiskLevel::Strong.key(), "strong");
    }

    #[test]
    fn a_risk_choice_writes_the_right_settings_and_preset_to_custom_round_trips() {
        let apply = |text: &str, ch: &RiskChoice| { ch.validate().unwrap(); apply_patch(text, &ch.patch()).unwrap() };
        // Custom: every number lands in the file and parses back
        let custom = RiskChoice { level: Some(RiskLevel::Custom), pct: Some(0.33), max_coins: Some(6), daily_stop_pct: Some(0.08), stop_loss_pct: Some(0.09), take_profit_pct: Some(0.25) };
        let t = apply("# keep me\n[risk]\nlevel='medium'\n", &custom);
        assert!(t.contains("# keep me"), "comments survive");
        let c = Config::parse(&t, "t").unwrap();
        assert_eq!((c.risk.level, c.buy_pct(c.risk.level), c.max_coins(c.risk.level), c.daily_stop(c.risk.level), c.stop_loss(c.risk.level), c.risk.take_profit_pct), (RiskLevel::Custom, 0.33, 6, 0.08, 0.09, 0.25));
        // back to a quick pick: the custom overrides are cleared, the pick's own numbers apply, custom_pct stays for later
        let t2 = apply(&t, &RiskChoice { level: Some(RiskLevel::Mild), ..Default::default() });
        let c = Config::parse(&t2, "t").unwrap();
        assert_eq!((c.risk.level, c.buy_pct(c.risk.level), c.max_coins(c.risk.level), c.daily_stop(c.risk.level), c.stop_loss(c.risk.level)), (RiskLevel::Mild, 0.10, 5, 0.05, 0.05));
        assert_eq!(c.risk.custom_pct, 0.33, "the custom number is remembered");
        // preset -> custom: starting from a preset's numbers and changing one of them
        let from_preset = RiskChoice { level: Some(RiskLevel::Custom), pct: Some(RiskLevel::Strong.pct()), max_coins: Some(RiskLevel::Strong.default_max_coins()), daily_stop_pct: Some(RiskLevel::Strong.default_daily_stop()), stop_loss_pct: Some(0.04), take_profit_pct: None };
        let c = Config::parse(&apply(&t2, &from_preset), "t").unwrap();
        assert_eq!((c.buy_pct(c.risk.level), c.max_coins(c.risk.level), c.daily_stop(c.risk.level), c.stop_loss(c.risk.level)), (0.30, 3, 0.15, 0.04));
        // a number left out of Custom goes back to its default
        let c = Config::parse(&apply(&t, &RiskChoice { level: Some(RiskLevel::Custom), pct: Some(0.5), ..Default::default() }), "t").unwrap();
        assert_eq!((c.buy_pct(c.risk.level), c.max_coins(c.risk.level), c.stop_loss(c.risk.level)), (0.5, 4, 0.07));
    }

    #[test]
    fn a_risk_choice_is_range_checked() {
        let ch = |f: fn(&mut RiskChoice)| { let mut c = RiskChoice { level: Some(RiskLevel::Custom), pct: Some(0.2), ..Default::default() }; f(&mut c); c.validate() };
        assert!(ch(|_| {}).is_ok());
        assert!(ch(|c| c.pct = Some(0.0)).is_err());
        assert!(ch(|c| c.pct = Some(1.5)).is_err());
        assert!(ch(|c| c.pct = Some(f64::NAN)).is_err());
        assert!(ch(|c| c.max_coins = Some(0)).is_err());
        assert!(ch(|c| c.max_coins = Some(51)).is_err());
        assert!(ch(|c| c.daily_stop_pct = Some(0.0)).is_err());
        assert!(ch(|c| c.stop_loss_pct = Some(2.0)).is_err());
        assert!(ch(|c| c.take_profit_pct = Some(-0.1)).is_err());
        assert!(ch(|c| { c.pct = Some(1.0); c.max_coins = Some(50); c.daily_stop_pct = Some(1.0) }).is_ok());
    }

    #[test]
    fn the_language_defaults_to_english_and_is_validated() {
        assert_eq!(Config::default().ui.language, "en");
        assert_eq!(Config::parse("[ui]\nlanguage='es'\n", "t").unwrap().ui.language, "es");
        assert!(Config::parse("[ui]\nlanguage='pt-BR'\n", "t").is_ok());
        for bad in ["", "EN", "english", "../x", "es/x", "e", "es-"] {
            assert!(Config::parse(&format!("[ui]\nlanguage='{bad}'\n"), "t").is_err(), "{bad}");
        }
    }

    #[test]
    fn empty_file_gives_defaults_and_validates() {
        let c = Config::parse("", "test").unwrap();
        assert_eq!(c.risk.level, RiskLevel::Medium);
        assert_eq!(c.max_coins(c.risk.level), 4);
        assert_eq!(c.daily_stop(RiskLevel::Strong), 0.15);
        assert_eq!(c.callouts.source, CalloutKind::Wallets, "real callouts are the default");
        assert!(c.antirug.enabled && c.diversity.enabled);
    }

    #[test]
    fn new_sections_are_validated() {
        assert!(Config::parse("[diversity]\nsubset_pct=0\n", "t").is_err());
        assert!(Config::parse("[antirug]\nmax_top_holder_pct=2\n", "t").is_err());
        assert!(Config::parse("[callouts]\npoll_secs=0.1\n", "t").is_err());
        assert!(Config::parse("[solana]\nws_url='http://x'\n", "t").is_err());
        let c = Config::parse("[usage]\nmonthly_cap_usd=5\nrpc_usd_per_million_calls=4.9\n[solana]\nws_url='wss://x.example/?k=1'\n", "t").unwrap();
        assert_eq!(c.usage.monthly_cap_usd, Some(5.0));
    }

    #[test]
    fn overrides_win_over_level_defaults() {
        let c = Config::parse("[risk]\nlevel='fuerte'\nmax_coins=7\ndaily_stop_pct=0.02\n", "t").unwrap();
        assert_eq!(c.risk.level, RiskLevel::Strong);
        assert_eq!(c.max_coins(RiskLevel::Strong), 7);
        assert_eq!(c.daily_stop(RiskLevel::Strong), 0.02);
    }

    #[test]
    fn rejects_bad_values_and_unknown_syntax() {
        assert!(Config::parse("[risk]\ntake_profit_pct=0\n", "t").is_err());
        assert!(Config::parse("[risk]\nmax_coins=0\n", "t").is_err());
        assert!(Config::parse("[market]\npoll_ms=10\n", "t").is_err());
        assert!(Config::parse("[risk]\nlevel='x'\n", "t").is_err());
    }

    #[test]
    fn live_limits_are_validated_and_capped() {
        assert!(Config::parse("[live]\nbuy_slippage_bps=9000\n", "t").is_err());
        assert!(Config::parse("[live]\nmax_sol_per_tx=50\n", "t").is_err());
        assert!(Config::parse("[live]\npriority_level='yolo'\n", "t").is_err());
        assert!(Config::parse("[solana]\nrpc_url='http://evil.example'\n", "t").is_err());
        let c = Config::parse("[solana]\nrpc_url='http://127.0.0.1:8899'\n[live]\nmax_sol_per_tx=0.02\n", "t").unwrap();
        assert_eq!(c.live.max_sol_per_tx, 0.02);
        assert_eq!(Config::default().live.buy_slippage_bps, 300);
    }

    #[test]
    fn missing_file_is_default() {
        assert_eq!(Config::load(Path::new("/nonexistent/profito.toml")).unwrap(), Config::default());
    }
}
