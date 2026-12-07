/* v3.3 · app.js — wiring + boot of the single page (index.html). Needs core.js, views.js, sheets.js, data.js, engine.js, chart.js. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, mode, store } = PF;

/* new user → agents start (deposit already net of the first fee) */
PF.startAgents = () => { /* M1: the daemon already runs the agents (paper mode) */ };

/* ───────── menus + buttons ───────── */
const menu = $("#menu"), av = $("#avatar");
const closeMenu = () => { menu.hidden = true; av.setAttribute("aria-expanded", "false"); };
av.onclick = (e) => { e.stopPropagation(); menu.hidden = !menu.hidden; av.setAttribute("aria-expanded", String(!menu.hidden)); };
document.addEventListener("click", closeMenu); document.addEventListener("keydown", (e) => e.key === "Escape" && closeMenu());
const GO = { add: () => F.add(), out: () => F.withdraw(), moves: () => F.moves(), wallet: () => F.wallet(), usage: () => F.usage(), adv: () => F.adv(), help: F.help, pc: () => F.pair() };
$$("[data-go]", menu).forEach((b) => b.onclick = () => GO[b.dataset.go]());
$("#bal").onclick = F.cash;
$("#pill").onclick = () => F.control();
$("#activate").onclick = () => F.setup(1);
$("#phone").onclick = () => F.pair();
$("#update-later").onclick = () => ($("#update").hidden = true);
$("#update-go").onclick = async () => { const r = await E.api("POST", "/api/app/update", {}); if (!r.ok) return toast(r.error); $("#update").hidden = true; toast("Actualizando… Profito se reiniciará"); };
/* desktop app: the shell tells the daemon when an update is ready; the page only reads /api/app */
let shownUpdate = "";
PF.checkApp = async () => { const r = await E.api("GET", "/api/app"); if (!r.ok || !r.data.desktop) return; const u = r.data.update;
  if (u && u.version !== shownUpdate) { shownUpdate = u.version; $("#update").querySelector("b").textContent = "Actualización disponible"; $("#update").querySelector("small").textContent = `v${u.version}${u.notes ? " · " + u.notes.split("\n")[0].slice(0, 80) : ""}`; $("#update").hidden = false; } };
setInterval(() => PF.checkApp(), 60000);
/* desktop window: links to the explorer etc. open in the system browser (the daemon only opens a short list of hosts) */
document.addEventListener("click", (ev) => { if (!document.documentElement.dataset.shell) return; const a = ev.target.closest && ev.target.closest('a[href^="https://"]'); if (!a) return;
  ev.preventDefault(); E.api("POST", "/api/open_url", { url: a.href }).then((r) => { if (!r.ok) toast(r.error); }); });
$("#stats").onclick = F.stats;
document.addEventListener("click", (e) => {
  const t = e.target.closest("button"); if (!t) return;
  if (t.id === "away-x" || t.id === "away-see") { S.away = false; V.away(); if (t.id === "away-see") $("#feed").scrollTop = 0; }
  const act = t.dataset.act; if (act) ({ pause: F.pause, resume: F.resume, sellall: F.sellAll })[act]();
  if (t.dataset.sell) F.sellCoin(t.dataset.sell);
});
$("#list").addEventListener("click", (e) => { const r = e.target.closest("[data-closed]"); if (r) F.trade(E.closed.find((t) => t.id == r.dataset.closed)); });

/* ───────── engine events → views (rows appear the instant they exist) ───────── */
E.on("feed", (r) => V.pushFeed(r, true));
E.on("trade", (t) => { V.prependTrade(t); V.stats(); V.controls(); if (E.cancelled && !E.positions.length) toast("Todas tus monedas están cerradas."); });
E.on("mgr", () => { V.status(); V.pill(); V.controls(); V.band(); });
E.on("flight", (d) => V.flight(d.coin, d.to, d.from));
E.on("mk", () => S.chart && S.chart.mark(E.markers));
E.on("tick", (d) => { S.chart && S.chart.live(d.candle, d.vol); V.balance(); V.band(); });
$$("#tabs button").forEach((b) => b.onclick = () => { S.tab = b.dataset.t; $$("#tabs button").forEach((x) => x.setAttribute("aria-selected", x === b)); V.lists(); });
$$("#mtabs button").forEach((b) => b.onclick = () => { $("#split").dataset.tab = b.dataset.t; $$("#mtabs button").forEach((x) => x.setAttribute("aria-selected", x === b)); if (b.dataset.t === "data") requestAnimationFrame(V.loadChart); });
setInterval(() => { const n = Date.now(); $$("time[data-ts]").forEach((t) => { t.textContent = A.ago(+t.dataset.ts, n); }); if (S.tab === "open") V.lists(); V.status(); }, 1000);

/* ───────── boot: the daemon is the source of truth; wait for its first snapshot ───────── */
let booted = false;
if (PF.LIVE) {
  $("#empty").hidden = true; V.band();
  let seenMode = null;
  E.on("snapshot", () => {                          /* first connect and every reconnect */
    const m = E.meta && E.meta.mode;
    if (seenMode && m && m !== seenMode) { location.reload(); return; }   /* the daemon restarted in another mode */
    seenMode = m;
    PF.modeBanner && PF.modeBanner();
    S.moves = E.live() ? [] : [{ id: PF.newId(), k: "dep", title: "Depósito", sub: "Dinero simulado (modo papel)", amt: E.startCash, fee: 0, ts: Date.now() - 1000, st: "ok" }];
    const f = $("#feed"); f.innerHTML = ""; E.feed.slice().reverse().forEach((r) => V.pushFeed(r, false));
    S.running = true; V.all(); V.away();
    if (!booted) { booted = true; V.mountChart(); PF.afterBoot && PF.afterBoot(); } else V.loadChart();
  });
  if (PF.REMOTE) {                                 /* the phone: pair first (QR fragment) if needed, then connect with signed requests */
    window.PFRemote.boot().then((r) => { if (r.ok) E.connect(); else F.remoteSetup(r.error); });
  } else E.connect();
} else {
  $("#feed").hidden = true; $("#chart").hidden = true; V.all(); V.away();
}
const qp = new URLSearchParams(location.search), sh = qp.get("sheet"); if (qp.get("update")) $("#update").hidden = false;
if (sh) PF.openSheet(sh); else if (mode === "new") setTimeout(() => F.setup(1), 250);   /* first run opens the welcome sheet by itself */
})();
