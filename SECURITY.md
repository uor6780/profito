# Security policy

Profito can sign real transactions with a hot wallet on your computer, so security reports are taken seriously.

## Report a vulnerability

Use GitHub's **private vulnerability reporting** (Security tab > "Report a vulnerability") on this repository.
Please do **not** open a public issue for anything that could lose someone money. Include the version, what you did, and what you expected.
There is no bug bounty and no company behind Profito: it is volunteer, best-effort work, but real problems get fixed and credited.

## What is in scope

- Anything that could move funds without the user's consent, expose the recovery phrase, an API key or the RPC URL (they can carry keys).
- The loopback API (`127.0.0.1`): cross-site requests, DNS rebinding, missing guards on money or secret endpoints.
- The phone remote (below): pairing, request signing, replay, rate limits, anything that lets a phone do what only the desktop may do.
- The Docker image and compose file: privilege, exposed ports, secret handling.
- The signing guard (programs, fee payer, SOL out, simulation checks) and the live-mode limits.
- The updater: signature handling and `latest.json`.

## How the app protects you (summary)

- Paper mode by default; live mode needs a wallet and a typed confirmation, and has hard limits enforced in code before anything is signed.
- The wallet seed is generated locally and stored in the OS keychain (or an Argon2id + XChaCha20-Poly1305 file). It is never logged or sent anywhere.
- The daemon listens on loopback only, checks `Host`/`Origin`, and money endpoints need a custom header no other web page can send.
- The desktop window gets no Tauri IPC from the page; updates and external links go through the same guarded loopback API with a short allow-list.
- Updates are verified with the updater public key in `apps/desktop/tauri.conf.json` before they are installed.

## Phone remote: threat model (M5)

The phone remote lets an iPhone or Android phone pause, sell and change the risk of your bot, with **no Profito server in between**.
It is **off until you switch on "Conectar móvil"**; only then does a second listener open on your network (default port 8788). It is a
different router from the desktop page: static UI, `POST /r/pair`, and a short allow-list of signed calls (`state`, `ws`, `pause`,
`resume`, `sell`, `sell_all`, `risk`). Everything else (withdraw, live-mode switch, recovery phrase, wallet, settings, API keys, opening links)
answers `403 desktop_only` even for a paired phone. This is the default and there is no switch to turn it off.

**What the application layer does** (a home network is plain HTTP, so this is done in our own protocol; code: `crates/profito-api/src/remote.rs`, `ui/remote.js`):

* *Pairing*: the QR holds `http://LAN-IP:port/#p=TOKEN`. The token is in the URL fragment, which browsers never send. The phone creates its own random
  device key `K` and sends only `SK = SHA-256(K)` with `HMAC(TOKEN, name ‖ SK)`; the computer answers with a MAC that proves it knew the token, so the phone
  also checks it is talking to the computer that showed the QR. A network observer sees neither `TOKEN` nor `K`. The token is single use, valid 2 minutes
  and burned after 5 wrong tries; at most 5 phones (configurable).
* *Every request is signed*: `proof = K xor HMAC-SHA256(SK, method ‖ path+query ‖ timestamp ‖ nonce ‖ SHA-256(body))`. The computer stores only `SK`
  (a hash of the key), recovers `K'` from the proof and checks `SHA-256(K') = SK`. Requests more than 60 s from the computer's clock and repeated nonces
  are refused (replay protection). The WebSocket is signed in its URL the same way.
* *Limits*: per-IP request cap, per-device cap, 3 sockets per device, a 1-minute lockout after 10 bad signatures from one address, 64 KB bodies.
* *Revoking* a phone (Conectar móvil > Desconectar) or switching the feature off takes effect at once, including open sockets. Phones also have an
  explicit "Desconectar este móvil". Names sent by phones are sanitised and never trusted.

**What it does NOT protect against, honestly:**

1. **No confidentiality on plain HTTP.** Anyone who can capture your Wi-Fi traffic (shared, guest or compromised network) can read what the phone sees:
   balances, coin names, trades, the feed, the computer's name. They cannot send orders or pair without the code, and no key, recovery phrase or API key is ever in
   those messages. For confidentiality use HTTPS: Tailscale (WireGuard) or a Cloudflare Tunnel ([docs/REMOTO.md](docs/REMOTO.md)).
2. **No integrity of answers.** A man-in-the-middle can show the phone false data or block it. They cannot make the computer do anything (requests are signed) and
   a captured signed request can be delayed but only used once and within 60 seconds.
3. **Whoever sees the QR in its 2 minutes can pair first** (shoulder surfing, a screen share). Pair in private; the sheet shows each connected phone so you notice.
4. **A stolen unlocked phone can control the bot** within the allow-list (pause, sell, change risk). It can never withdraw or reveal the phrase. The key sits in the
   browser's local storage of the Profito page; revoke the phone from the computer. Installed-app and browser protections of the phone apply; we add none.
5. **`SK` on the computer is not a password hash against an attacker who also captured traffic**: with the database *and* one signed request, `K` can be recovered.
   Hashing at rest only protects a leaked backup of the database on its own; an attacker with your database already has your computer.
6. **Behind a tunnel or proxy** all clients look like one address unless you set `[remote] client_ip_header`; until then one abusive visitor could lock the real phone out for a minute at a time.
   Cloudflare Tunnel makes the address public on the Internet; Tailscale does not.
7. **The Android app allows cleartext HTTP** (a LAN address cannot be listed by name in Android's network policy). It talks only to the computer you paired and
   ships no analytics. Prefer an `https://` address.
8. **Not audited.** No external security review exists. Do not put in a wallet more than you can afford to lose, remote or not.

## The headless / Docker setup

The image is distroless, runs as a non-root user with a read-only filesystem, no Linux capabilities and a memory limit. The main page binds to
`127.0.0.1` (inside the container `0.0.0.0`, published to the server's loopback only) and still refuses any `Host` that is not loopback: reach it with an SSH
tunnel. The wallet is an Argon2id + XChaCha20-Poly1305 file; its passphrase comes from a Docker secret or stdin, never from the image or the compose file.
See [docs/VPS.md](docs/VPS.md).

## Verify what you download

Every release contains `SHA256SUMS.txt` and GitHub build attestations.

```sh
shasum -a 256 Profito_0.2.0_aarch64.dmg          # compare with SHA256SUMS.txt (Windows: certutil -hashfile <file> SHA256)
gh attestation verify Profito_0.2.0_aarch64.dmg --repo uor6780/profito
```

The Android `.apk` is signed with the project's own key (the file `SHA256SUMS.txt` lists it too). The Docker image is
`ghcr.io/uor6780/profito`: pin it by digest (`@sha256:...`) if you want to be sure which build you run.

Only download from this repository's Releases page. Clones and look-alike sites with the name Profito are not ours (see TRADEMARKS.md).

## Supported versions

Only the latest release receives fixes.
