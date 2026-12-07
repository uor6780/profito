# Changelog

All notable changes. Format: [Keep a Changelog](https://keepachangelog.com), versions follow SemVer.

## [Unreleased]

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
