<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/logo-white.svg">
    <source media="(prefers-color-scheme: light)" srcset="brand/logo-black.svg">
    <img src="brand/logo.svg" alt="Profito" height="56">
  </picture>
</p>

<p align="center"><b>A free, open-source, passive memecoin bot that runs on your own computer, with your own wallet.</b></p>

<p align="center">
  <a href="https://github.com/OWNER/profito/releases/latest"><img alt="Descargar para macOS" src="https://img.shields.io/badge/Descargar-macOS-000000?style=for-the-badge&logo=apple&logoColor=white"></a>
  <a href="https://github.com/OWNER/profito/releases/latest"><img alt="Descargar para Windows" src="https://img.shields.io/badge/Descargar-Windows-000000?style=for-the-badge&logo=windows&logoColor=white"></a>
  <a href="https://github.com/OWNER/profito/releases/latest"><img alt="Descargar para Linux" src="https://img.shields.io/badge/Descargar-Linux-000000?style=for-the-badge&logo=linux&logoColor=white"></a>
</p>

<p align="center"><img src="docs/screenshot.png" alt="Profito: the agents' live actions on the left, your total money and every won or lost trade on the right" width="900"></p>

> ## Paper mode by default. Real money is opt-in.
> Profito starts in **paper mode**: simulated money on real market data, nothing is sent on-chain. Real trading exists but stays **off**
> until you switch it on yourself and type a confirmation. Memecoins can go to zero, the AI makes mistakes, and you can lose everything
> you put in. No warranty, no financial advice. Use a dedicated wallet with money you can afford to lose.

## How it works

1. **One page.** The agents' live actions on the left; your total money and each won or lost trade on the right.
2. **Buyer** (always one): follows on-chain buys of big public trader wallets and buys right away when one is positive.
3. **Managers** (one, then a second when more coins are open): watch every coin you hold and sell on their own at a good profit, at a stop, or when it smells like a rug pull.
4. **Your machine, your keys.** The wallet is created locally (12 words, OS keychain). No Profito server, no account, no fees: you pay only your own AI and data usage, directly to those providers.
5. **Setup is one sheet flow:** wallet, optional AI key (Typesafe), data (free public RPC + DexScreener by default, Helius optional), add money (send USDC or open an external on-ramp), and the agents start.

## Install

Download the file for your system from the [latest release](https://github.com/OWNER/profito/releases/latest):
`.dmg` (macOS, Apple silicon and Intel), `.msi` / `.exe` (Windows), `.AppImage` / `.deb` (Linux). Check it against `SHA256SUMS.txt`
(see [SECURITY.md](SECURITY.md)). The app updates itself from the same release page. Closing the window keeps Profito running in the
tray (menu: Abrir, Pausar/Reanudar, Salir); "Abrir al iniciar sesión" is in Ajustes avanzados.

### macOS: "Abrir igualmente" (Open Anyway)

The macOS build is **not signed with an Apple Developer ID** (that costs 99 USD per year, and Profito has no budget and no revenue by design).
macOS Gatekeeper therefore says Profito "cannot be opened" or "could not be verified". That warning does not mean the file is bad: it means Apple
has not vetted the developer. Since macOS Sequoia, right-click > Open no longer works, so:

1. Open the `.dmg` and drag **Profito** to **Applications**.
2. Open Profito once. macOS blocks it: click **Listo / Done** (not "Move to Trash").
3. Open **Ajustes del Sistema > Privacidad y seguridad** (System Settings > Privacy & Security) and scroll to **Seguridad**.
4. Next to "Profito fue bloqueado" click **Abrir igualmente** (Open Anyway), confirm with your password or Touch ID, then **Abrir**.

You only do this once per install. Because this app can handle money, **verify the download** first: compare the SHA-256 with `SHA256SUMS.txt`
and run `gh attestation verify <file> --repo OWNER/profito` (details in [SECURITY.md](SECURITY.md)). Or build it yourself (below).
Windows shows "Windows protegió su equipo" (SmartScreen): click "Más información" > "Ejecutar de todas formas".

## Build from source

You need [Rust](https://rustup.rs) stable. On a small machine builds are limited to 2 jobs (`.cargo/config.toml`).

```sh
# the daemon + web UI in your browser (http://127.0.0.1:8787)
cargo run -p profito-server --bin profito
cargo run -p profito-server --bin profito -- --simulated      # offline demo, fictional coins

# the desktop app (needs the Tauri CLI once: cargo install tauri-cli --locked)
cd apps/desktop && cargo tauri build          # .app / .dmg, .msi, .AppImage ... in target/release/bundle
cargo test                                      # the daemon's tests (no network, no funds)
```

Linux also needs the Tauri system libraries (`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libxdo-dev`).
More in [docs/TECHNICAL.md](docs/TECHNICAL.md): safety limits, how keys are stored, callouts, the settings files and the API.

## Releases and updates (maintainers)

Pushing a tag `vX.Y.Z` runs `.github/workflows/release.yml`: installers for every platform, updater signatures and `latest.json`,
SHA-256 checksums and build attestations. The updater signing key lives **outside** the repository; only its public half is in
`apps/desktop/tauri.conf.json`, together with the one line to change for your repository (`OWNER/profito`). Secrets are referenced by name only
(`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; Apple signing is optional and off by default).

## Licence

Code: [Apache-2.0](LICENSE). The **Profito** name and logo are reserved: see [TRADEMARKS.md](TRADEMARKS.md).
The UI bundles Geist (SIL OFL 1.1) and TradingView lightweight-charts (Apache-2.0): see `ui/vendor/NOTICE.txt`.
Contributions welcome: [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities privately: [SECURITY.md](SECURITY.md).
