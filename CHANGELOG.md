# Changelog

All notable changes. Format: [Keep a Changelog](https://keepachangelog.com), versions follow SemVer.

## [Unreleased]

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
