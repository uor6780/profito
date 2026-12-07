# Security policy

Profito can sign real transactions with a hot wallet on your computer, so security reports are taken seriously.

## Report a vulnerability

Use GitHub's **private vulnerability reporting** (Security tab > "Report a vulnerability") on this repository.
Please do **not** open a public issue for anything that could lose someone money. Include the version, what you did, and what you expected.
There is no bug bounty and no company behind Profito: it is volunteer, best-effort work, but real problems get fixed and credited.

## What is in scope

- Anything that could move funds without the user's consent, expose the recovery phrase, an API key or the RPC URL (they can carry keys).
- The loopback API (`127.0.0.1`): cross-site requests, DNS rebinding, missing guards on money or secret endpoints.
- The signing guard (programs, fee payer, SOL out, simulation checks) and the live-mode limits.
- The updater: signature handling and `latest.json`.

## How the app protects you (summary)

- Paper mode by default; live mode needs a wallet and a typed confirmation, and has hard limits enforced in code before anything is signed.
- The wallet seed is generated locally and stored in the OS keychain (or an Argon2id + XChaCha20-Poly1305 file). It is never logged or sent anywhere.
- The daemon listens on loopback only, checks `Host`/`Origin`, and money endpoints need a custom header no other web page can send.
- The desktop window gets no Tauri IPC from the page; updates and external links go through the same guarded loopback API with a short allow-list.
- Updates are verified with the updater public key in `apps/desktop/tauri.conf.json` before they are installed.

## Verify what you download

Every release contains `SHA256SUMS.txt` and GitHub build attestations.

```sh
shasum -a 256 Profito_0.1.0_aarch64.dmg          # compare with SHA256SUMS.txt (Windows: certutil -hashfile <file> SHA256)
gh attestation verify Profito_0.1.0_aarch64.dmg --repo OWNER/profito
```

Only download from this repository's Releases page. Clones and look-alike sites with the name Profito are not ours (see TRADEMARKS.md).

## Supported versions

Only the latest release receives fixes.
