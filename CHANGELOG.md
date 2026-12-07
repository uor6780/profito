# Changelog

All notable changes. Format: [Keep a Changelog](https://keepachangelog.com), versions follow SemVer.

## [Unreleased]

## [0.2.3] - custom risk, English first
- **Custom risk:** besides the quick picks (Mild 10 % / Medium 20 % / Strong 30 %, formerly Suave / Medio / Fuerte; the old names are still read from `profito.toml`) there is **Custom**: share of your total money per buy from 1 % to 100 % (slider + number, default 20 %), and optional overrides for max coins at once, daily stop, stop loss and take profit. A quick pick fills the Custom numbers, so you start from the pick you were on. Saved to `[risk]` (`level = "custom"`, `custom_pct`, `max_coins`, `daily_stop_pct`, `stop_loss_pct`, `take_profit_pct`) with hot reload; `POST /api/risk` validates the ranges server-side (400 with a plain message). The hard limits (never more than your cash, `live.max_usd_per_buy`, price impact, daily stop) still apply to every level. Over 50 % per buy shows a warning.
- **English first:** every text of the app (UI, tray menu, phone remote, notifications, messages the daemon sends) is English by default, whatever the system language is.
- **Languages:** a tiny JSON dictionary layer (`ui/i18n/<code>.json`, no dependencies). Spanish is fully translated; adding a language is one file (copy `en.json`, translate, `node scripts/i18n.mjs` checks keys and placeholders). Picker in Advanced settings > Language (also on the welcome sheet), saved in `[ui] language` of `profito.toml` (`GET/POST /api/lang`); the number, currency and date formats follow the language file. The tray menu follows it too.
- **Notice:** "The AI can make mistakes sometimes." is always visible in the footer.
- **Cleanup:** the unused ghost mock sheets (`sheets-setup.js`, most of `sheets-app.js`, the dead sheets of `sheets.js`) are removed; the chart shows your local time zone instead of Madrid.
- `docs/REMOTO.md` is now `docs/REMOTE.md` (English).

## [0.2.2] - free stack
- **Jupiter:** moved from the retiring `lite-api.jup.ag` to the free `api.jup.ag/swap/v1` (old configs are rewritten automatically). Optional FREE key via `JUPITER_API_KEY` (`solana.jupiter_api_key_env`). Requests never carry a platform fee, referral account or Jito tip, and a quote that includes a platform fee is refused. At most ~1 request/s (0,5/s without a key), identical quotes cached for 2 s. All swap guards unchanged (tx parsing, simulation, balance deltas, tx_lock).
- **AI cost:** the AI is asked only on events (new callout; held coin moved >= `typesafe.held_move_pct`, risk signal, sell decision), never on a timer; the same coin is not asked twice inside `typesafe.min_secs_between_calls_per_coin` (the previous answer is reused). Monthly token/spend counter and `usage.monthly_cap_usd` already stop the AI at the cap. Typical cost < 1 $/month; no key = fixed rules, 0 $.
- **Data:** default = public RPC + DexScreener; optional FREE Helius key (standard WebSocket, reconnects with backoff). Setup no longer mentions paying for Helius.
- **Network fees:** default priority fee is minimal (`priority_level = "min"`, 5000 lamports max, ~0,001 $); no Jito tip.
- **UI:** costs shown honestly ("Profito: 0 $", AI = your Typesafe key, Solana network fee + pool fee); the setup mock card form is gone (no card is ever asked); add money = send USDC/SOL from an exchange first, external on-ramp second.

## [0.2.1]

### Final UX pass (12 fixes from the first-time-user test)
- **First run:** reloading or closing the setup now resumes it (wallet created -> step 3 "IA y datos"); "Configurar Profito" is in the menu while setup is pending. Until setup is done (or "Solo probar" is chosen) the page shows the empty state (0 $, no feed, no chart) and a brand-new install does not trade at all; with `--simulated` the data is labelled DEMO. Step 3 has a single "Continuar"; step 4 has "Ya he enviado el dinero" / "Más tarde" and the final screen says "Esperando tu dinero" when the wallet has no USDC.
- **Chart:** the "%" mode re-bases the series (0 % = first candle) so axis, last-price tag and legend agree; long ranges with little history use smaller candles instead of one giant one.
- **Conectar móvil:** Cancelar / × / Esc while pairing stops the pairing and, if no phone is paired, the LAN listener. A visible "Móvil activado" switch (pairing sheet, device list, Ajustes avanzados) turns it off; the title-bar button shows "Móvil activado · sin conectar". Reachable from the menu on narrow windows.
- **Paper mode:** Retirar is hidden (menu, Tu dinero, Vender todo result) and the sheet explains "Modo papel: el dinero es simulado, no hay nada que retirar".
- **Numbers:** one source for sales (the daemon rounds paid / received / net to cents, net = received - paid); toast, receipt, list and Movimientos agree; 2 decimals and comma decimals everywhere (Uso, inputs).
- **Layout:** padding/clipping fixes in Ajustes avanzados and Uso; agent status dots no longer clipped.
- **Control:** Suave | Medio | Fuerte with one line per level.
- **Paused:** repeated "No compra X · Agentes en pausa" rows collapse into one "En pausa" line (daemon + page); Uso opens without a back arrow and is no longer duplicated in Ajustes.
- **Plain Spanish:** strategy and connection sheets use everyday words; RPC / rug / holder / stop móvil / Token-2022 only inside "Avanzado" expanders.
- **Traders:** generated SVG avatars (never initials); removing asks for confirmation; toggles give feedback with "Deshacer" and update the counts.
- **Movimientos:** CSV export confirms (download or clipboard in the desktop app); the simulated deposit is the oldest row. **Registro** shows the agents' activity in Spanish (technical log under "Avanzado").
- **Mobile:** tap targets >= 44 px, footer no longer wraps.

## [0.2.0]

### M5: server, phone, Android
- **Headless / VPS:** `profito --headless` keeps the wallet in the encrypted file (Argon2id + XChaCha20-Poly1305), with the passphrase from `--passphrase-stdin`, a secret file (`PROFITO_WALLET_PASSPHRASE_FILE`) or the environment; binds to `127.0.0.1` unless `--bind` is given. New `profito healthcheck` and `profito pair`.
- **Docker:** multi-stage `Dockerfile` (distroless, non-root, volumes for config and data, healthcheck), hardened `docker-compose.yml`, CI job publishing `ghcr.io/<owner>/profito` for amd64 and arm64. Guide: `docs/VPS.md`.
- **Phone as a remote (iPhone + Android), no Profito servers:** "Conectar móvil" shows a QR (LAN address + one-time token in the URL fragment); the phone opens the same UI in a remote layout ("Conectado a tu ordenador"), installable as a PWA. The LAN listener exists only while the feature is on, serves a signed allow-list (state, pause, resume, sell, sell all, risk) and refuses withdrawals, live-mode switch and recovery phrase. Pairing with mutual proof, per-request HMAC signing with replay protection, rate limits, device list and instant revoke. Threat model in `SECURITY.md`; away-from-home guide (Tailscale / Cloudflare Tunnel) in `docs/REMOTO.md`.
- **Android:** `apps/mobile` (Tauri 2) is the remote client; CI job builds and signs the `.apk` from keystore secrets (by name only). Not built locally.
- Fixes: a sale that nets a loss no longer says "asegura +-12 %" (it says "sale con pérdida de X % neto", also in the trade sheet); the phone's pair sheet names your computer instead of "este móvil".

## [0.1.0]

### M4: desktop app, updates, setup
- Desktop app (Tauri 2) with the daemon in-process: tray (Abrir, Pausar/Reanudar, Salir), runs in the background, single instance, optional start at login, macOS overlay title bar as in the v4.0 design.
- Auto-update with the Tauri updater against GitHub Releases `latest.json`; the page only learns about it through the daemon (`/api/app`).
- CI: `ci.yml` (build, test, clippy, desktop check) and `release.yml` (macOS arm64 + x64, Windows, Linux installers, updater artifacts, SHA-256 checksums, build attestations). Android is planned for M5.
- First-run flow made real end to end: wallet, AI key (validated with a cheap call), data (free by default, optional Helius key validated before saving), add money (address, QR, external on-ramp link), "Configurando" checklist, agents start in paper mode.
- README, SECURITY, CONTRIBUTING, technical guide moved to `docs/TECHNICAL.md`.

### M3: real callouts
- On-chain tracking of curated public trader wallets, anti-rug checks, herding mitigation, hot-reloaded settings, Typesafe key and usage cap, Ajustes avanzados.

### M2: real money (opt-in)
- Local wallet (BIP39, keychain / encrypted file), Jupiter swaps with signing guard, simulation, hard limits, withdrawals, movements.

### M1: paper mode
- Daemon (axum HTTP + WebSocket), buyer and manager agents, paper broker, DexScreener market data, SQLite persistence, v4.0 UI wired to the API.
