<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/logo-white.svg">
    <source media="(prefers-color-scheme: light)" srcset="brand/logo-black.svg">
    <img src="brand/logo.svg" alt="Profito" height="56">
  </picture>
</p>

<p align="center"><b>A free, open-source, passive memecoin bot that runs on your own computer, with your own wallet.</b></p>

<p align="center">
  <a href="https://github.com/uor6780/profito/releases/latest"><img alt="Download for macOS" src="https://img.shields.io/badge/Download-macOS-000000?style=for-the-badge&logo=apple&logoColor=white"></a>
  <a href="https://github.com/uor6780/profito/releases/latest"><img alt="Download for Windows" src="https://img.shields.io/badge/Download-Windows-000000?style=for-the-badge&logo=windows&logoColor=white"></a>
  <a href="https://github.com/uor6780/profito/releases/latest"><img alt="Download for Linux" src="https://img.shields.io/badge/Download-Linux-000000?style=for-the-badge&logo=linux&logoColor=white"></a>
  <a href="https://github.com/uor6780/profito/releases/latest"><img alt="Download for Android" src="https://img.shields.io/badge/Download-Android-000000?style=for-the-badge&logo=android&logoColor=white"></a>
  <a href="docs/VPS.md"><img alt="Docker" src="https://img.shields.io/badge/Download-Docker-000000?style=for-the-badge&logo=docker&logoColor=white"></a>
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
4. **Your machine, your keys.** The wallet is created locally (12 words, OS keychain). No Profito server, no account, no fees: you pay only the third-party fees of your trades and, optionally, your own AI usage (see "What it costs").
5. **Your phone is a remote.** "Connect phone" shows a QR; the phone (iPhone or Android, no app store) can Pause, Sell all and change the risk. Money, live mode and the recovery phrase stay on the computer. No Profito server in between ([docs/REMOTE.md](docs/REMOTE.md)).
6. **Setup is one sheet flow:** wallet, optional AI key (Typesafe), data (free public RPC + DexScreener by default, Helius optional), add money (send USDC or open an external on-ramp), and the agents start.
7. **You choose the risk.** Quick picks (Mild 10 % / Medium 20 % / Strong 30 % of your total money per buy) or **Custom**: any share from 1 % to 100 %, plus optional limits for max coins, daily stop, stop loss and take profit (Control, or `[risk]` in `profito.toml`; saved with hot reload). Hard limits (cash you have, `live.max_usd_per_buy`, the daily stop) always stay on.
8. **English first, your language second.** The app starts in English whatever your system language is. Pick another one in Advanced settings > Language (Spanish is included). A language is one JSON file in `ui/i18n/`: copy `en.json`, translate the values, and run `node scripts/i18n.mjs` to check it.

## What it costs

| Item | Cost to you |
|---|---|
| Profito | **0 $**. No fee, no subscription, no account, no Profito server. Profito never holds, proxies or converts your money. |
| AI (optional) | Your own Typesafe key (console.typesafe.ai/keys). The AI is asked only on events (a new callout, a held coin that moved a lot, a risk signal, a sell decision), never on a timer: normally **< 1 $/month**. Set `usage.monthly_cap_usd` in `profito.toml` to stop it at a limit. No key = fixed rules, **0 $**. |
| Market and wallet data | **0 $**: public Solana RPC + DexScreener. Optional free Helius key for faster wallet tracking (no card). |
| Swaps | Jupiter free API (`api.jup.ag`, keyless or a free key). Profito requests **no platform fee**; the only fees are third parties': Solana network fee ~0,001 $ per transaction (minimal priority fee, no Jito tip by default) plus the pool fee (about 0,25 to 1,25 %). |
| Adding money | Sending USDC/SOL from your exchange to your wallet is free. An external card/Apple Pay on-ramp is optional and charges its own fee. |

## Install

Download the file for your system from the [latest release](https://github.com/uor6780/profito/releases/latest):
`.dmg` (macOS, Apple silicon and Intel), `.msi` / `.exe` (Windows), `.AppImage` / `.deb` (Linux), `.apk` (Android: the remote control only, no
agents inside). **iPhone:** no app, open the QR link in Safari and "Add to Home Screen" (a web app, free). **Server / VPS:**
`docker compose up -d` with the image `ghcr.io/uor6780/profito` (amd64 and arm64), see [docs/VPS.md](docs/VPS.md); you pay your own server, Profito costs nothing.
Check downloads against `SHA256SUMS.txt`
(see [SECURITY.md](SECURITY.md)). The app updates itself from the same release page. Closing the window keeps Profito running in the
tray (menu: Open, Pause/Resume, Quit); "Open at login" is in Advanced settings.

### macOS: "Open Anyway"

The macOS build is **not signed with an Apple Developer ID** (that costs 99 USD per year, and Profito has no budget and no revenue by design).
macOS Gatekeeper therefore says Profito "cannot be opened" or "could not be verified". That warning does not mean the file is bad: it means Apple
has not vetted the developer. Since macOS Sequoia, right-click > Open no longer works, so:

1. Open the `.dmg` and drag **Profito** to **Applications**.
2. Open Profito once. macOS blocks it: click **Done** (not "Move to Trash").
3. Open **System Settings > Privacy & Security**  and scroll to **Security**.
4. Next to "Profito was blocked" click **Open Anyway**, confirm with your password or Touch ID, then **Open**.

You only do this once per install. Because this app can handle money, **verify the download** first: compare the SHA-256 with `SHA256SUMS.txt`
and run `gh attestation verify <file> --repo uor6780/profito` (details in [SECURITY.md](SECURITY.md)). Or build it yourself (below).
Windows shows "Windows protected your PC" (SmartScreen): click "More info" > "Run anyway".

## Build from source

You need [Rust](https://rustup.rs) stable. On a small machine builds are limited to 2 jobs (`.cargo/config.toml`).

```sh
# the daemon + web UI in your browser (http://127.0.0.1:8787)
cargo run -p profito-server --bin profito
cargo run -p profito-server --bin profito -- --simulated      # offline demo, fictional coins

# on a server (no browser, encrypted-file wallet, listens on 127.0.0.1 only); or `docker compose up -d`
cargo run -p profito-server --bin profito -- --headless --passphrase-stdin
cargo run -p profito-server --bin profito -- pair             # QR to connect a phone (see docs/REMOTE.md)

# the desktop app (needs the Tauri CLI once: cargo install tauri-cli --locked)
cd apps/desktop && cargo tauri build          # .app / .dmg, .msi, .AppImage ... in target/release/bundle
cargo test                                      # the daemon's tests (no network, no funds)
```

Linux also needs the Tauri system libraries (`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libxdo-dev`).
More in [docs/TECHNICAL.md](docs/TECHNICAL.md): safety limits, how keys are stored, callouts, the settings files and the API.
The Android client (`apps/mobile`) and the Docker image are built only in CI (no Android SDK or Docker needed on your machine).

## Releases and updates (maintainers)

Pushing a tag `vX.Y.Z` runs `.github/workflows/release.yml`: installers for every platform, the Android `.apk`, the multi-arch Docker image
(GHCR), updater signatures and `latest.json`, SHA-256 checksums and build attestations. The updater signing key lives **outside** the repository; only its public half is in
`apps/desktop/tauri.conf.json`, together with the one line to change for your repository (`uor6780/profito`). Secrets are referenced by name only
(`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; Android: `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`; Apple signing is optional and off by default).

## Licence

Code: [Apache-2.0](LICENSE). The **Profito** name and logo are reserved: see [TRADEMARKS.md](TRADEMARKS.md).
The UI bundles Geist (SIL OFL 1.1) and TradingView lightweight-charts (Apache-2.0): see `ui/vendor/NOTICE.txt`.
Contributions welcome: [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities privately: [SECURITY.md](SECURITY.md).
