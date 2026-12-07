# Contributing

Thanks for helping. Profito is a Rust workspace plus a plain-HTML/JS UI (no build step).

## Setup

```sh
cargo build && cargo test           # the daemon crates (light; no network, no funds)
cargo run -p profito-server --bin profito -- --simulated     # try it offline at http://127.0.0.1:8787
cd apps/desktop && cargo tauri dev   # the desktop shell (needs: cargo install tauri-cli --locked)
```

## Ground rules

- **Never touch real money in tests.** Everything uses mocks (mock RPC, mock Jupiter, mock Typesafe/Helius) and throwaway keys. Network tests are `#[ignore]`.
- **Secrets never enter the repo, logs or API responses.** Keys are write-only; RPC URLs may contain keys, so only hosts are shown.
- Paper mode stays the default. Anything that can move funds needs the `X-Profito` header guard and a test.
- Add focused tests for core logic (strategy rules, limits, sizing, guards). `cargo clippy --all-targets -- -D warnings` must pass.
- Small, permissively licensed dependencies only (Apache-2.0 / MIT compatible; no GPL).
- UI copy is in Spanish and plain; no extra pages: setup, deposits and withdrawals are sheets.

## Trader list (`callers.toml`)

Only public on-chain wallet addresses with a public handle and the criteria that put them there. No personal data. Open an issue to have an entry removed.

## Pull requests

One topic per PR, describe what you tested, update `CHANGELOG.md`. By contributing you agree your work is licensed under Apache-2.0.
