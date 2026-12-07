# Control Profito from your phone

Profito is your bot on your computer (or your server). The phone is only a **remote control**: Pause, Sell all, sell one coin and change
the risk. **Nothing goes through Profito servers** (there are none). Withdrawing money, turning on real money and showing the recovery
phrase **can only be done on the computer**, even when the phone is connected.

## At home (same Wi-Fi)

1. On the computer: the phone icon menu (top bar) > **Connect phone** > *Turn on and show the code*.
2. On the phone, open the camera and scan the code. Profito opens in the browser and says **"Connected to your computer"**.
3. Install it as an app (optional): **iPhone**, Safari > Share > *Add to Home Screen*. **Android**, Chrome > menu > *Install app*
   (or the Profito Android app: *Paste link* and paste the link the computer shows when you press *Copy*).
4. On the computer you can see the connected phones and **Disconnect** any of them instantly. *Turn off Connect phone* closes the port.

While *Connect phone* is on, the computer listens on your local network (port 8788) and only answers paired phones. If you turn it off,
it listens to nothing. The QR code is valid for 2 minutes and can be used once.

**Honest limits of a home network** (details in [SECURITY.md](../SECURITY.md)): without HTTPS, someone with access to your Wi-Fi could
*see* your balances and trades go by (they cannot send orders or pair without the code). If your Wi-Fi is shared or a guest network,
use one of the methods below. If the router changes the computer's address (DHCP), the home screen icon can no longer find it: reserve a
fixed IP for the computer in the router, or use Tailscale (below).
The computer must be on with Profito open; if it sleeps, the phone will say *"I cannot find your computer"*.

## Away from home

You need the phone to reach port 8788 of the computer **without opening it to the Internet**. Two free ways with **your own account**
(Profito adds nothing and sees nothing):

### Option A: Tailscale (recommended: private and simple)

1. Create a free account at tailscale.com and install Tailscale on the computer and on the phone (same account). It is an encrypted private
   network between your devices; nothing is published on the Internet.
2. On the computer, note its MagicDNS name (`my-mac.your-net.ts.net`) in the Tailscale app.
3. In `profito.toml`:
   ```toml
   [remote]
   enabled = true
   public_url = "http://my-mac.your-net.ts.net:8788"
   ```
   Restart Profito. Now **Connect phone** shows a QR with that address. Scan it with the phone (with Tailscale on).
4. Optional, real HTTPS with a certificate (makes the app installable without warnings and enables offline mode): turn on HTTPS in the
   Tailscale console and run `tailscale serve --bg --https=443 http://127.0.0.1:8788` (the syntax changes between versions: see
   `tailscale serve --help`). Set `public_url = "https://my-mac.your-net.ts.net"`.

Traffic is encrypted by WireGuard even when the address is `http://`. On a server (VPS) it is the same: install Tailscale on the server.

### Option B: Cloudflare Tunnel (needs a domain in your free Cloudflare account)

1. Install `cloudflared` on the computer/server and sign in with your account: `cloudflared tunnel login`.
2. `cloudflared tunnel create profito` and `cloudflared tunnel route dns profito profito.your-domain.com`.
3. `cloudflared tunnel run --url http://127.0.0.1:8788 profito`.
4. In `profito.toml`:
   ```toml
   [remote]
   enabled = true
   public_url = "https://profito.your-domain.com"
   client_ip_header = "cf-connecting-ip"     # request limits per real client, not per tunnel
   ```
5. Here the address **is public on the Internet**: anyone can see the page, but only a phone with the one-time code can pair and every
   order is signed. For an extra layer, turn on Cloudflare Access (free up to 50 users) in front of that address.
   Cloudflare sees the traffic (it is HTTPS between the phone and Cloudflare, and between Cloudflare and your tunnel): trust it only if
   that is fine for you. A quick tunnel without an account (`cloudflared tunnel --url ...`) also works for testing, but the address
   changes every time.

## Android

The APK on the [Releases](https://github.com/uor6780/profito/releases/latest) page is the same remote, as an app. It has no agents inside
(a phone sleeps and Android closes background apps: the bot would stop watching your coins): leave them on the computer or a server.
Check the download with `SHA256SUMS.txt`. Install it by allowing "install apps from this source"; it is not on Google Play.

## Later (not built)

A direct phone-to-computer connection from any network, with nobody's tunnel in between, using [iroh](https://iroh.computer) (QUIC encrypted
end to end, free public relays that cannot read the traffic). It has not been built: the iPhone browser has no iroh client and a native app
would be needed (99 USD/year from Apple). Until then, Tailscale or Cloudflare Tunnel.
