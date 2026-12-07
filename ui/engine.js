/* M1 · engine.js — client of the Profito daemon (replaces the v4.0 fake engine).
 * Same surface the views already use (E.cash, E.positions, E.closed, E.feed, E.base, E.markers, E.on(...)),
 * but the data comes from the daemon: GET /api/state + WebSocket /ws (snapshot, then feed/tick/trade/status/flight/marker).
 * Commands go over HTTP: POST /api/pause · /api/resume · /api/sell_all · /api/sell/:id · /api/risk.
 * PAPER MODE: the daemon trades simulated money; nothing here touches a wallet. */
(function () {
"use strict";
const TFS = { "1H": [60, 120], "1D": [900, 96], "1W": [3600, 168], "1M": [21600, 120] };   /* [candle seconds, candles] */
const THRESH_DEFAULT = 250;

function Engine() {
  const E = {
    cash: 0, positions: [], closed: [], markers: [], feed: [], base: [], running: false, m2: false, sub: true, cancelled: false, offline: false,
    /* the daemon sends the real table (snapshot.riskTable); these are only the first-paint defaults. name is an English key, shown through tr() */
    RISK: { mild: { name: "Mild", pct: 0.10, coins: 5, stop: 0.05, loss: 0.05, tp: 0.08 }, medium: { name: "Medium", pct: 0.20, coins: 4, stop: 0.10, loss: 0.08, tp: 0.08 }, strong: { name: "Strong", pct: 0.30, coins: 3, stop: 0.15, loss: 0.12, tp: 0.08 }, custom: { name: "Custom", pct: 0.20, coins: 4, stop: 0.10, loss: 0.08, tp: 0.08 } },
    THRESH: THRESH_DEFAULT, TFS, tf: "1H", meta: {}, startCash: 0,
    connected: false, everConnected: false, disconnected: true,
    L: {}, on(ev, fn) { (E.L[ev] = E.L[ev] || []).push(fn); return () => { E.L[ev] = (E.L[ev] || []).filter((f) => f !== fn); }; },
    emit(ev, d) { (E.L[ev] || []).slice().forEach((f) => f(d)); },
  };
  let paused = false, risk = "medium";

  /* ───────── commands (HTTP) ───────── */
  /* every call carries X-Profito: 1 (the daemon requires it for anything that moves money or shows secrets) */
  /* on the phone remote every call is signed with the device key instead (remote.js) */
  const remote = () => window.PFRemote && window.PFRemote.active();
  E.api = (method, path, body) => (remote() ? window.PFRemote.signedFetch(method, path, body) : fetch(path, { method, headers: { "Content-Type": "application/json", "X-Profito": "1" }, body: body === undefined ? undefined : JSON.stringify(body) }))
    .then(async (r) => { let d = {}; try { d = await r.json(); } catch (_) {} return { ok: r.ok, status: r.status, data: d, error: r.ok ? null : (d.error || tr("Error {n}", { n: r.status })) }; })
    .catch(() => ({ ok: false, status: 0, data: {}, error: tr("No connection to Profito") }));
  const post = (path, body) => E.api("POST", path, body);
  E.live = () => !!(E.meta && E.meta.mode === "live");
  Object.defineProperty(E, "paused", { get: () => paused, set: (v) => { paused = !!v; post(paused ? "/api/pause" : "/api/resume"); } });
  /* a quick pick (mild / medium / strong) or Custom with its own numbers: E.setRisk({ level, pct, maxCoins, dailyStopPct, stopLossPct, takeProfitPct }) → the daemon validates and saves it in profito.toml */
  const takeTable = (r) => { if (r.ok && r.data && r.data.riskTable) E.RISK = r.data.riskTable; return r; };
  E.setRisk = (body) => { if (body.level) risk = body.level; return post("/api/risk", body).then(takeTable).then((r) => { E.emit("mgr"); return r; }); };
  Object.defineProperty(E, "risk", { get: () => risk, set: (v) => { risk = v; if (v !== "custom") post("/api/risk", { level: v }).then(takeTable); } });
  /* one source of truth for what a sale paid: the booked trade the daemon sends (proceeds, cost, net in whole cents) */
  E.tradeFor = (id, ms = 2500) => new Promise((res) => { const t = E.closed.find((x) => x.id === id); if (t) return res(t);
    const off = E.on("trade", (x) => { if (x.id === id) { off(); clearTimeout(tm); res(x); } }); const tm = setTimeout(() => { off(); res(null); }, ms); });
  E.sell = (p) => post("/api/sell/" + p.id).then(async (r) => { if (r.ok) r.trade = await E.tradeFor(p.id); return r; });
  E.sellAll = (onStep, onEnd) => {                           /* pause + sell every open coin; onStep fires as each sale lands */
    const list = E.positions.slice(); paused = true; E.emit("mgr");
    if (!list.length) { onStep && onStep(0, 0); onEnd && onEnd({ ok: true }, list); return list; }
    let n = 0; const off = E.on("trade", (t) => { const p = list.find((x) => x.id === t.id); if (!p) return; n++; onStep && onStep(n, list.length, p); if (n === list.length) off(); });
    post("/api/sell_all").then((r) => { off(); onEnd && onEnd(r, list); }); return list;
  };
  const demoOnly = () => window.PF && window.PF.toast(tr("Paper mode: simulated money. This step is only a demo."));
  E.deposit = demoOnly; E.withdraw = demoOnly; E.subscribe = () => {}; E.start = () => {};
  E.maxWithdraw = () => Math.floor(E.cash);
  E.canBuy = () => !paused && !E.cancelled && !E.offline && !E.disconnected;

  /* ───────── valuation (the daemon already values coins net of exit fees + slippage) ───────── */
  const val = (p) => p.cost * (1 + p.pnl);
  E.val = val;
  E.equity = () => E.cash + E.positions.reduce((s, p) => s + val(p), 0);
  E.openCost = () => E.positions.reduce((s, p) => s + p.cost, 0);
  E.coinsOf = (m) => E.positions.filter((p) => p.mgr === m).length;
  E.valueOf = (m) => E.positions.filter((p) => p.mgr === m).reduce((s, p) => s + val(p), 0);

  /* ───────── series (1-minute equity candles, grouped per timeframe) ───────── */
  const STEPS = [21600, 3600, 900, 300, 60], eff = {};
  const stepFor = (tf, fresh) => {                          /* the biggest candle size that still gives >= 12 candles from the history we have */
    if (!fresh && eff[tf]) return eff[tf];
    const [step] = TFS[tf], b = E.base, span = b.length > 1 ? b[b.length - 1].time - b[0].time : 0;
    let s = step; for (const c of STEPS) { if (c > step) continue; s = c; if (span / c >= 12) break; }
    return (eff[tf] = s);
  };
  E.candleOf = (tf) => {
    const step = stepFor(tf), b = E.base, last = b[b.length - 1], from = Math.floor(last.time / step) * step;
    let i = b.length - 1; while (i > 0 && b[i - 1].time >= from) i--;
    let h = -Infinity, l = Infinity, v = 0; for (let k = i; k < b.length; k++) { h = Math.max(h, b[k].high); l = Math.min(l, b[k].low); v += b[k].v; }
    return { candle: { time: from, open: b[i].open, high: h, low: l, close: last.close }, vol: v };
  };
  E.series = (tf) => {
    const n = TFS[tf][1], step = stepFor(tf, true), b = E.base, out = [], vol = [];
    let i = Math.max(0, b.length - n * (TFS[tf][0] / 60)), cur = null;
    for (; i < b.length; i++) {
      const c = b[i], bk = Math.floor(c.time / step) * step;
      if (!cur || cur.time !== bk) { cur = { time: bk, open: c.open, high: c.high, low: c.low, close: c.close }; out.push(cur); vol.push({ time: bk, value: 0 }); }
      else { cur.high = Math.max(cur.high, c.high); cur.low = Math.min(cur.low, c.low); cur.close = c.close; }
      vol[vol.length - 1].value += c.v;
    }
    return { candles: out, vol };
  };
  E.equityAgo = (sec) => { const b = E.base, i = Math.max(0, b.length - 1 - Math.round(sec / 60)); return b[i].open; };

  /* ───────── daemon → model ───────── */
  const applyStatus = (s) => { paused = s.paused; risk = s.risk; E.m2 = s.m2; E.offline = s.offline; E.cancelled = s.cancelled; E.cash = s.cash; };
  function applySnapshot(s) {
    E.meta = s.meta; E.startCash = s.startCash; E.THRESH = s.thresh || THRESH_DEFAULT; E.RISK = s.riskTable || E.RISK;
    applyStatus(s.status);
    E.positions = s.positions; E.closed = s.closed; E.feed = s.feed; E.markers = s.markers;
    E.base = s.base.map((c) => ({ time: c[0], open: c[1], high: c[2], low: c[3], close: c[4], v: c[5] }));
  }
  function onTick(d) {
    E.cash = d.cash; E.positions = d.positions;
    const t = Math.floor(d.ts / 60000) * 60; let last = E.base[E.base.length - 1];
    while (last && t > last.time) { const n = { time: last.time + 60, open: last.close, high: last.close, low: last.close, close: last.close, v: 0 }; E.base.push(n); last = n; }
    if (!last) return;
    last.close = d.eq; last.high = Math.max(last.high, d.eq); last.low = Math.min(last.low, d.eq); last.v += d.v;
    E.emit("tick", { eq: d.eq, ...E.candleOf(E.tf) });
  }
  function onMessage(m) {
    switch (m.t) {
      case "snapshot": applySnapshot(m.snapshot); E.emit("snapshot", m.snapshot); E.emit("mgr"); break;
      case "feed": if (!E.feed.some((r) => r.id === m.row.id)) { E.feed.unshift(m.row); if (E.feed.length > 80) E.feed.pop(); E.emit("feed", m.row); } break;
      case "tick": onTick(m); break;
      case "trade": if (!E.closed.some((t) => t.id === m.trade.id)) { E.closed.unshift(m.trade); E.positions = E.positions.filter((p) => p.id !== m.trade.id); E.emit("trade", m.trade); E.emit("mgr"); } break;
      case "status": applyStatus(m.status); E.emit("mgr"); break;
      case "flight": E.emit("flight", { coin: m.coin, to: m.to, from: m.from }); break;
      case "marker": E.markers.push(m.marker); E.emit("mk"); break;
    }
  }

  /* ───────── connection: WebSocket with automatic reconnect ───────── */
  let ws, retry = 0, first;
  E.stop = () => { E.stopped = true; try { ws && ws.close(); } catch (_) {} };
  E.connect = () => {
    first = first || new Promise((res) => { E._first = res; });
    const open = () => {
      ws = new WebSocket(remote() ? window.PFRemote.wsUrl() : (location.protocol === "https:" ? "wss://" : "ws://") + location.host + "/ws");
      ws.onopen = () => { retry = 0; E.connected = true; E.everConnected = true; E.disconnected = false; E.emit("mgr"); };
      ws.onmessage = (ev) => { let m; try { m = JSON.parse(ev.data); } catch { return; } onMessage(m); if (m.t === "snapshot" && E._first) { E._first(); E._first = null; } };
      ws.onclose = () => { if (E.stopped) return; E.connected = false; E.disconnected = true; E.emit("mgr"); setTimeout(open, Math.min(5000, 800 * ++retry)); };
      ws.onerror = () => ws.close();
    };
    open(); return first;
  };
  return E;
}
window.PFE = Engine;
})();
