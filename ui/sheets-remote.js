/* M5 · sheets-remote.js — "Connect phone" (desktop) and the phone's own sheets. Loaded after sheets-m3.js, before app.js.
 * Desktop: switch the phone listener on, show a one-time QR (LAN address + token in the #fragment), list paired phones, revoke.
 * Phone (PF.REMOTE): the same page in the remote layout; everything that moves money, switches live mode or shows the recovery phrase
 * is replaced by a "only on your computer" sheet (the computer refuses those calls anyway: see crates/profito-api/src/remote.rs). */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv } = PF;
const { primary, second, text, on } = PF.ui;
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const qrSvg = (qr) => { if (!qr || !qr.bits) return ""; const n = qr.size, q = 2; let r = "";
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (qr.bits[y * n + x] === "1") r += `<rect x="${x + q}" y="${y + q}" width="1.02" height="1.02"/>`;
  return `<svg class="qr" viewBox="0 0 ${n + 2 * q} ${n + 2 * q}" fill="#000" shape-rendering="crispEdges" role="img" aria-label="${tr("QR code to connect the phone")}"><rect width="100%" height="100%" fill="#fff"/>${r}</svg>`; };
const errBox = (m) => `<p class="err" id="err"${m ? "" : " hidden"}>${esc(m || "")}</p>`;
const showErr = (b, m) => { const e = $("#err", b); if (e) { e.textContent = m; e.hidden = !m; } };
const copy = (t, msg) => { try { navigator.clipboard.writeText(t).then(() => toast(msg || tr("Copied")), () => toast(tr("Could not copy"))); } catch (_) { toast(tr("Could not copy")); } };
const mmss = (s) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
const TOKEN_RE = /#p=[A-Za-z0-9_-]+/;

/* ═════════════════════════ desktop: Connect phone ═════════════════════════ */
if (!PF.REMOTE) {
  let R = null;
  const refresh = async () => { const r = await E.api("GET", "/api/remote"); if (!r.ok) return r; R = r.data; S.phoneOn = !!R.enabled; S.phone = R.devices.length ? { name: R.devices[0].name, n: R.devices.length } : null; V.phone(); return r; };
  PF.refreshPhones = refresh;
  E.on("snapshot", () => { refresh(); });
  setInterval(refresh, 20000);

  /* the listener must always be switchable off from where you see it */
  const stopListener = async (msg) => { const r = await E.api("POST", "/api/remote/enable", { enabled: false }); if (r.ok) R = r.data; S.phoneOn = false; S.phone = null; V.phone(); toast(msg || tr("Connect phone is off: this computer no longer accepts phones")); };
  const remSwitch = (label) => `<div class="list-rows"><div class="lrow"><span>${label}<small>${tr("While this is on, this computer accepts phones on your Wi-Fi")}</small></span><label class="sw"><input type="checkbox" id="remsw" checked aria-label="${tr("Accept phones")}"></label></div></div>`;
  const wireSwitch = (b) => { const x = $("#remsw", b); if (x) x.onchange = async () => { if (x.checked) return; E.api("POST", "/api/remote/cancel_pair"); await stopListener(); sheet.close(); }; };

  const intro = (d, msg) => sheet.open({ title: tr("Connect phone"), body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>${tr("Control Profito from your phone, with nobody's servers")}</h3></div>
      <p class="hint">${tr("Pause, Sell all and change the risk from iPhone or Android, while the phone and this computer are on the same Wi-Fi (away from home: see docs/REMOTO.md). Withdrawing, real money and the recovery phrase {stay} on this computer.", { stay: `<b>${tr("stay only")}</b>` })}</p>
      <p class="hint hint--sm">${tr("When on, this computer accepts connections from your local network on port {port}. Only a phone paired with a one-time code gets in; a home network connection is not encrypted (more in SECURITY.md).", { port: d.port })}</p>${errBox(trs(msg || d.error))}`,
    foot: primary("on", tr("Turn on and show the code")), mount: (b) => on(b, "on", async () => {
      const go = $("#on", b); go.disabled = true; const r = await E.api("POST", "/api/remote/enable", { enabled: true });
      if (!r.ok) { go.disabled = false; return showErr(b, r.error); }
      R = r.data; if (R.error) { go.disabled = false; return showErr(b, R.error); } qr(R); }) });

  /* the QR sheet: polls until a phone shows up */
  const qr = async (d) => {
    const r = await E.api("POST", "/api/remote/pair"); if (!r.ok) return sheet.open({ title: tr("Connect phone"), body: `<p class="hint">${esc(trs(r.error))}</p>`, foot: second("ok", tr("Close")), mount: (b) => on(b, "ok", sheet.close) });
    const q = r.data, tag = "pair-" + Date.now(), before = d.devices.length; let left = q.expiresInSecs;
    sheet.open({ tag, title: tr("Connect phone"), back: d.devices.length ? () => F.pair() : undefined,
      onclose: () => { E.api("POST", "/api/remote/cancel_pair"); if (!before) stopListener(); },        /* Cancel, × or Esc while pairing: stop the pairing, and the listener if no phone is paired */
      body: `${qrSvg(q.qr)}<p class="hint pair__t">${tr("Open the phone camera and scan the code")}</p>
        <div class="costs">${kv(tr("Connection"), d.viaPublicUrl ? tr("through your address") : tr("direct, on your Wi-Fi"))}${kv(tr("Expires in"), `<span id="left">${mmss(left)}</span>`)}</div>
        <div class="addr"><span id="lnk">${esc(q.url.replace(TOKEN_RE, ""))}</span><button class="btn btn--secondary btn--sm" id="cp">${tr("Copy")}</button></div>
        <p class="hint hint--sm">${tr("The one-time code is inside the QR. \"Copy\" gives the full link.")}</p>
        ${remSwitch(tr("Phone on"))}
        <p class="hint hint--sm">${tr("On iPhone: open the link in Safari and, if you like, Share &gt; Add to Home Screen. On Android: Chrome &gt; Install app, or the Profito app for Android (Paste link).")}</p>${errBox()}`,
      foot: second("cl", tr("Cancel")), mount: (b) => {
        on(b, "cp", () => copy(q.url, tr("Link copied. It expires in a few minutes")));
        wireSwitch(b); on(b, "cl", () => sheet.close());
        const t = setInterval(async () => {
          if (sheet.tag() !== tag) return clearInterval(t);
          left -= 1; const e = $("#left", b); if (e) e.textContent = left > 0 ? mmss(left) : tr("expired");
          if (left <= 0) { clearInterval(t); E.api("POST", "/api/remote/cancel_pair"); return showErr(b, tr("The code expired. Press Cancel (the phone link turns off) and open Connect phone again.")); }
          if (left % 2 === 0) { const s = await refresh(); if (sheet.tag() === tag && s.ok && R.devices.length > before) { clearInterval(t); toast(tr("Phone connected")); devices(); } }
        }, 1000); } });
  };

  const devices = () => {
    const now = R.now || Date.now();
    const rows = R.devices.map((d) => `<div class="lrow"><span class="dev"><i class="dot"></i><b>${esc(d.name)}</b><small>${now - d.lastSeenMs < 90000 ? tr("Connected now") : tr("Seen {ago} ago", { ago: A.ago(d.lastSeenMs, now) })}</small></span><button class="link" data-rev="${esc(d.id)}">${tr("Disconnect")}</button></div>`).join("");
    sheet.open({ title: tr("Connect phone"), body: `<div class="list-rows">${rows || `<div class="lrow"><span>${tr("No phone connected")}</span></div>`}</div>
        <p class="hint hint--sm">${tr("From the phone you can Pause, Sell all and change the risk. Withdrawing, real money and the recovery phrase only from this computer ({name}).", { name: esc(R.computer) })}</p>
        <p class="hint hint--sm">${tr("Address on your network: {url}", { url: esc(R.url || tr("no network")) })}</p>${remSwitch(tr("Phone on"))}${errBox(trs(R.error))}`,
      foot: primary("more", tr("Connect another phone")),
      mount: (b) => { on(b, "more", () => qr(R)); wireSwitch(b);
        $$("[data-rev]", b).forEach((x) => x.onclick = async () => { const r = await E.api("POST", "/api/remote/revoke", { id: x.dataset.rev }); if (!r.ok) return showErr(b, r.error); R = r.data; S.phone = R.devices.length ? { name: R.devices[0].name } : null; V.phone(); toast(tr("Phone disconnected")); devices(); });
      } });
  };

  F.pair = async () => {
    const r = await refresh(); if (!r.ok) return toast(r.error);
    if (!R.enabled) return intro(R);
    if (!R.devices.length) return qr(R);
    devices();
  };
}

/* ═════════════════════════ phone: remote layout ═════════════════════════ */
if (PF.REMOTE) {
  const RM = window.PFRemote, computer = () => RM.computer() || tr("your computer");
  const desktopOnly = () => sheet.open({ title: tr("Only on your computer"), body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>${tr("This is done from {name}", { name: esc(computer()) })}</h3></div>
      <p class="hint">${tr("For safety, from the phone you can only watch your agents, pause them, sell and change the risk. Withdrawing, turning on real money and seeing the recovery phrase can only be done on the computer.")}</p>`, foot: second("ok", tr("Got it")), mount: (b) => on(b, "ok", sheet.close) });
  ["add", "addStatus", "withdraw", "wallet", "phrase", "adv", "usage", "moves", "setup", "rpc", "logs", "traders", "traderEdit", "sellWithdraw"].forEach((k) => { F[k] = desktopOnly; });
  PF.afterBoot = () => { PF.modeBanner && PF.modeBanner(); };   /* no welcome / unlock sheets on a phone: wallet and setup live on the computer */
  F.cash = F.stats;                                         /* tapping the balance shows the results instead */
  const installed = () => (window.matchMedia && matchMedia("(display-mode: standalone)").matches) || navigator.standalone;
  const inApp = !!window.__TAURI_INTERNALS__;

  /* not paired (first time, or the computer removed this phone): scan the QR on the computer, or paste its link (Android app) */
  F.remoteSetup = (msg) => sheet.open({ tag: "remote-setup", title: tr("Connect to your computer"), body: `
      <ol class="steps"><li data-s="done"><i></i><span>${tr("On your computer, open Profito")}</span></li><li data-s="done"><i></i><span>${tr("Press {btn} and scan the code with the camera", { btn: `<b>${tr("Connect phone")}</b>` })}</span></li></ol>
      <div class="field"><label class="field__label" for="lnk">${inApp ? tr("Or paste here the link the computer shows") : tr("No camera? Paste the computer's link")}</label><input class="input" id="lnk" type="url" inputmode="url" autocomplete="off" spellcheck="false" placeholder="http://192.168.1.5:8788/#p=…"></div>
      ${errBox(trs(msg))}<p class="hint hint--sm">${tr("Both must be on the same Wi-Fi network. Nothing goes through Profito servers.")}</p>
      ${inApp ? `<div class="list-rows"><div class="lrow"><span>${tr("Agents on this phone")}<small>${tr("Not included: a phone sleeps and drains its battery, so the agents would stop watching your coins. Keep them on your computer or a server.")}</small></span><span>${tr("No")}</span></div></div>` : ""}`,
    foot: primary("go", tr("Connect")), mount: (b) => on(b, "go", async () => {
      const v = $("#lnk", b).value; if (!v.trim()) return showErr(b, tr("Paste your computer's link")); const go = $("#go", b); go.disabled = true; go.textContent = tr("Connecting…");
      const r = await RM.pairFromLink(v); if (!r.ok) { go.disabled = false; go.textContent = tr("Connect"); return showErr(b, trs(r.error)); } location.reload(); }) });

  /* "Your computer" (menu): who this phone is connected to, install hint, leave */
  F.pair = () => {
    if (!RM.paired()) return F.remoteSetup();
    sheet.open({ title: tr("Your computer"), body: `<div class="list-rows"><div class="lrow"><span class="dev"><i class="dot" ${E.disconnected ? 'style="background:var(--c-text-3)"' : ""}></i><b>${esc(computer())}</b><small>${E.disconnected ? tr("I can't find it right now") : tr("Connected now")}</small></span></div></div>
      <p class="hint hint--sm">${tr("From here: Pause, Sell all, sell a coin and change the risk. Withdrawing, real money and the recovery phrase only on the computer.")}</p>
      ${!installed() && !inApp ? `<p class="hint hint--sm">${tr("To have it as an app: iPhone, Share &gt; Add to Home Screen · Android, menu &gt; Install app.")}</p>` : ""}${errBox()}`,
      foot: second("off", tr("Disconnect this phone")), mount: (b) => on(b, "off", async () => {
        const go = $("#off", b); go.disabled = true; await E.api("POST", "/api/remote/disconnect"); E.stop(); RM.forget(); F.remoteSetup(tr("This phone has been disconnected.")); }) });
  };
  RM.onRevoked(() => { if (!RM.paired()) return; E.stop(); RM.forget(); F.remoteSetup(tr("This phone is no longer connected to your computer. Scan the code again.")); });

  /* menu: only what a phone can do */
  const menu = $("#menu");
  if (menu) { $$("[data-go]", menu).forEach((b) => { if (!["help"].includes(b.dataset.go)) b.remove(); }); $$("hr", menu).forEach((h) => h.remove());
    const pc = document.createElement("button"); pc.dataset.go = "pc"; pc.setAttribute("role", "menuitem"); pc.textContent = tr("Your computer"); menu.prepend(pc); }
  /* installable app: the service worker needs HTTPS (or localhost); on a plain home network the page still works, just not offline */
  if ("serviceWorker" in navigator && window.isSecureContext) navigator.serviceWorker.register("sw.js").catch(() => {});
}
})();
