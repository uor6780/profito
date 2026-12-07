# Profito on a server (Hetzner or any VPS)

Run the bot 24/7 on a small Linux server instead of your computer. **You pay your own server; Profito charges nothing and has no
servers of its own.** A 2 GB machine is plenty (Hetzner's smallest cloud server costs a few euros a month; any VPS or a Raspberry Pi works).
Paper mode (simulated money) is the default here too: nothing real is touched until you switch it on yourself.

What you get: the same daemon and web page as the desktop app, headless, in a small non-root container (distroless, read-only
filesystem, no capabilities) or as a plain binary. Config and data live in two volumes.

## 1. Docker (recommended)

You need Docker with the Compose plugin on the server (`curl -fsSL https://get.docker.com | sh` on Debian/Ubuntu).

```sh
mkdir profito && cd profito
curl -fsSLO https://raw.githubusercontent.com/OWNER/profito/main/docker-compose.yml     # replace OWNER, or `git clone` the repository
mkdir -p secrets
printf '%s' 'a long passphrase only you know' > secrets/wallet_passphrase.txt
chmod 600 secrets/wallet_passphrase.txt
sed -i 's/ghcr.io\/owner/ghcr.io\/OWNER/' docker-compose.yml                              # the image of the repository you trust
docker compose up -d
docker compose logs -f              # "Profito is up", paper mode
```

* The image is `ghcr.io/OWNER/profito` (linux/amd64 and linux/arm64, built by CI from this repository). To build it yourself: `docker compose build`
  after switching `image:` for `build: .`.
* **The passphrase protects your wallet file** (`wallet.enc`, Argon2id + XChaCha20-Poly1305). A VPS has no keychain, so this is the headless
  way to keep the key. The daemon reads it from the Docker secret at start, so it can unlock the wallet unattended after a reboot.
  Anyone who gets both the file and the passphrase owns the wallet: use a dedicated wallet with money you can afford to lose.
* Both ports are published to **127.0.0.1 of the server only** (`127.0.0.1:8787:8787`). Never change that to `0.0.0.0:`: the page can move money.
  The daemon also refuses any request whose `Host` is not `127.0.0.1` / `localhost`.

### Open the page from your computer: an SSH tunnel

```sh
ssh -L 8787:127.0.0.1:8787 you@your-server        # leave it open
# then open http://127.0.0.1:8787 in your browser
```

Create the wallet there (Menu > Tu wallet), **typing the same passphrase** you put in `secrets/wallet_passphrase.txt`. From then on it unlocks by itself.
Real money is still opt-in (Ajustes avanzados > Activar dinero real, typed confirmation).

### Phone remote from a server

The phone cannot use an SSH tunnel, so the server's phone listener (port 8788) needs a safe way in: see [REMOTO.md](REMOTO.md)
(Tailscale or Cloudflare Tunnel on **your** free account). Then:

```sh
# in docker-compose.yml: PROFITO_REMOTE: "1"  and  PROFITO_PUBLIC_URL: "https://the-address-your-phone-will-open"
docker compose up -d
docker exec profito /app/profito pair          # prints a QR + link, valid for 2 minutes, single use
```

Scan it with the phone's camera. Revoke phones from the page (Conectar móvil), over the tunnel.

### Update, back up, stop

```sh
docker compose pull && docker compose up -d       # update (your volumes stay)
docker compose down                                 # stop (volumes stay; `down -v` would delete them: do not)
```

Back up **your recovery phrase** (12 words, written on paper), not the files. The database only holds trades and settings.
Settings: edit `profito.toml` in the `profito-config` volume (`docker run --rm -v profito_profito-config:/c -it alpine vi /c/profito.toml`);
most changes apply within a second or two. Wallet and RPC limits need a restart (`docker compose restart`).

## 2. Plain binary (no Docker)

```sh
cargo build --release -p profito-server --bin profito          # or take the binary from a build you trust
printf '%s' 'a long passphrase only you know' | PROFITO_DATA_DIR=/var/lib/profito ./profito --headless --passphrase-stdin --config /etc/profito/profito.toml --ui-dir ./ui
```

* `--headless` keeps the wallet in the encrypted file (no keychain on servers) and does not open a browser. It listens on `127.0.0.1:8787` only.
* The passphrase can come from `--passphrase-stdin` (one line), from a file named by `PROFITO_WALLET_PASSPHRASE_FILE`, or from the variable
  `PROFITO_WALLET_PASSPHRASE`. Prefer the file (mode 600) or a systemd credential: environment variables show up in process listings of some systems.
* A minimal systemd unit: `ExecStart=/usr/local/bin/profito --headless --config /etc/profito/profito.toml --ui-dir /usr/local/share/profito/ui`,
  `Environment=PROFITO_DATA_DIR=/var/lib/profito`, `Environment=PROFITO_WALLET_PASSPHRASE_FILE=/etc/profito/passphrase`, `User=profito`,
  `NoNewPrivileges=true`, `ProtectSystem=strict`, `ReadWritePaths=/var/lib/profito /etc/profito`, `Restart=on-failure`.

## Server hygiene (a hot wallet lives here)

* SSH by key only, no root login, a firewall that allows only SSH (`ufw default deny incoming; ufw allow OpenSSH; ufw enable`). The phone listener does **not** need a public port if you use a tunnel.
* Automatic security updates (`unattended-upgrades`). Fund the wallet with what you can lose, not more.
* Your RPC/AI keys are your own: Helius and Typesafe keys pasted in the page are stored encrypted in the data volume, never in `profito.toml`.

## Options reference

| Flag / variable | Meaning |
|---|---|
| `--headless` | no browser; wallet in the encrypted file |
| `--bind <ip>` / `PROFITO_BIND` | listen address of the main page (default `127.0.0.1`; `0.0.0.0` only inside a container whose port is published to loopback) |
| `--port` / `PROFITO_PORT` | main page port (default 8787) |
| `--passphrase-stdin`, `PROFITO_WALLET_PASSPHRASE_FILE`, `PROFITO_WALLET_PASSPHRASE` | wallet passphrase, in that order of preference |
| `PROFITO_DATA_DIR` | database and `wallet.enc` |
| `PROFITO_DEFAULTS_DIR` | folder whose `profito.toml` / `callers.toml` are copied on the first start (the image sets it) |
| `--remote`, `PROFITO_REMOTE=1`, `[remote] enabled = true` | start the phone listener (port `[remote] port`, default 8788) |
| `PROFITO_PUBLIC_URL`, `[remote] public_url` | the address phones open (tunnel / reverse proxy) |
| `profito pair` | print a pairing QR for the running daemon |
| `profito healthcheck` | exit 0 if the daemon answers (used by the container's HEALTHCHECK) |
