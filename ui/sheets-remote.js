/* M5 · sheets-remote.js — "Conectar móvil" (desktop) and the phone's own sheets. Loaded after sheets-m3.js, before app.js.
 * Desktop: switch the phone listener on, show a one-time QR (LAN address + token in the #fragment), list paired phones, revoke.
 * Phone (PF.REMOTE): the same page in the remote layout; everything that moves money, switches live mode or shows the recovery phrase
 * is replaced by a "solo en tu ordenador" sheet (the computer refuses those calls anyway: see crates/profito-api/src/remote.rs). */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv } = PF;
const { primary, second, text, on } = PF.ui;
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const qrSvg = (qr) => { if (!qr || !qr.bits) return ""; const n = qr.size, q = 2; let r = "";
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (qr.bits[y * n + x] === "1") r += `<rect x="${x + q}" y="${y + q}" width="1.02" height="1.02"/>`;
  return `<svg class="qr" viewBox="0 0 ${n + 2 * q} ${n + 2 * q}" fill="#000" shape-rendering="crispEdges" role="img" aria-label="Código QR para conectar el móvil"><rect width="100%" height="100%" fill="#fff"/>${r}</svg>`; };
const errBox = (m) => `<p class="err" id="err"${m ? "" : " hidden"}>${esc(m || "")}</p>`;
const showErr = (b, m) => { const e = $("#err", b); if (e) { e.textContent = m; e.hidden = !m; } };
const copy = (t, msg) => { try { navigator.clipboard.writeText(t).then(() => toast(msg || "Copiado"), () => toast("No se pudo copiar")); } catch (_) { toast("No se pudo copiar"); } };
const mmss = (s) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
const TOKEN_RE = /#p=[A-Za-z0-9_-]+/;

/* ═════════════════════════ desktop: Conectar móvil ═════════════════════════ */
if (!PF.REMOTE) {
  let R = null;
  const refresh = async () => { const r = await E.api("GET", "/api/remote"); if (!r.ok) return r; R = r.data; S.phoneOn = !!R.enabled; S.phone = R.devices.length ? { name: R.devices[0].name, n: R.devices.length } : null; V.phone(); return r; };
  PF.refreshPhones = refresh;
  E.on("snapshot", () => { refresh(); });
  setInterval(refresh, 20000);

  /* the listener must always be switchable off from where you see it */
  const stopListener = async (msg) => { const r = await E.api("POST", "/api/remote/enable", { enabled: false }); if (r.ok) R = r.data; S.phoneOn = false; S.phone = null; V.phone(); toast(msg || "Conectar móvil desactivado: este ordenador ya no acepta móviles"); };
  const remSwitch = (label) => `<div class="list-rows"><div class="lrow"><span>${label}<small>Mientras esté activado, este ordenador acepta móviles de tu Wi-Fi</small></span><label class="sw"><input type="checkbox" id="remsw" checked aria-label="Aceptar móviles"></label></div></div>`;
  const wireSwitch = (b) => { const x = $("#remsw", b); if (x) x.onchange = async () => { if (x.checked) return; E.api("POST", "/api/remote/cancel_pair"); await stopListener(); sheet.close(); }; };

  const intro = (d, msg) => sheet.open({ title: "Conectar móvil", body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>Controla Profito desde tu móvil, sin servidores de nadie</h3></div>
      <p class="hint">Pausar, Vender todo y cambiar el riesgo, desde iPhone o Android, mientras el móvil y este ordenador estén en el mismo Wi-Fi (para fuera de casa: guía en docs/REMOTO.md). Retirar dinero, el dinero real y la frase de respaldo <b>siguen siendo solo de este ordenador</b>.</p>
      <p class="hint hint--sm">Al activarlo, este ordenador acepta conexiones de tu red local en el puerto ${d.port}. Solo entra un móvil emparejado con un código de un solo uso; la conexión de una red doméstica no está cifrada (más en SECURITY.md).</p>${errBox(msg || d.error)}`,
    foot: primary("on", "Activar y mostrar el código"), mount: (b) => on(b, "on", async () => {
      const go = $("#on", b); go.disabled = true; const r = await E.api("POST", "/api/remote/enable", { enabled: true });
      if (!r.ok) { go.disabled = false; return showErr(b, r.error); }
      R = r.data; if (R.error) { go.disabled = false; return showErr(b, R.error); } qr(R); }) });

  /* the QR sheet: polls until a phone shows up */
  const qr = async (d) => {
    const r = await E.api("POST", "/api/remote/pair"); if (!r.ok) return sheet.open({ title: "Conectar móvil", body: `<p class="hint">${esc(r.error)}</p>`, foot: second("ok", "Cerrar"), mount: (b) => on(b, "ok", sheet.close) });
    const q = r.data, tag = "pair-" + Date.now(), before = d.devices.length; let left = q.expiresInSecs;
    sheet.open({ tag, title: "Conectar móvil", back: d.devices.length ? () => F.pair() : undefined,
      onclose: () => { E.api("POST", "/api/remote/cancel_pair"); if (!before) stopListener(); },        /* Cancelar, × or Esc while pairing: stop the pairing, and the listener if no phone is paired */
      body: `${qrSvg(q.qr)}<p class="hint pair__t">Abre la cámara del móvil y escanea el código</p>
        <div class="costs">${kv("Conexión", d.viaPublicUrl ? "por tu dirección" : "directa, en tu red Wi-Fi")}${kv("Caduca en", `<span id="left">${mmss(left)}</span>`)}</div>
        <div class="addr"><span id="lnk">${esc(q.url.replace(TOKEN_RE, ""))}</span><button class="btn btn--secondary btn--sm" id="cp">Copiar</button></div>
        <p class="hint hint--sm">El código de un solo uso va dentro del QR. «Copiar» da el enlace completo.</p>
        ${remSwitch("Móvil activado")}
        <p class="hint hint--sm">Con el iPhone: abre el enlace en Safari y, si quieres, Compartir &gt; Añadir a pantalla de inicio. Con Android: Chrome &gt; Instalar app, o la app de Profito para Android (Pegar enlace).</p>${errBox()}`,
      foot: second("cl", "Cancelar"), mount: (b) => {
        on(b, "cp", () => copy(q.url, "Enlace copiado. Caduca en unos minutos"));
        wireSwitch(b); on(b, "cl", () => sheet.close());
        const t = setInterval(async () => {
          if (sheet.tag() !== tag) return clearInterval(t);
          left -= 1; const e = $("#left", b); if (e) e.textContent = left > 0 ? mmss(left) : "caducado";
          if (left <= 0) { clearInterval(t); E.api("POST", "/api/remote/cancel_pair"); return showErr(b, "El código caducó. Pulsa Cancelar (se desactiva el móvil) y vuelve a abrir Conectar móvil."); }
          if (left % 2 === 0) { const s = await refresh(); if (sheet.tag() === tag && s.ok && R.devices.length > before) { clearInterval(t); toast("Móvil conectado"); devices(); } }
        }, 1000); } });
  };

  const devices = () => {
    const now = R.now || Date.now();
    const rows = R.devices.map((d) => `<div class="lrow"><span class="dev"><i class="dot"></i><b>${esc(d.name)}</b><small>${now - d.lastSeenMs < 90000 ? "Conectado ahora" : "Visto hace " + A.ago(d.lastSeenMs, now)}</small></span><button class="link" data-rev="${esc(d.id)}">Desconectar</button></div>`).join("");
    sheet.open({ title: "Conectar móvil", body: `<div class="list-rows">${rows || '<div class="lrow"><span>Ningún móvil conectado</span></div>'}</div>
        <p class="hint hint--sm">Desde el móvil puedes Pausar, Vender todo y cambiar el riesgo. Retirar, el dinero real y la frase de respaldo solo desde este ordenador (${esc(R.computer)}).</p>
        <p class="hint hint--sm">Dirección en tu red: ${esc(R.url || "sin red")}</p>${remSwitch("Móvil activado")}${errBox(R.error)}`,
      foot: primary("more", "Conectar otro móvil"),
      mount: (b) => { on(b, "more", () => qr(R)); wireSwitch(b);
        $$("[data-rev]", b).forEach((x) => x.onclick = async () => { const r = await E.api("POST", "/api/remote/revoke", { id: x.dataset.rev }); if (!r.ok) return showErr(b, r.error); R = r.data; S.phone = R.devices.length ? { name: R.devices[0].name } : null; V.phone(); toast("Móvil desconectado"); devices(); });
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
  const RM = window.PFRemote, computer = () => RM.computer() || "tu ordenador";
  const desktopOnly = () => sheet.open({ title: "Solo en tu ordenador", body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>Esto se hace desde ${esc(computer())}</h3></div>
      <p class="hint">Por seguridad, desde el móvil solo puedes ver tus agentes, pausarlos, vender y cambiar el riesgo. Retirar dinero, activar el dinero real y ver la frase de respaldo solo se pueden hacer en el ordenador.</p>`, foot: second("ok", "Entendido"), mount: (b) => on(b, "ok", sheet.close) });
  ["add", "addStatus", "withdraw", "wallet", "phrase", "adv", "usage", "moves", "setup", "rpc", "logs", "traders", "traderEdit", "sellWithdraw"].forEach((k) => { F[k] = desktopOnly; });
  PF.afterBoot = () => { PF.modeBanner && PF.modeBanner(); };   /* no welcome / unlock sheets on a phone: wallet and setup live on the computer */
  F.cash = F.stats;                                         /* tapping the balance shows the results instead */
  const installed = () => (window.matchMedia && matchMedia("(display-mode: standalone)").matches) || navigator.standalone;
  const inApp = !!window.__TAURI_INTERNALS__;

  /* not paired (first time, or the computer removed this phone): scan the QR on the computer, or paste its link (Android app) */
  F.remoteSetup = (msg) => sheet.open({ tag: "remote-setup", title: "Conecta con tu ordenador", body: `
      <ol class="steps"><li data-s="done"><i></i><span>En tu ordenador abre Profito</span></li><li data-s="done"><i></i><span>Pulsa <b>Conectar móvil</b> y escanea el código con la cámara</span></li></ol>
      <div class="field"><label class="field__label" for="lnk">${inApp ? "O pega aquí el enlace que muestra el ordenador" : "¿Sin cámara? Pega el enlace del ordenador"}</label><input class="input" id="lnk" type="url" inputmode="url" autocomplete="off" spellcheck="false" placeholder="http://192.168.1.5:8788/#p=…"></div>
      ${errBox(msg)}<p class="hint hint--sm">Los dos deben estar en la misma red Wi-Fi. Nada pasa por servidores de Profito.</p>
      ${inApp ? `<div class="list-rows"><div class="lrow"><span>Agentes en este móvil<small>No incluido: un móvil se duerme y gasta batería, los agentes dejarían de vigilar tus monedas. Déjalos en tu ordenador o en un servidor.</small></span><span>No</span></div></div>` : ""}`,
    foot: primary("go", "Conectar"), mount: (b) => on(b, "go", async () => {
      const v = $("#lnk", b).value; if (!v.trim()) return showErr(b, "Pega el enlace de tu ordenador"); const go = $("#go", b); go.disabled = true; go.textContent = "Conectando…";
      const r = await RM.pairFromLink(v); if (!r.ok) { go.disabled = false; go.textContent = "Conectar"; return showErr(b, r.error); } location.reload(); }) });

  /* "Tu ordenador" (menu): who this phone is connected to, install hint, leave */
  F.pair = () => {
    if (!RM.paired()) return F.remoteSetup();
    sheet.open({ title: "Tu ordenador", body: `<div class="list-rows"><div class="lrow"><span class="dev"><i class="dot" ${E.disconnected ? 'style="background:var(--c-text-3)"' : ""}></i><b>${esc(computer())}</b><small>${E.disconnected ? "No lo encuentro ahora mismo" : "Conectado ahora"}</small></span></div></div>
      <p class="hint hint--sm">Desde aquí: Pausar, Vender todo, vender una moneda y cambiar el riesgo. Retirar, el dinero real y la frase de respaldo, solo en el ordenador.</p>
      ${!installed() && !inApp ? `<p class="hint hint--sm">Para tenerlo como app: iPhone, Compartir &gt; Añadir a pantalla de inicio · Android, menú &gt; Instalar app.</p>` : ""}${errBox()}`,
      foot: second("off", "Desconectar este móvil"), mount: (b) => on(b, "off", async () => {
        const go = $("#off", b); go.disabled = true; await E.api("POST", "/api/remote/disconnect"); E.stop(); RM.forget(); F.remoteSetup("Este móvil se ha desconectado."); }) });
  };
  RM.onRevoked(() => { if (!RM.paired()) return; E.stop(); RM.forget(); F.remoteSetup("Este móvil ya no está conectado a tu ordenador. Vuelve a escanear el código."); });

  /* menu: only what a phone can do */
  const menu = $("#menu");
  if (menu) { $$("[data-go]", menu).forEach((b) => { if (!["help"].includes(b.dataset.go)) b.remove(); }); $$("hr", menu).forEach((h) => h.remove());
    const pc = document.createElement("button"); pc.dataset.go = "pc"; pc.setAttribute("role", "menuitem"); pc.textContent = "Tu ordenador"; menu.prepend(pc); }
  /* installable app: the service worker needs HTTPS (or localhost); on a plain home network the page still works, just not offline */
  if ("serviceWorker" in navigator && window.isSecureContext) navigator.serviceWorker.register("sw.js").catch(() => {});
}
})();
