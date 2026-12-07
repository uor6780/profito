/* v3.3 · views.js — the page's view components: PlanPill, BalanceChip, Band, StatusHeader, FeedRow, TradeRow, PositionRow, StatsStrip, AwayCard, ControlBar, EquityChart.
 * Each function = one Leptos component; they only read PF.E / PF.S and write their own DOM. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, NB, $, $$, E, S, delta, chip, coinImg, avatarImg, ts } = PF, V = PF.V; const mode0 = PF.mode;

/* ───────── PlanPill ───────── */
V.pill = () => {
  const p = $("#pill"); p.hidden = !S.running; let s = "on", long, short;
  if (E.paused) { s = "off"; long = tr("Paused"); short = tr("Paused"); }
  else { long = tr("Active · {level}", { level: tr(E.RISK[E.risk].name) }); short = tr("Active"); }
  p.dataset.s = s; p.innerHTML = `<span class="long">${long}</span><span class="short">${short}</span>`;
};

/* ───────── BalanceChip: Total = cash + coins ───────── */
V.balance = () => {
  const has = S.running && E.base.length;              /* before setup is done: 0 $, never invented money */
  const eq = has ? E.equity() : 0, ref = has ? E.equityAgo(86400) : 0, d = eq - ref, p = ref ? d / ref : 0;
  $("#bal-val").textContent = A.usd(eq);
  $("#bal-chg").innerHTML = has ? `${delta(d, A.pct(p, 2))}<i>${tr("24 h")}</i>` : "";
  const demo = $("#demo"); if (demo) demo.hidden = !(S.running && E.meta && E.meta.market === "Simulado");
};

/* ───────── Band: offline / low balance (one at a time) ───────── */
V.band = () => {
  const b = $("#band"); let h = "", k = "";
  const esc = (t) => String(t).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  if (PF.REMOTE && E.disconnected) { h = `<span>${E.everConnected ? tr("Cannot find your computer. Open it and connect to the same network.") : tr("Connecting to your computer…")}</span>`; k = "warn"; }
  else if (PF.REMOTE) { h = `<span>${tr("Connected to your computer")}</span><em>${esc(window.PFRemote.computer())}</em>`; k = "remote"; }
  else if (E.disconnected) { h = `<span>${E.everConnected ? tr("No connection to Profito. Retrying…") : tr("Connecting to Profito…")}</span>`; k = "warn"; }
  else if (E.offline) h = `<span>${tr("No market prices: we will not buy until they are back. Sales continue.")}</span>`;
  b.hidden = !h; b.innerHTML = h; b.dataset.k = k; document.body.toggleAttribute("data-band", !!h);
};

/* ───────── StatusHeader: AgentTile ×(2|3) ───────── */
V.status = () => {
  const on = S.running, st = $("#status");
  const tile = (k, txt, o = "") => `<div class="agent" id="ag-${k}" ${o}><div class="agent__top">${chip(k, true)}<span class="agent__live"></span></div><div class="agent__txt">${txt}</div></div>`;
  const mgr = (m) => { const n = E.coinsOf(m); return n ? `${tr(n === 1 ? "Watching {n} coin" : "Watching {n} coins", { n: `<b>${n}</b>` })}<span class="lg"> · ${A.usd(E.valueOf(m), 0)}</span>` : tr("No coins right now"); };
  const buyer = () => !on ? [tr("Inactive"), "data-off"] : E.offline ? [tr("Offline"), "data-off data-warn"] : E.cancelled ? [tr("Stopped buying"), "data-off"] : E.paused ? [tr("Paused"), "data-off"] : [`<b>${tr("Waiting")}</b><span class="lg"> ${tr("for callouts")}</span>`, ""];
  const want = ["ag-buyer", "ag-m1", ...(E.m2 ? ["ag-m2"] : [])].join(), have = $$(".agent", st).map((e) => e.id).join();
  const [bt, bo] = buyer();
  if (have === want) {
    const q = (id, txt, o) => { const el = $(`#${id}`); $(".agent__txt", el).innerHTML = txt; el.toggleAttribute("data-off", /data-off/.test(o)); el.toggleAttribute("data-warn", /data-warn/.test(o)); };
    q("ag-buyer", bt, bo); q("ag-m1", on ? mgr(1) : tr("Inactive"), on ? "" : "data-off"); if (E.m2) q("ag-m2", mgr(2), ""); return;
  }
  st.innerHTML = tile("buyer", bt, bo) + tile("m1", on ? mgr(1) : tr("Inactive"), on ? "" : "data-off") + (E.m2 ? tile("m2", mgr(2)) : "");
};
V.flight = (coin, to, from) => {                    /* a coin visibly travels buyer → seller (or seller 1 → 2) */
  const a = $(`#ag-${from ? "m" + from : "buyer"}`), b = $(`#ag-m${to}`); if (!a || !b || a.offsetParent === null) return;
  const r1 = a.getBoundingClientRect(), r2 = b.getBoundingClientRect(), el = document.createElement("img");
  el.className = "fly"; el.src = coin.logo; el.alt = ""; document.body.append(el);
  const x1 = r1.left + r1.width / 2 - 15, y1 = r1.top + r1.height / 2 - 15, x2 = r2.left + r2.width / 2 - 15, y2 = r2.top + r2.height / 2 - 15;
  el.animate([{ transform: `translate(${x1}px,${y1}px) scale(.6)`, opacity: 0 }, { transform: `translate(${x1}px,${y1}px) scale(1.15)`, opacity: 1, offset: .15 }, { transform: `translate(${x2}px,${y2}px) scale(1)`, opacity: 1, offset: .85 }, { transform: `translate(${x2}px,${y2}px) scale(.5)`, opacity: 0 }], { duration: 850, easing: "cubic-bezier(.22,1,.36,1)" }).onfinish = () => { el.remove(); b.classList.add("is-hit"); setTimeout(() => b.classList.remove("is-hit"), 500); };
};

/* ───────── FeedRow: title + one-line reason (texts from the daemon go through trs) ───────── */
V.feedRow = (r) => {
  const c = r.coin, k = r.kind; let l1 = "", right = "", s = "";
  if (k === "buy") { l1 = `<span>${tr("Buy {coin}", { coin: `<b>${c.t}</b>` })}</span>`; right = `<span>${A.usd(Math.abs(r.amount), 2)}</span>`; }
  else if (k === "handoff") l1 = `<span>${tr("Passes {coin} to Seller agent {n}", { coin: `<b>${c.t}</b>`, n: r.to })}</span>`;
  else if (k === "take") l1 = `<span>${tr("Receives {coin}", { coin: `<b>${c.t}</b>` })}</span>`;
  else if (k === "transfer") l1 = `<span>${tr("Receives {coin} from Seller agent {n}", { coin: `<b>${c.t}</b>`, n: r.from })}</span>`;
  else if (k === "watch") { l1 = `<span>${tr("Watching {coin}", { coin: `<b>${c.t}</b>` })}</span>`; right = `<span>${A.usd(r.amount, 2)}</span>`; s = delta(r.pnl, A.pct(r.pnl)) + " · "; }
  else if (k === "rug") { l1 = `<span><b style="color:var(--down)">${tr("Possible scam")}</b> · ${tr("sells {coin}", { coin: `<b>${c.t}</b>` })}</span>`; right = delta(r.amount, A.susd(r.amount, 2)); }
  else if (k === "sell") { l1 = `<span>${tr("Sells {coin}", { coin: `<b>${c.t}</b>` })} ${delta(r.pnl, A.pct(r.pnl))}</span>`; right = delta(r.amount, A.susd(r.amount, 2)); }
  else if (k === "info") l1 = `<span><b>${trs(r.title || (r.agent === "m2" ? "New seller agent" : "Running"))}</b></span>`;
  const logo = c ? `<span class="frow__logo">${coinImg(c)}${k === "buy" ? avatarImg(r.trader) : ""}</span>` : `<span class="frow__logo"><img src="brand/tree-white.svg" alt=""></span>`;
  const sd = k === "sell" || k === "rug" ? A.dir(r.amount) : "";
  return `<article class="frow${r.live ? " is-new" : ""}" data-id="${r.id}" data-kind="${k}" data-s="${sd}"${r.title === "Paused" ? " data-paused" : ""}>${logo}<div class="frow__main"><div class="frow__l1">${chip(r.agent)}${l1}</div><div class="frow__sub">${s}${trs(r.sub || "")}</div></div><div class="frow__r">${right || "<span></span>"}${ts(r.ts)}</div></article>`;
};
/* while paused the daemon adds one "Not buying X · Agents paused" row per callout: show ONE "Paused" line instead */
const PAUSE_SUB = "I will not buy anything new until you resume. Open coins are still watched";
V.pushFeed = (r, live) => {
  const f = $("#feed"), el = document.createElement("div");
  if (r.kind === "info" && /paused/i.test(r.sub || "") && /^Not buying /.test(r.title || "")) r = { ...r, coin: null, title: "Paused", sub: PAUSE_SUB };
  if (r.kind === "info" && r.title === "Paused") { const first = f.firstElementChild; if (first && first.hasAttribute("data-paused")) { const t = $("time", first); if (t) { t.dataset.ts = r.ts; t.textContent = A.ago(r.ts); } return; } } el.innerHTML = V.feedRow(r); const node = el.firstElementChild;
  f.prepend(node); if (live && f.scrollTop > 4) f.scrollTop += node.offsetHeight;
  while (f.children.length > 80) f.lastElementChild.remove();
};

/* ───────── TradeRow (closed) · PositionRow (open, with Sell) ───────── */
V.tradeRow = (t, isNew) => `<article class="trow${isNew ? " is-new" : ""}" data-closed="${t.id}" data-s="${A.dir(t.usd)}"><div class="trow__id">${coinImg(t.coin, "coin--sm")}<div><b>${t.coin.t}</b>${chip("m" + t.mgr)}</div></div>
  <span class="trow__mc" title="${tr("Market cap")}">${A.mc(t.mc0)}<em>→</em>${A.mc(t.mc1)}</span>
  <span class="trow__res">${delta(t.usd, A.susd(t.usd))}<small>${delta(t.pct, A.pct(t.pct))}</small></span>${ts(t.closedAt)}</article>`;
const posMc = (p) => `${A.usd(p.cost, 2)}<em>→</em>${A.usd(E.val(p), 2)}`, posRes = (p) => `${delta(E.val(p) - p.cost, A.susd(E.val(p) - p.cost))}<small>${delta(p.pnl, A.pct(p.pnl))}</small>`;
V.posRow = (p) => `<article class="trow trow--open" data-pid="${p.id}" data-s="${A.dir(p.pnl)}"><div class="trow__id">${coinImg(p.coin, "coin--sm")}<div><b>${p.coin.t}</b>${chip(p.mgr ? "m" + p.mgr : "buyer")}</div></div>
  <span class="trow__mc">${posMc(p)}</span><span class="trow__res">${posRes(p)}</span><button class="btn btn--sell btn--sm" data-sell="${p.id}">${tr("Sell")}</button></article>`;
V.lists = () => {
  const ln = $("#list");
  if (!S.running) { ln.innerHTML = `<p class="none">${S.tab === "open" ? tr("No open coins") : tr("No closed trades yet")}</p>`; $("#n-closed").textContent = 0; $("#n-open").textContent = 0; return; }
  if (S.tab === "closed") ln.innerHTML = E.closed.slice(0, 60).map((t) => V.tradeRow(t)).join("") || `<p class="none">${tr("No closed trades yet")}</p>`;
  else {
    const ids = E.positions.map((p) => p.id).join(), have = $$(".trow--open", ln).map((e) => e.dataset.pid).join();
    if (ids !== have || !E.positions.length) ln.innerHTML = E.positions.map(V.posRow).join("") || `<p class="none">${tr("No open coins")}</p>`;
    else E.positions.forEach((p) => { const el = $(`[data-pid="${p.id}"]`, ln); el.dataset.s = A.dir(p.pnl); $(".trow__mc", el).innerHTML = posMc(p); $(".trow__res", el).innerHTML = posRes(p); });
  }
  $("#n-closed").textContent = E.closed.length; $("#n-open").textContent = E.positions.length;
};
V.prependTrade = (t) => {
  if (!S.running) return;
  $("#n-closed").textContent = E.closed.length; $("#n-open").textContent = E.positions.length;
  if (S.tab !== "closed") return; const ln = $("#list"), d = document.createElement("div"); d.innerHTML = V.tradeRow(t, true); ln.querySelector(".none")?.remove(); const nr = d.firstElementChild; ln.prepend(nr); nr.addEventListener("animationend", () => nr.classList.remove("is-new"), { once: true });
  if (ln.scrollTop > 4) ln.scrollTop += ln.firstElementChild.offsetHeight; while (ln.children.length > 60) ln.lastElementChild.remove();
};

/* ───────── StatsStrip: 30 days, net after market costs ───────── */
V.statsData = () => {
  const c = E.closed.filter((t) => t.closedAt > Date.now() - 30 * PF.DAY), n = c.length; if (n < 10) return { n };
  const wins = c.filter((t) => t.usd > 0).length, net = c.reduce((s, t) => s + t.usd, 0), best = c.reduce((a, t) => (t.usd > a.usd ? t : a)), worst = c.reduce((a, t) => (t.usd < a.usd ? t : a));
  return { n, wins, losses: n - wins, rate: wins / n, net, best, worst, rugs: c.filter((t) => t.rug).length, avg: c.reduce((s, t) => s + t.cost, 0) / n };
};
V.stats = () => {
  const d = S.running ? V.statsData() : { n: 0 }, b = $("#stats");
  b.innerHTML = d.rate === undefined ? `<span>${tr("No data yet")}<i class="sep"> · </i>${tr("{n} of 10 trades", { n: d.n })}</span>`
    : `<span class="dim">${tr("30 d")}</span><span>${tr("{pct} winning", { pct: `<b>${A.pw(d.rate)}</b>` })}<i class="sep"> · </i>${tr("{amt} net", { amt: delta(d.net, A.susd(d.net)) })}<i class="sep"> · </i>${tr("worst {pct}", { pct: A.pct(d.worst.pct, 0) })}</span>`;
};

/* ───────── AwayCard ───────── */
V.away = () => {
  const a = $("#away"); a.hidden = !S.away; if (!S.away) return;
  a.innerHTML = `<span class="away__t">${tr("While you were away · 8 h")}</span><span class="away__v">${A.susd(4.2)}<small>${tr("6 buys · 5 sales")}</small></span><span class="away__w">${tr("1 possible scam · sold in time")}</span><button class="btn btn--secondary btn--sm" id="away-see">${tr("View")}</button><button class="away__x" id="away-x" aria-label="${tr("Close")}">×</button>`;
};

/* ───────── ControlBar: Pause · Sell all ───────── */
V.controls = () => {
  const c = $("#controls"); c.hidden = !S.running; document.body.toggleAttribute("data-ctl", S.running); if (!S.running) return;
  const none = !E.positions.length;
  const left = E.paused ? `<button class="btn btn--primary" data-act="resume">${tr("Resume")}</button>` : `<button class="btn btn--secondary" data-act="pause">${tr("Pause")}</button>`;
  c.innerHTML = left + `<button class="btn btn--sell" data-act="sellall" ${none ? "disabled" : ""}>${none ? tr("Nothing to sell") : tr("Sell all")}</button>`;
};

/* ───────── EquityChart ───────── */
V.mountChart = () => {
  if (!S.running) { $("#chart").hidden = true; $("#ghost").hidden = false; return; }
  $("#chart").hidden = false; $("#ghost").hidden = true;
  if (S.chart) return;
  S.chart = PFChart.mount($("#chart"), { title: tr("Total"), tf: E.tf, tfs: [["1H", "1H"], ["1D", "1D"], ["1W", "1W"], ["1M", "1M"]], minMove: 0.01,
    fmt: (v) => A.num(v, 2), fmtVol: (v) => `${A.num(v, 0)}${NB}$`, onTf: (k) => { E.tf = k; V.loadChart(); } });
  V.loadChart();
};
V.loadChart = () => { if (!S.chart || !S.running) return; const { candles, vol } = E.series(E.tf); S.chart.set({ candles, vol, markers: E.markers, base: candles[0].open }); };

/* ───────── PhoneChip (titlebar): paired device state ───────── */
V.phone = () => { const b = $("#phone"); if (!b) return; const st = S.phone ? "on" : S.phoneOn ? "wait" : "off"; b.dataset.s = st;
  $(".phone__t", b).textContent = S.phone ? tr("Phone connected") : S.phoneOn ? tr("Phone enabled · not connected") : tr("Connect phone"); };

V.all = () => { V.pill(); V.balance(); V.band(); V.phone(); V.status(); V.controls(); V.stats(); V.lists(); };
})();
