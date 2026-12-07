# Profito: technical guide

Details of the daemon, safety limits, keys, callouts and the API. For the overview and downloads see the [README](../README.md).

## Run it

You need [Rust](https://rustup.rs) (stable). From this folder:

```sh
cargo run -p profito-server --bin profito          # builds, starts, opens http://127.0.0.1:8787
cargo run -p profito-server --bin profito -- --headless   # same, without opening the browser
cargo run -p profito-server --bin profito -- --simulated  # offline: fictional coins, no network
```

On a small machine the repo already limits builds to 2 jobs (`.cargo/config.toml`).
`cargo build --release` gives a single `target/release/profito` binary; run it from this folder so it finds `ui/`,
`profito.toml` and `callers.toml` (or pass `--ui-dir`, `--config`).

Options: `--headless` (servers: encrypted-file wallet, no browser), `--bind <ip>`, `--passphrase-stdin`, `--remote`, `--port 8787`, `--config profito.toml`, `--ui-dir ui`, `--paper` (force paper mode even if live was switched on: a safety valve). Logs: `RUST_LOG=debug`.

### Optional: the AI decision (Typesafe)

Paste your key in the app: Ajustes avanzados > Typesafe (create it at https://console.typesafe.ai/keys). It goes to
the **OS keychain** (or the encrypted `typesafe.enc` file with `PROFITO_WALLET_PASSPHRASE`), is **write-only** (the
app never shows it again) and never touches `profito.toml` or the logs. `export TYPESAFE_API_KEY=...` also works.
The same sheet has the model selector (list from `GET /v1/models`).

With a key, every buy asks Typesafe two typed questions (scam? / momentum) and the code combines the answers.
Without it, a deterministic rule decides. **Uso** shows the real month's AI spend (input tokens x 0,042 $ per million,
an estimate) and your paid-RPC calls; a **monthly cap** (Uso, or `usage.monthly_cap_usd`) pauses the AI when reached and the
fixed rule decides until next month.

## Real money (M2)

**Live mode is OFF by default and can only be turned on from the app**, never from a config file:
Menu > Ajustes avanzados > "Activar dinero real...". You need a wallet first (Welcome sheet, or menu > Tu wallet),
then a confirmation sheet titled "Dinero real - la IA puede equivocarse" where you type `DINERO REAL`. The daemon then
restarts the agents in live mode (Ajustes avanzados > "Volver a papel" goes back; sell open coins first).
`profito --paper` ignores a saved live mode.

How it works in live mode:

- The money is **the USDC in your wallet**. A buy is a Jupiter swap USDC -> coin sized by your risk level (10/20/30 %
  of the total, capped by `live.max_usd_per_buy`); a sell is coin -> USDC. SOL pays network fees only.
- Everything is signed **locally**. Jupiter (`api.jup.ag/swap/v1`, free, no key needed; no platform fee is ever requested) only quotes and builds the transaction;
  Profito never trusts it blindly (see "Safety limits").
- Balances and confirmation come from the Solana RPC (`solana.rpc_url`, default the public mainnet RPC, which is
  rate-limited: use your own for serious use; change it in Ajustes avanzados or `profito.toml`).
- Your transactions are in Movimientos (with a Solscan link) and in the SQLite history.

### Safety limits (enforced in code, before anything is signed)

- Per-buy % from the risk level, max open coins, **daily loss stop** (deposits/withdrawals do not fool it), `live.max_usd_per_buy`.
- **Max SOL out per transaction** (`live.max_sol_per_tx`, default 0.1) and a SOL reserve for fees (`live.min_sol_reserve`).
- **Slippage caps** per side (`buy/sell/exit_slippage_bps`, hard ceiling 25 %) and a max price impact (`live.max_price_impact_pct`).
- **Signing guard**: the transaction built by Jupiter is parsed before signing. Fee payer must be you, one signer only,
  only allowed programs (System, Token, ATA, Compute Budget, Jupiter v6; extra ones via `live.extra_allowed_programs`),
  no direct token transfer / approve / set-authority, no SOL moved out beyond the cap, priority fee within `live.priority_fee_max_lamports`.
- **Simulation**: the transaction is simulated on the RPC first and your wallet balances after it must match what the quote promised.
- Failed / expired transactions are re-checked against the chain (never double-spent) and sells retry with wider slippage.
- A coin whose price goes stale (`risk.stale_exit_mins`) or disappears from the data source is sold by the manager (paper: marked at the last price minus `paper.stale_exit_penalty_pct`).
- Withdrawals (Retirar) show a review step with the full address; only SOL/USDC to a valid address; a new token account costs the rent shown.

### How keys are stored

- The wallet is a standard 12-word phrase (BIP39, Solana path `m/44'/501'/0'/0'`). It is shown **once** when you create it
  and you must pass a 3-word quiz. It can be shown again only after typing `MOSTRAR FRASE` (and your password if the file store is used).
- **OS keychain** (macOS Keychain, Windows Credential Manager, Linux Secret Service) when available. Headless fallback
  (`wallet.storage = "file"`, or automatically when there is no keychain): `wallet.enc` in the data folder, encrypted
  with **Argon2id + XChaCha20-Poly1305** under a passphrase; for unattended runs set the env var named by `wallet.passphrase_env`
  (default `PROFITO_WALLET_PASSPHRASE`). Otherwise unlock it in the app.
- The seed and key are never logged, printed, written to the database or sent anywhere; memory is zeroized on drop.
  Money endpoints need an `X-Profito: 1` header and a loopback `Host`/`Origin`, so other web pages cannot call them.
- Data (trades, feed, equity, settings) is in SQLite in the OS data folder (`storage.data_dir` to move it), paper and live kept apart.
  Back up your **phrase**, not the file.
- If the RPC URL contains a key, it is never shown in the UI or logs (only the host).

### Risks, plainly

Real money can be lost in seconds: rug pulls, thin pools, slippage, MEV, a failed exit, a bug in this code or in the AI.
The limits above reduce the damage, they do not remove it. Start with an amount you can lose. M2 was verified with unit and
mock-network tests plus read-only mainnet checks; **no real funds were used to test it.** 

## Callouts (M3): real wallets, on-chain

`callouts.source = "wallets"` is the default. The buyer watches the wallets in `callers.toml` and treats a **buy of a fresh
memecoin above `callouts.min_buy_usd`** (pool younger than `max_token_age_hours`, not seen from that wallet in `dedupe_hours`)
as a positive callout. The buy is read from the parsed transaction (SOL/token balance deltas), so it is the real size paid.

- **Free public RPC (default):** wallets are polled round-robin with `getSignaturesForAddress` + `getTransaction`, paced
  (`callouts.poll_secs`, 15 s by default) with exponential backoff on 429s. It works, but expect seconds to a minute of delay.
- **Your own RPC / WebSocket** (Ajustes avanzados > RPC y WebSocket, or `solana.rpc_url` / `solana.ws_url`; a Helius `https://` URL
  derives its `wss://`): `logsSubscribe` on each wallet makes detection near instant, and polling goes to 4 s as backup.
- **gmgn feed: skipped.** gmgn.ai answers 403 behind Cloudflare bot protection, and bypassing that is out of scope. The
  source is on-chain tracking plus the curated list below.
- `callouts.source = "replay"` keeps the old simulated callers (fictional `demo_callers`, never the real handles) for offline demos.

### The curated list (`callers.toml`) -- tunable

14 public wallets taken on 2026-12-07 from the public [kolscan.io leaderboard](https://kolscan.io/leaderboard): profit > 0 on the 1d, 7d and 30d
windows, 30d profit >= 100 SOL, a normal system wallet with activity in the last 24 h. Each entry has `address`, `handle` (their public X handle,
never an inferred real name), `source`, `why` (the numbers). **Honest limits:** no wallet on that board shows a verified $100k portfolio or follower
count, so the VISION threshold is applied through consistent 30-day profit; the figures are the site's, not audited; past profit is not a promise.
Edit it in Ajustes avanzados > Wallets de traders (add, edit, switch off, remove; saved to `callers.toml`) or by hand: both hot-reload.
Open an issue to have an entry removed. Birdeye and Solscan leaderboards need API keys, so they are not used.

### Herding and diversity

If every install bought the same coin in the same block, they would front-run each other. Each install has a **random seed** (stored
in its database) that selects a **subset of callers** (`diversity.subset_pct`, min `min_callers`), adds a **random entry delay**
(`entry_delay_max_secs`) and a **size jitter** (`size_jitter_pct`, never above the risk level). All configurable; switch off with `diversity.enabled = false`.

### Anti-rug checks before every buy (free data)

`[antirug]`: mint authority and freeze authority must be revoked (`getAccountInfo` on the mint), no dangerous Token-2022 extensions,
and top-holder concentration (`getTokenLargestAccounts`; pools, bonding curves and the incinerator are excluded) under `max_top_holder_pct` /
`max_top10_pct`. Liquidity and age come from DexScreener (`risk.min_liquidity_usd`, `risk.min_age_secs`). If a check cannot be made the buy is
skipped (`fail_open = false`). These checks reduce, not remove, scam risk.

### Hot reload

Edits to `profito.toml` and `callers.toml` (by hand or from the app) apply within ~1 s with no restart: strategy, rug thresholds, anti-rug, diversity,
callouts thresholds, the caller list, advisor/model, usage cap, RPC/WS. **Needs a restart:** `server.port`, `market.source`, wallet/data storage,
`callouts.source`, and the `[live]` limits (real-money limits are deliberately not editable from the app). Ajustes avanzados > "Abrir carpeta de configuración" opens the folder.

## What it includes

| Part | What it does |
|---|---|
| `profito-core` | types, `Broker` trait (paper + live), risk limits, the `Hub` (state + event stream) |
| `profito-agents` | `Strategy` trait, buyer + manager, exit rules (take-profit, stop, trailing, timeout, rug, stale), the engine |
| `profito-typesafe` | client for `POST /v1/systemone` and `GET /v1/models` |
| `profito-solana` | market data (DexScreener + simulator), callouts (replay + on-chain wallet tracker), anti-rug token checks, Solana RPC and Jupiter clients |
| `profito-wallet` | keys: BIP39/SLIP-10, keychain / encrypted-file stores, transaction parse + signing guard + builders |
| `profito-live` | the live broker, limits, send-and-confirm, withdrawals, balance sync |
| `profito-store` | SQLite persistence (restart restores trades, feed, equity, agent state, settings) |
| `profito-config` | `profito.toml` and `callers.toml`, hot reload (`ConfigManager`), comment-preserving edits |
| `profito-api` | axum HTTP + WebSocket API and static UI |
| `profito-server` | the `profito` binary |
| `ui/` | the single-page UI (v4.0 design), a client of the daemon |
| `apps/desktop` | the desktop app (M4): Tauri 2 shell, the daemon runs in-process; tray, start at login, auto-update |
| `apps/mobile` | the Android remote client (M5): Tauri 2 mobile shell around `ui/`, no daemon inside; built in CI |

**Market data:** the free public [DexScreener API](https://docs.dexscreener.com/api/reference) (no key, ~300 requests/min).
Prices refresh every ~1.5 s for held coins; near real time, not tick by tick. If it is unreachable at start,
the daemon falls back to the simulator and says so in the feed.

**Settings** live in `profito.toml` (every key is optional; see the file for `[callouts]`, `[antirug]`, `[diversity]`, `[usage]`, `[solana]`, `[live]`, `[wallet]`, `[storage]`).

**API** (loopback only): `GET /api/state`, `GET /ws`, `POST /api/pause|resume|sell_all|sell/:id|risk`, plus (M2)
`GET /api/wallet`, `POST /api/wallet/create|confirm|import|unlock|reveal`, `GET /api/money`,
`POST /api/withdraw/prepare|confirm`, `GET /api/movements(.csv)`, `GET|POST /api/settings`, `POST /api/mode`.
Anything that moves money or reveals secrets needs the `X-Profito: 1` header.
M3 adds `GET|POST /api/callers` (toggle / upsert / remove), `GET|POST /api/strategy`, `GET /api/ai`, `POST /api/ai/key` (write-only), `POST /api/ai/model`,
`GET /api/usage`, `POST /api/usage/cap`, `GET /api/logs`, `POST /api/open_config`; `POST /api/settings` also takes `wsUrl`.

### Known limits

- Callouts depend on the listed wallets actually buying; on the free public RPC detection lags by seconds to a minute, and public RPCs may throttle. gmgn is not used (Cloudflare).
- Copying public wallets is crowded and late by nature: a tracked trader may have bought cheaper than you can, or sell first. Diversity reduces herding, it does not remove it.
- The shipped caller list is a snapshot (2026-12-07); review it from time to time.
- Live mode is single-wallet, USDC-denominated, Jupiter only; one chain operation at a time.
- Card / Apple Pay: "Comprar" opens an external on-ramp in your browser (link in `profito.toml` > `[funding]`); Profito integrates no payment widget and takes no fee.
- Keychain access is untested on Linux/Windows in CI; use the encrypted file store if the keychain fails.
- The phone remote is LAN HTTP unless you put a tunnel in front: see the threat model in [SECURITY.md](../SECURITY.md). Away from home needs Tailscale or Cloudflare Tunnel (docs/REMOTO.md); direct p2p with iroh is not built.
- The Android app is a remote control only (no local agents: Android stops background apps). It is compiled only in CI.

## Tests

```sh
cargo test
```

Covers position sizing, limits, the daily stop, exit rules (incl. stale), fee and slippage maths, the Typesafe
format, the API guard, key derivation (SLIP-10 test vector), keystores, the signing guard, database round-trips,
and the live broker end to end against a **mock RPC and mock Jupiter** with a throwaway key (no network, no funds), plus (M3) swap parsing from transaction balance deltas, the wallet tracker against a mock RPC, anti-rug checks, caller diversity, config patching/hot reload, the usage meter and cap, and the admin API. Tests never use the live network (network checks are `#[ignore]`).

## Licence and name

Code: [Apache-2.0](LICENSE). The **Profito** name and logo are reserved: see [TRADEMARKS.md](../TRADEMARKS.md).
UI bundles Geist (SIL OFL 1.1) and TradingView lightweight-charts (Apache-2.0); see `../ui/vendor/NOTICE.txt`.

## Desktop app and first-run setup (M4)

- The desktop app (`apps/desktop`) runs the same daemon in-process and shows the same UI in a native window. Closing the window keeps it
  in the tray (Abrir / Pausar-Reanudar / Salir). Settings (`profito.toml`, `callers.toml`) are copied on first run to the OS config folder
  (macOS: `~/Library/Application Support/fun.profito.app/`); data (trades, wallet) stays in the OS data folder as before.
- The page never gets Tauri IPC. Update notices, "open at login" and external links go through the daemon's loopback API:
  `GET /api/app`, `POST /api/app/update`, `POST /api/app/autostart`, `POST /api/open_url` (https only, short host allow-list).
- First-run API: `GET /api/setup`, `POST /api/setup/data` (optional Helius key, checked with one `getBlockHeight` call before it is stored),
  `POST /api/setup/open` (fixed targets: `typesafe`, `helius`, `onramp`), `POST /api/setup/finish`. The AI key uses `POST /api/ai/key`
  (checked with `GET /v1/models`). None of them can create an account or spend money.
- `[funding] onramp_url` in `profito.toml`: the external on-ramp opened by "Comprar" (`{address}` is replaced by your public address).

## Server, phone remote, Android (M5)

- **Headless:** see [VPS.md](VPS.md). Environment: `PROFITO_BIND`, `PROFITO_PORT`, `PROFITO_DATA_DIR`, `PROFITO_DEFAULTS_DIR`, `PROFITO_REMOTE`, `PROFITO_PUBLIC_URL`,
  `PROFITO_WALLET_PASSPHRASE_FILE`, `PROFITO_WALLET_PASSPHRASE`. Subcommands: `profito pair`, `profito healthcheck`.
- **Two listeners:** the desktop one (`server.port`, loopback, everything) and the phone one (`[remote] port`, default 8788, opened only while "Conectar móvil" is on).
  The phone router is separate code (`profito-api/src/remote.rs`): static UI with the PWA manifest, `POST /r/pair`, and the signed allow-list below.
- **Desktop endpoints (loopback, `X-Profito`):** `GET /api/remote` (state, devices), `POST /api/remote/enable` (`{"enabled":bool}`), `POST /api/remote/pair` (new QR: `url`, `qr`, `expiresInSecs`),
  `POST /api/remote/cancel_pair`, `POST /api/remote/revoke` (`{"id"}`). The switch and the paired devices are stored in the database (`remote.enabled`, `remote.devices`: only `SHA-256(device key)`).
- **Phone endpoints (signed with the device key):** `GET /api/health|state`, `POST /api/pause|resume|sell_all|sell/:id|risk`, `GET /ws` (signed in its URL), `GET /api/remote/me`, `POST /api/remote/disconnect`.
  Anything else under `/api/` is `403 {"code":"desktop_only"}`. Headers: `X-P-Device`, `X-P-Ts` (ms), `X-P-Nonce`, `X-P-Sig`; the answer carries `X-P-Time` so a phone with a wrong clock can correct itself.
  The protocol is documented at the top of `remote.rs` and `ui/remote.js`; `crates/profito-api/tests/remote-vectors.json` pins both implementations to the same values.
- **Settings `[remote]`:** `enabled`, `port`, `bind`, `public_url`, `pairing_secs`, `max_devices`, `computer_name`, `client_ip_header`.
- **Tests:** unit tests for signing, replay, clock skew, lockout, pairing (single use, expiry, burn), device limits; router tests for the allow-list and the desktop-only refusals;
  `node crates/profito-api/tests/remote_js.test.js` (the phone's JavaScript against Node's crypto and the shared vectors); `scripts/smoke-phone.sh` runs the real daemon and a simulated phone over the LAN address.
- **Android:** `apps/mobile` + `.github/workflows/release.yml` job `android` (`tauri android init`, `android/prepare.sh`, `tauri android build --apk`, signed with `apksigner` from keystore secrets).
