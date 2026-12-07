//! `profito` — the daemon, as a library (the `profito` binary and the desktop app both run it in-process).
//! `profito` — the daemon. `profito --headless` runs it without opening a browser.
//! Paper mode (default): simulated fills on real market data. Live mode (M2): real swaps through Jupiter, signed
//! with your local wallet, only after you switch it on in the app (Ajustes avanzados) and confirm.

mod cli;

use anyhow::{bail, Context, Result};
use profito_agents::{Advisor, BuyerStrategy, DiversifiedSource, Diversity, Engine};
use profito_api::{Admin, LogRing, SETTING_SEED};
use profito_config::{demo_callers, CalloutKind, Config, ConfigManager, MarketSource};
use profito_core::hub::info_row;
use profito_core::{Broker, CalloutSource, Hub, MarketData, Mode, PaperExec, TokenSafety, Usage};
use profito_live::{LiveBroker, Services};
use profito_solana::callouts::{parse_replay, ReplayCalloutSource};
use profito_solana::{DexScreener, RpcTokenSafety, SimulatedMarket, WalletTracker};
use profito_store::Store;
use profito_wallet::{open_named_store, open_store, KeychainStore, Secret, WalletManager};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const HELP: &str = "profito — passive memecoin bot (paper mode by default: simulated money)

USAGE: profito [--headless] [--config profito.toml] [--port 8787] [--ui-dir app/ui] [--simulated] [--paper]
       profito pair          print a pairing QR for the phone remote (asks the running daemon on 127.0.0.1)
       profito healthcheck   exit 0 if the running daemon answers (Docker HEALTHCHECK)

  --headless        servers and Docker: no browser, wallet kept in the encrypted file (Argon2id), nothing but 127.0.0.1 unless --bind
  --bind <ip>       address for the main UI/API (default 127.0.0.1). 0.0.0.0 only inside a container whose port is published to
                    127.0.0.1 (docker compose does that); the daemon still refuses any Host that is not loopback
  --passphrase-stdin  read the wallet passphrase (one line) from standard input at start
  --remote          start the phone-remote listener now (otherwise: Ajustes / the \"Conectar móvil\" switch, or [remote] enabled = true)
  --config <file>   settings file (default ./profito.toml; missing = defaults)
  --port <n>        HTTP/WebSocket/UI port on 127.0.0.1 (default 8787)
  --ui-dir <dir>    folder with the web UI (default: ./ui, ./app/ui or next to the binary)
  --simulated       use the offline simulated market instead of DexScreener
  --paper           force paper mode even if live mode was switched on (safety valve)

Environment: TYPESAFE_API_KEY enables the AI buy decision (never logged; you can also paste the key in the app: it goes to the keychain).
Wallet passphrase for the encrypted file, first found wins: --passphrase-stdin, the file named by PROFITO_WALLET_PASSPHRASE_FILE (Docker/Compose
secrets), the variable PROFITO_WALLET_PASSPHRASE (name configurable). PROFITO_DATA_DIR moves the database and wallet. PROFITO_DEFAULTS_DIR: copied
to the config folder on first start if profito.toml / callers.toml are missing. PROFITO_BIND, PROFITO_PORT as --bind, --port; PROFITO_REMOTE=1 as --remote; PROFITO_PUBLIC_URL sets [remote] public_url. RUST_LOG=debug for more logs.";

/// Called once with the base URL when the HTTP server is listening.
pub type ReadyHook = Box<dyn FnOnce(String) + Send>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Pair,
    Healthcheck,
}

pub struct Args {
    pub headless: bool,
    pub config: PathBuf,
    pub port: Option<u16>,
    pub ui_dir: Option<PathBuf>,
    pub simulated: bool,
    pub paper: bool,
    /// `--bind` / PROFITO_BIND: the main listener's address (default 127.0.0.1).
    pub bind: Option<String>,
    pub remote: bool,
    pub passphrase_stdin: bool,
    /// `profito pair` / `profito healthcheck`: talk to the running daemon and exit.
    pub command: Option<Command>,
    /// The desktop app sets these: a hook for "the server is up" and a way to stop the daemon without Ctrl+C.
    pub on_ready: std::sync::Mutex<Option<ReadyHook>>,
    pub shutdown: Option<Arc<tokio::sync::Notify>>,
    pub bridge: Arc<profito_api::AppBridge>,
}

impl Args {
    pub fn new(config: impl Into<PathBuf>) -> Args {
        Args { headless: false, config: config.into(), port: None, ui_dir: None, simulated: false, paper: false, bind: None, remote: false, passphrase_stdin: false, command: None, on_ready: Default::default(), shutdown: None, bridge: profito_api::AppBridge::none() }
    }
}

pub fn parse_args() -> Result<Args> {
    let mut a = Args::new("profito.toml");
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--headless" => a.headless = true,
            "--simulated" => a.simulated = true,
            "--paper" => a.paper = true,
            "--remote" => a.remote = true,
            "--passphrase-stdin" => a.passphrase_stdin = true,
            "--bind" => a.bind = Some(it.next().context("--bind needs an address")?),
            "pair" if a.command.is_none() => a.command = Some(Command::Pair),
            "healthcheck" if a.command.is_none() => a.command = Some(Command::Healthcheck),
            "--config" => a.config = it.next().context("--config needs a file")?.into(),
            "--port" => a.port = Some(it.next().context("--port needs a number")?.parse().context("bad --port")?),
            "--ui-dir" => a.ui_dir = Some(it.next().context("--ui-dir needs a folder")?.into()),
            "-h" | "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("profito {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other => bail!("unknown argument {other}\n\n{HELP}"),
        }
    }
    if a.bind.is_none() {
        a.bind = std::env::var("PROFITO_BIND").ok().filter(|b| !b.trim().is_empty());
    }
    if std::env::var("PROFITO_REMOTE").is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes")) {
        a.remote = true;
    }
    if a.port.is_none() {
        a.port = std::env::var("PROFITO_PORT").ok().and_then(|p| p.trim().parse().ok());
    }
    Ok(a)
}

pub fn find_ui(explicit: Option<PathBuf>) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = explicit.into_iter().collect();
    cands.push("ui".into());
    cands.push("app/ui".into());
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().skip(1).take(5) {
            cands.push(anc.join("ui"));
            cands.push(anc.join("app/ui"));
        }
    }
    cands.into_iter().find(|p| p.join("index.html").is_file())
}

fn resolve(base_file: &Path, p: &str) -> PathBuf {
    let p = Path::new(p);
    if p.is_absolute() { p.to_path_buf() } else { base_file.parent().unwrap_or(Path::new(".")).join(p) }
}

async fn pick_market(cfg: &Config, force_sim: bool) -> (Arc<dyn MarketData>, Option<String>) {
    let sim = || -> Arc<dyn MarketData> { Arc::new(SimulatedMarket::new(profito_core::now_ms())) };
    if force_sim || cfg.market.source == MarketSource::Simulated {
        return (sim(), None);
    }
    match DexScreener::new(&cfg.market.base_url) {
        Ok(d) => match tokio::time::timeout(Duration::from_secs(12), d.discover(5)).await {
            Ok(Ok(q)) if !q.is_empty() => return (Arc::new(d), None),
            Ok(Ok(_)) => tracing::warn!("DexScreener returned no coins"),
            Ok(Err(e)) => tracing::warn!("DexScreener not reachable: {e}"),
            Err(_) => tracing::warn!("DexScreener timed out"),
        },
        Err(e) => tracing::warn!("cannot build the DexScreener client: {e}"),
    }
    (sim(), Some("Sin acceso a datos de mercado reales: usando monedas simuladas".into()))
}

/// `~/x` -> home; anything else as is.
fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None => PathBuf::from(p),
    }
}

/// Copies every log line into the in-memory ring the Logs sheet shows.
struct RingLayer(Arc<LogRing>);
struct MsgVisitor(String);
impl tracing::field::Visit for MsgVisitor {
    fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
        if f.name() == "message" {
            self.0 = format!("{v:?}");
        }
    }
}
impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for RingLayer {
    fn on_event(&self, e: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        let mut v = MsgVisitor(String::new());
        e.record(&mut v);
        let secs = profito_core::now_ms() / 1000 % 86_400;
        self.0.push(format!("{:02}:{:02}:{:02} {} {}", secs / 3600, secs % 3600 / 60, secs % 60, e.metadata().level(), v.0));
    }
}

enum End {
    Restart,
    Quit,
}

/// Logging to stderr plus the in-memory ring the Logs sheet shows. Call once, before `run`.
pub fn init_logging() -> Arc<LogRing> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    let logs = LogRing::new();
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with(tracing_subscriber::fmt::layer())
        .with(RingLayer(logs.clone()))
        .try_init();
    logs
}

/// Runs the whole daemon until it quits (Ctrl+C, `args.shutdown`, or the server ends).
pub async fn run(args: Args, logs: Arc<LogRing>) -> Result<()> {
    match args.command {
        Some(Command::Healthcheck) => return cli::healthcheck(&args).await,
        Some(Command::Pair) => return cli::pair(&args).await,
        None => {}
    }
    seed_defaults(&args.config);
    let mut cfg = Config::load(&args.config).with_context(|| format!("loading {}", args.config.display()))?;
    if let Some(p) = args.port {
        cfg.server.port = p;
    }
    if let Some(u) = std::env::var("PROFITO_PUBLIC_URL").ok().filter(|u| !u.trim().is_empty()) {
        cfg.remote.public_url = Some(u.trim().to_string());
    }
    cfg.validate().context("settings")?;
    if cfg.server.host != "127.0.0.1" && cfg.server.host != "localhost" {
        bail!("server.host must be 127.0.0.1. To reach the bot from a phone use the phone remote (Conectar móvil, docs/REMOTO.md); inside Docker use --bind 0.0.0.0 with the port published to 127.0.0.1 only (docs/VPS.md)");
    }
    if args.headless && cfg.wallet.storage == profito_config::WalletStorage::Auto {
        // a server has no keychain: keep the wallet in the encrypted file, decided up front instead of by probing
        cfg.wallet.storage = profito_config::WalletStorage::File;
    }
    if let Some(b) = args.bind.as_deref() {
        let ip: std::net::IpAddr = b.parse().with_context(|| format!("--bind {b}: not an IP address"))?;
        if !ip.is_loopback() {
            tracing::warn!("--bind {b}: the main UI/API listens beyond this machine's loopback. It still refuses any Host that is not 127.0.0.1/localhost, so publish the port to 127.0.0.1 only (see docs/VPS.md) and never to the Internet");
        }
    }
    // The live copy of profito.toml + callers.toml: edited from the app, or by hand (picked up within a second or two).
    let mgr = ConfigManager::load(&args.config, &resolve(&args.config, &cfg.callouts.callers_file)).context("loading the settings")?;
    if mgr.enabled_callers().is_empty() && cfg.callouts.source == CalloutKind::Wallets {
        tracing::warn!("no trader is enabled in callers.toml: there will be no callouts until you add or switch one on (Ajustes avanzados > Wallets de traders)");
    }

    // ── storage: database + wallet ──
    let data_dir = std::env::var("PROFITO_DATA_DIR").ok().filter(|d| !d.trim().is_empty()).map(PathBuf::from).or_else(|| cfg.storage.data_dir.as_deref().map(expand)).unwrap_or_else(profito_store::default_dir);
    let store = Arc::new(Store::open(&data_dir.join("profito.sqlite")).with_context(|| format!("opening the database in {}", data_dir.display()))?);
    let kind = match cfg.wallet.storage {
        profito_config::WalletStorage::Auto => profito_wallet::Storage::Auto,
        profito_config::WalletStorage::Keychain => profito_wallet::Storage::Keychain,
        profito_config::WalletStorage::File => profito_wallet::Storage::File,
    };
    let wallet = WalletManager::new(open_store(kind, &data_dir));
    let passphrase = Arc::new(read_passphrase(&args, &cfg));
    unlock_at_start(&wallet, &passphrase);
    let cfg_arc = Arc::new(cfg.clone());
    let svc = Services::new(cfg_arc, store.clone(), wallet).map_err(|e| anyhow::anyhow!(e))?;

    // Per-install random seed (anti-herding), the usage meter, the AI key store and the settings the app edits.
    let seed = match store.get_setting(SETTING_SEED).ok().flatten().and_then(|s| s.parse::<u64>().ok()) {
        Some(s) => s,
        None => {
            let s = Diversity::random_seed();
            let _ = store.set_setting(SETTING_SEED, &s.to_string());
            s
        }
    };
    let usage = Usage::new(store.clone());
    let ai_storage = match cfg.wallet.storage {
        profito_config::WalletStorage::Auto => profito_wallet::Storage::Auto,
        profito_config::WalletStorage::Keychain => profito_wallet::Storage::Keychain,
        profito_config::WalletStorage::File => profito_wallet::Storage::File,
    };
    let ai_key = open_named_store(ai_storage, &data_dir, KeychainStore::named("typesafe-api-key"), "typesafe.enc");
    let pass_for_admin = passphrase.clone();
    let admin = Admin::new(mgr.clone(), usage.clone(), Diversity::new(seed), logs, ai_key, Box::new(move || pass_for_admin.as_ref().as_ref().map(|s| s.expose().to_string())));
    // The phone remote: devices and the on/off switch live in the database; nothing listens until it is switched on.
    let remote = profito_api::Remote::new(Some(store.clone()), cfg.remote.clone());
    if args.remote {
        remote.force_enabled();
    }
    admin.set_bridge(args.bridge.clone());
    admin.apply_usage_settings(&svc);
    admin.rebuild_ai(&svc);

    let (market, fallback_note) = pick_market(&cfg, args.simulated).await;
    let ui = find_ui(args.ui_dir.clone());
    if ui.is_none() {
        tracing::warn!("UI folder not found (looked for ui/index.html): only the API is served. Use --ui-dir.");
    }
    let mut first = true;
    loop {
        let saved = svc.mode();
        let mode = if args.paper && saved == Mode::Live {
            tracing::warn!("--paper: ignoring the saved live mode");
            Mode::Paper
        } else {
            saved
        };
        let end = run_session(&args, &mgr, &admin, &remote, &svc, &store, market.clone(), fallback_note.clone().filter(|_| first), ui.clone(), mode, first).await?;
        first = false;
        if matches!(end, End::Quit) {
            break;
        }
        tracing::info!("restarting the engine");
    }
    Ok(())
}

/// The wallet passphrase for unattended starts, first found wins: standard input (`--passphrase-stdin`), the file named by
/// `PROFITO_WALLET_PASSPHRASE_FILE` (Docker / Compose secrets), then the environment variable. It is never logged.
fn read_passphrase(args: &Args, cfg: &Config) -> Option<Secret> {
    fn clean(s: String) -> Option<Secret> {
        let t = s.trim_end_matches(['\r', '\n']);
        (!t.is_empty()).then(|| Secret::new(t))
    }
    if args.passphrase_stdin {
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(_) => {
                if let Some(s) = clean(line) {
                    return Some(s);
                }
                tracing::warn!("--passphrase-stdin: nothing was read");
            }
            Err(e) => tracing::warn!("--passphrase-stdin: {e}"),
        }
    }
    if let Some(f) = std::env::var("PROFITO_WALLET_PASSPHRASE_FILE").ok().filter(|f| !f.trim().is_empty()) {
        match std::fs::read_to_string(&f) {
            Ok(t) => {
                if let Some(s) = clean(t) {
                    return Some(s);
                }
            }
            Err(e) => tracing::warn!("PROFITO_WALLET_PASSPHRASE_FILE ({f}): {e}"),
        }
    }
    let var = cfg.wallet.passphrase_env.clone().unwrap_or_else(|| "PROFITO_WALLET_PASSPHRASE".into());
    std::env::var(var).ok().and_then(clean)
}

/// Docker: the image carries default `profito.toml` / `callers.toml`; the first start copies them into the (empty) config volume.
fn seed_defaults(config: &Path) {
    let Some(dir) = std::env::var("PROFITO_DEFAULTS_DIR").ok().filter(|d| !d.trim().is_empty()).map(PathBuf::from) else { return };
    let Some(target) = config.parent() else { return };
    let _ = std::fs::create_dir_all(target);
    for f in ["profito.toml", "callers.toml"] {
        let (src, dst) = (dir.join(f), target.join(f));
        if src.is_file() && !dst.exists() {
            match std::fs::copy(&src, &dst) {
                Ok(_) => tracing::info!("first start: copied default {f} to {}", target.display()),
                Err(e) => tracing::warn!("could not copy default {f}: {e}"),
            }
        }
    }
}

/// Keychain wallets open by themselves; an encrypted file needs the passphrase (see `read_passphrase`, or the unlock sheet).
fn unlock_at_start(wallet: &WalletManager, passphrase: &Option<Secret>) {
    let st = wallet.status();
    if !st.exists {
        return;
    }
    let pass = if st.needs_passphrase { passphrase.as_ref().map(|s| s.expose().to_string()) } else { None };
    if st.needs_passphrase && pass.is_none() {
        tracing::info!("the wallet is encrypted: unlock it from the app (or give the passphrase with --passphrase-stdin, PROFITO_WALLET_PASSPHRASE_FILE or PROFITO_WALLET_PASSPHRASE)");
        return;
    }
    match wallet.unlock(pass.as_deref()) {
        Ok(addr) => tracing::info!("wallet unlocked ({}…{})", &addr[..4], &addr[addr.len() - 4..]),
        Err(e) => tracing::warn!("could not unlock the wallet: {e}"),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_session(args: &Args, mgr: &Arc<ConfigManager>, admin: &Arc<Admin>, remote: &Arc<profito_api::Remote>, svc: &Arc<Services>, store: &Arc<Store>, market: Arc<dyn MarketData>, fallback_note: Option<String>, ui: Option<PathBuf>, mode: Mode, first: bool) -> Result<End> {
    let mut cfg = (*mgr.cfg()).clone();
    if let Some(p) = args.port {
        cfg.server.port = p;
    }
    let cfg = &cfg;
    let advisor: Arc<dyn Advisor> = admin.advisor.clone();
    let simulated_market = market.name() != "DexScreener";
    match mode {
        Mode::Paper => tracing::info!("PAPER MODE: simulated money on market data. Nothing is sent on-chain."),
        Mode::Live => tracing::warn!("LIVE MODE: REAL MONEY. Swaps are signed with your wallet and sent to Solana."),
    }
    // Real callouts (wallets followed on-chain) unless the market itself is simulated or the user asked for the demo.
    let want_replay = cfg.callouts.source == CalloutKind::Replay || simulated_market;
    let source: Box<dyn CalloutSource> = if want_replay {
        let script = match &cfg.callouts.replay_file {
            Some(f) => {
                let text = std::fs::read_to_string(resolve(&args.config, f)).with_context(|| format!("reading replay file {f}"))?;
                Some(parse_replay(&text).map_err(|e| anyhow::anyhow!("replay file {f}: {e}"))?)
            }
            None => None,
        };
        // The demo uses invented callers: real handles must never be shown "buying" coins they did not buy.
        Box::new(ReplayCalloutSource::new(market.clone(), demo_callers(), cfg.callouts.clone(), script))
    } else {
        let (m1, m2) = (mgr.clone(), mgr.clone());
        let tracker = WalletTracker::new(svc.clone(), market.clone(), Arc::new(move || m1.enabled_callers()), Arc::new(move || m2.cfg()));
        let (m3, m4) = (mgr.clone(), mgr.clone());
        Box::new(DiversifiedSource::new(Box::new(tracker), admin.diversity.clone(), Arc::new(move || m3.cfg()), Arc::new(move || m4.enabled_callers())))
    };

    let start = if mode == Mode::Paper { cfg.paper.starting_cash_usd } else { 0.0 };
    let hub = Hub::with_mode(cfg.clone(), mode, start);
    let source_name = if want_replay { source.name().to_string() } else { "Wallets en cadena".to_string() };
    hub.restore(store.restore(mode.key()).context("reading the saved account")?);
    hub.set_meta(market.name(), &advisor.name(), &source_name);
    let restored = !hub.is_fresh() || !hub.positions().is_empty();
    match mode {
        Mode::Paper => hub.push_feed(info_row("buyer", if restored { "Reanudado" } else { "En marcha" }, "Modo papel: dinero simulado. Espero avisos de grandes traders")),
        Mode::Live => hub.push_feed(info_row("buyer", if restored { "Reanudado" } else { "En marcha" }, "Dinero real: compro con los USDC de tu wallet. La IA puede equivocarse")),
    };
    if first {
        hub.push_feed(info_row("m1", "Cuidaré tus monedas", "Vigilo cada moneda abierta y vendo con ganancia, con freno o ante una estafa"));
    }
    if let Some(n) = fallback_note {
        hub.push_feed(info_row("buyer", "Datos simulados", n));
    }
    if want_replay {
        let why = if simulated_market { "Datos simulados: los avisos son de personajes ficticios" } else { "Avisos simulados de personajes ficticios (callouts.source = \"replay\")" };
        hub.push_feed(info_row("buyer", "Avisos de demostración", why));
    } else {
        let n = mgr.enabled_callers().len();
        let how = if svc.ws_url().is_some() { "en directo (WebSocket)" } else { "cada pocos segundos (RPC público: pon el tuyo en Ajustes avanzados para ir más rápido)" };
        hub.push_feed(info_row("buyer", "Siguiendo wallets", format!("{n} traders vigilados {how}. Compro cuando uno compra una moneda nueva con fuerza")));
    }

    let mut bg: Vec<tokio::task::JoinHandle<()>> = vec![];
    let broker: Arc<dyn Broker> = match mode {
        Mode::Paper => Arc::new(PaperExec(hub.broker())),
        Mode::Live => {
            if svc.wallet.active().is_none() {
                hub.push_feed(info_row("buyer", "Wallet bloqueada", "Desbloquea tu wallet para que los agentes puedan operar con dinero real"));
            }
            // Adopt the real balance before the agents start, so the first buy is sized on real money.
            let _ = tokio::time::timeout(Duration::from_secs(10), profito_live::sync::sync_once(svc, &hub)).await;
            bg.push(profito_live::sync::spawn_sync(svc.clone(), hub.clone()));
            Arc::new(LiveBroker::new(svc.clone()))
        }
    };
    bg.push(profito_store::spawn_persister(hub.clone(), store.clone()));
    // Free on-chain anti-rug checks before every buy (only meaningful for real coins).
    let mut buyer = BuyerStrategy::new(advisor).with_diversity(admin.diversity.clone());
    if !simulated_market {
        let s2 = svc.clone();
        let safety: Arc<dyn TokenSafety> = Arc::new(RpcTokenSafety::new(Arc::new(move || s2.rpc())));
        buyer = buyer.with_safety(safety);
    }
    // Hot reload + usage meter: once a second pick up new settings; every 20 s turn RPC calls into the meter.
    {
        let (hub, admin, svc, usage) = (hub.clone(), admin.clone(), svc.clone(), admin.usage.clone());
        bg.push(tokio::spawn(async move {
            let mut last_calls = svc.rpc_calls_total();
            let mut n = 0u64;
            let mut iv = tokio::time::interval(Duration::from_secs(1));
            loop {
                iv.tick().await;
                admin.tick(&hub, &svc);
                hub.set_advisor_name(&admin.advisor.name());
                n += 1;
                if n.is_multiple_of(20) {
                    let now = svc.rpc_calls_total();
                    usage.record_rpc(now.saturating_sub(last_calls));
                    last_calls = now;
                }
            }
        }));
    }
    let engine = Engine::start_with(hub.clone(), market, source, Box::new(buyer), broker);
    // A brand-new install does not trade (not even on paper) until the first-run setup is done or skipped on purpose:
    // the page shows an empty state meanwhile and `POST /api/setup/finish` resumes the agents.
    let setup_done = store.get_setting(profito_api::SETTING_SETUP_DONE).ok().flatten().as_deref() == Some("1");
    if !setup_done && !restored {
        engine.pause();
    }

    let bind_ip = args.bind.clone().unwrap_or_else(|| "127.0.0.1".into());
    let addr = if bind_ip.contains(':') { format!("[{bind_ip}]:{}", cfg.server.port) } else { format!("{bind_ip}:{}", cfg.server.port) };
    let listener = bind_with_retry(&addr).await.with_context(|| format!("cannot listen on {addr} (is another Profito running? try --port)"))?;
    let url = format!("http://127.0.0.1:{}", cfg.server.port);
    tracing::info!("Profito is up: {url}");
    if first && !args.headless && ui.is_some() {
        open_browser(&url);
    }
    if let Some(hook) = args.on_ready.lock().unwrap_or_else(|e| e.into_inner()).take() {
        hook(url.clone());
    }
    let app = profito_api::router(engine.clone(), cfg.server.port, ui.clone(), svc.clone(), admin.clone(), remote.clone());
    // The phone listener (other port, other router: signed calls, a short allow-list). It binds only while "Conectar móvil" is on.
    let remote_task = tokio::spawn(profito_api::serve_remote(remote.clone(), profito_api::remote_router(engine.clone(), cfg.server.port, ui, svc.clone(), admin.clone(), remote.clone())));
    if remote.enabled() {
        let n = remote.devices().len();
        tracing::info!("phone remote is ON ({n} phone(s) paired). Pair another one: `profito pair`");
    }

    // Stop on Ctrl+C or when the app asks for a restart (mode switch).
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(None::<bool>); // Some(true) = quit
    {
        let svc = svc.clone();
        let external = args.shutdown.clone();
        tokio::spawn(async move {
            let ext = async {
                match external {
                    Some(n) => n.notified().await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = tokio::signal::ctrl_c() => { let _ = stop_tx.send(Some(true)); }
                _ = ext => { let _ = stop_tx.send(Some(true)); }
                _ = svc.restart.notified() => { let _ = stop_tx.send(Some(false)); }
            }
        });
    }
    let mut graceful = stop_rx.clone();
    let server = std::future::IntoFuture::into_future(profito_api::serve(listener, app).with_graceful_shutdown(async move {
        let _ = graceful.wait_for(|v| v.is_some()).await;
    }));
    tokio::pin!(server);
    let mut waiter = stop_rx.clone();
    let ended_by_server = tokio::select! {
        r = &mut server => { r?; true }
        _ = waiter.wait_for(|v| v.is_some()) => false,
    };
    let quit = if ended_by_server {
        true
    } else {
        // open WebSocket connections would keep a graceful shutdown waiting: give them a moment, then drop them
        let _ = tokio::time::timeout(Duration::from_millis(1500), &mut server).await;
        stop_rx.borrow().unwrap_or(true)
    };
    engine.shutdown();
    remote_task.abort();
    remote.mark_stopped();
    remote.new_session(); // open phone sockets belong to this engine: they reconnect to the next one
    for t in bg {
        t.abort();
    }
    profito_store::persist_now(&hub, store);
    if quit {
        tracing::info!("bye");
        Ok(End::Quit)
    } else {
        Ok(End::Restart)
    }
}

/// After a restart the old listener may need a moment to release the port.
async fn bind_with_retry(addr: &str) -> std::io::Result<tokio::net::TcpListener> {
    let mut last = None;
    for _ in 0..20 {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => return Ok(l),
            Err(e) => {
                last = Some(e);
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
    Err(last.expect("at least one attempt"))
}

fn open_browser(url: &str) {
    let cmd = if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(cmd).arg(url).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_defaults_copies_only_missing_files() {
        let t = std::env::temp_dir().join(format!("profito-seed-{}-{}", std::process::id(), profito_core::now_ms()));
        let (defaults, cfg) = (t.join("defaults"), t.join("config"));
        std::fs::create_dir_all(&defaults).unwrap();
        std::fs::write(defaults.join("profito.toml"), "# default").unwrap();
        std::fs::write(defaults.join("callers.toml"), "# default callers").unwrap();
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("profito.toml"), "# mine").unwrap();
        std::env::set_var("PROFITO_DEFAULTS_DIR", &defaults);
        seed_defaults(&cfg.join("profito.toml"));
        std::env::remove_var("PROFITO_DEFAULTS_DIR");
        assert_eq!(std::fs::read_to_string(cfg.join("profito.toml")).unwrap(), "# mine", "an existing file is never overwritten");
        assert_eq!(std::fs::read_to_string(cfg.join("callers.toml")).unwrap(), "# default callers");
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn passphrase_comes_from_a_secret_file_and_loses_its_newline() {
        let t = std::env::temp_dir().join(format!("profito-pass-{}-{}", std::process::id(), profito_core::now_ms()));
        std::fs::create_dir_all(&t).unwrap();
        let f = t.join("secret");
        std::fs::write(&f, "correct horse battery staple\n").unwrap();
        std::env::set_var("PROFITO_WALLET_PASSPHRASE_FILE", &f);
        let got = read_passphrase(&Args::new("profito.toml"), &Config::default());
        std::env::remove_var("PROFITO_WALLET_PASSPHRASE_FILE");
        assert_eq!(got.as_ref().map(|s| s.expose()), Some("correct horse battery staple"));
        assert!(!format!("{got:?}").contains("horse"), "never printable");
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn the_listener_defaults_to_loopback_and_the_phone_remote_is_off() {
        let a = Args::new("profito.toml");
        assert!(a.bind.is_none() && !a.remote && a.command.is_none(), "loopback only, phone remote off, unless asked");
    }
}
