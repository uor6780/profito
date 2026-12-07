/* v3.0 · ProChart (from v2.8) — the one chart component for every chart (persona portfolio, coin, perp). Style = fomo-chart-colors.png.
 * Candles + faded volume histogram, OHLC legend (up/down colour) + "Volumen" line, dotted last-price line with coloured tag,
 * bold day labels, bottom row: ranges left · clock + % log auto right, round avatar markers where people traded.
 * lightweight-charts v4 (vendor/). Everything is DOM + CSS vars: one Leptos component <ProChart/>.
 *   const c = PFChart.mount(host, { title, tfs:[[key,label]], tf, onTf(key), fmt(v), fmtVol(v), flat:false })
 *   c.set({ candles, vol, markers:[{time, person, side, text, href}], base })   // full redraw
 *   c.live(candle, volValue)                                                    // last candle ticks (instant)
 *   c.destroy() */
(function () {
"use strict";
const NB = " ", css = (n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
const LOC = PFI18N.fmt.locale;
const f2 = (v, d = 2) => Math.abs(v).toFixed(d).replace(".", PFI18N.fmt.dec);
const TZ = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";   /* the chart shows your own local time */
const dfDay = new Intl.DateTimeFormat(LOC, { timeZone: TZ, day: "numeric", month: "short" });
const dfHour = new Intl.DateTimeFormat(LOC, { timeZone: TZ, hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
const dfMon = new Intl.DateTimeFormat(LOC, { timeZone: TZ, month: "short" });
const dfYear = new Intl.DateTimeFormat(LOC, { timeZone: TZ, month: "short", year: "numeric" });
const dfClock = new Intl.DateTimeFormat(LOC, { timeZone: TZ, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });
const utcLabel = () => { try { const p = new Intl.DateTimeFormat("en", { timeZone: TZ, timeZoneName: "shortOffset" }).formatToParts(new Date()).find(x => x.type === "timeZoneName").value; return p.replace("GMT", "UTC"); } catch { return "UTC+1"; } };
const D = (t, f) => f.format(new Date(t * 1000));

function mount(host, o) {
  const LW = window.LightweightCharts, S = { o, tf: o.tf, candles: [], vol: [], map: new Map(), mk: [], hover: null, pct: false };
  /* "%" mode re-bases the series ourselves (0 % = the first candle's open) so the axis, the last-price tag and the legend all agree */
  const T = (v) => (S.pct && S.b0 ? (v / S.b0 - 1) * 100 : v);
  const fmtv = (v) => (S.pct ? `${v < 0 ? "−" : "+"}${f2(v)}${NB}%` : o.fmt(v));
  const shown = (c) => (S.pct ? { ...c, open: T(c.open), high: T(c.high), low: T(c.low), close: T(c.close) } : c);
  host.innerHTML = `<div class="pc"><div class="pc__body"><div class="pc__plot"></div><div class="pc__legend"><div class="pc__l1"></div><div class="pc__l2"></div></div><span class="pc__tag"></span><div class="pc__mk"></div></div>
    <div class="pc__foot"><div class="pc__tfs" role="tablist" aria-label="${tr("Period")}">${o.tfs.map(([k, l]) => `<button role="tab" data-tf="${k}" aria-selected="${k === o.tf}">${l}</button>`).join("")}</div>
      <div class="pc__r"><time class="pc__clock"></time><span class="pc__sw"><button data-m="pct" aria-pressed="false" title="${tr("Percentage")}">%</button><button data-m="log" aria-pressed="false" title="${tr("Logarithmic scale")}">log</button><button data-m="auto" aria-pressed="true" title="${tr("Automatic scale")}">auto</button></span></div></div></div>`;
  const $ = (q) => host.querySelector(q), plot = $(".pc__plot"), tag = $(".pc__tag"), mkEl = $(".pc__mk"), up = css("--up"), down = css("--down");
  const chart = LW.createChart(plot, { autoSize: true,
    layout: { background: { type: "solid", color: css("--chart-bg") }, textColor: "#9d9db0", fontFamily: "Geist, ui-sans-serif, system-ui, sans-serif", fontSize: 12, attributionLogo: false },
    grid: { vertLines: { color: css("--chart-grid") }, horzLines: { color: css("--chart-grid") } },
    rightPriceScale: { borderVisible: false, scaleMargins: { top: 0.17, bottom: 0.26 }, minimumWidth: 58 },
    timeScale: { borderVisible: false, timeVisible: true, secondsVisible: false, rightOffset: 4, fixLeftEdge: true,
      tickMarkFormatter: (t, type) => type >= 3 ? D(t, dfHour) : type === 2 ? D(t, dfDay) : type === 1 ? D(t, dfMon) : D(t, dfYear) },
    crosshair: { mode: 0, vertLine: { color: "#4a4a60", width: 1, style: 3, labelBackgroundColor: "#22223a" }, horzLine: { color: "#4a4a60", width: 1, style: 3, labelBackgroundColor: "#22223a" } },
    localization: { timeFormatter: (t) => `${D(t, dfDay)} ${D(t, dfHour)}`, priceFormatter: (v) => blank(v) },
    handleScale: { axisPressedMouseMove: true }, kineticScroll: { touch: false } });
  const cs = chart.addCandlestickSeries({ upColor: up, downColor: down, borderUpColor: up, borderDownColor: down, wickUpColor: up, wickDownColor: down, lastValueVisible: false,
    priceLineVisible: true, priceLineStyle: 1, autoscaleInfoProvider: (orig) => { const r = orig(); if (!r || !r.priceRange) return r; const a = r.priceRange.minValue, b = r.priceRange.maxValue, mid = (a + b) / 2, min = S.pct ? 0.2 : Math.abs(mid) * 0.012; if (b - a >= min) return r; return { ...r, priceRange: { minValue: mid - min / 2, maxValue: mid + min / 2 } }; },
     priceLineWidth: 1, priceLineColor: up, priceFormat: { type: "custom", minMove: o.minMove || 0.01, formatter: (v) => blank(v) } });
  const vs = chart.addHistogramSeries({ priceFormat: { type: "volume" }, priceScaleId: "vol", lastValueVisible: false, priceLineVisible: false });
  chart.priceScale("vol").applyOptions({ scaleMargins: { top: 0.82, bottom: 0 }, borderVisible: false });
  /* price-axis ticks that would sit under the last-price tag are blanked (the tag is an HTML overlay) */
  function blank(v) { const l = S.last; if (l != null && S.ready) { const a = cs.priceToCoordinate(v), b = cs.priceToCoordinate(T(l)); if (a != null && b != null && Math.abs(a - b) < 15) return ""; } return fmtv(v); }

  const place = () => {
    if (!S.last) return; const y = cs.priceToCoordinate(T(S.last)), h = plot.clientHeight - 26;
    if (y == null || y < 6 || y > h) { tag.style.opacity = 0; } else { tag.textContent = fmtv(T(S.last)); tag.style.top = y + "px"; tag.style.width = chart.priceScale("right").width() + "px"; tag.style.opacity = 1; }
    placeMarkers();
  };
  const soon = () => requestAnimationFrame(place);
  function placeMarkers() {
    const ts = chart.timeScale(), W = plot.clientWidth - chart.priceScale("right").width(), items = [];
    S.mk.forEach(m => { const c = S.map.get(m.t); if (!c) return; const x = ts.timeToCoordinate(m.t), y = cs.priceToCoordinate(T(c.high)); if (x == null || y == null || x < 14 || x > W - 6) return; items.push({ m, x, y }); });
    items.sort((a, b) => a.x - b.x); let px = -99, k = 0; const minY = host.querySelector(".pc__legend").offsetHeight + 24;
    mkEl.innerHTML = items.map(({ m, x, y }) => { k = x - px < 22 ? k + 1 : 0; px = x;
      const style = `left:${(x + k * 13).toFixed(1)}px;top:${Math.max(minY, y - 20 - (k % 2) * 4).toFixed(1)}px;--ring:${m.ring || (m.side === "sell" ? "var(--down)" : "var(--up)")}`;
      const inner = `<img src="${m.img}" alt="" width="28" height="28">${m.n > 1 ? `<b>${m.n}</b>` : ""}`, tip = `title="${m.text}"`;
      return m.href ? `<a class="pc__m" href="${m.href}" ${tip} style="${style}">${inner}</a>` : `<span class="pc__m" ${tip} style="${style}">${inner}</span>`; }).join("");
  }
  chart.timeScale().subscribeVisibleLogicalRangeChange(soon);
  ["pointerup", "wheel", "dblclick", "pointermove"].forEach(t => plot.addEventListener(t, soon));
  new ResizeObserver(soon).observe(plot);

  /* legend: O H L C change (% ) in the candle's colour, then Volumen */
  const L1 = $(".pc__l1"), L2 = $(".pc__l2");
  function legend() {
    const c = S.hover || S.candles[S.candles.length - 1]; if (!c) return;
    const i = S.candles.indexOf(c), prev = i > 0 ? S.candles[i - 1].close : (S.base ?? c.open), d = c.close - prev, p = prev ? d / prev * 100 : 0, col = c.close >= c.open ? "var(--up)" : "var(--down)";
    const v = S.volMap.get(c.time), when = S.tf !== "1Y" ? `${D(c.time, dfDay)} ${D(c.time, dfHour)}` : D(c.time, dfDay);
    L1.innerHTML = `<span class="pc__ti">${o.title}</span><span class="pc__when">${when}</span><span class="pc__v" style="--c:${col}"><span class="pc__ohl"><i>O</i>${fmtv(T(c.open))} <i>H</i>${fmtv(T(c.high))} <i>L</i>${fmtv(T(c.low))} </span><i>C</i>${fmtv(T(c.close))} <span>${d >= 0 ? "+" : "−"}${(o.fmtD || o.fmt)(Math.abs(d))} (${d >= 0 ? "+" : "−"}${f2(p)}${NB}%)</span></span>`;
    L2.innerHTML = `<span class="pc__ti">${tr("Volume")}</span><span class="pc__v" style="--c:${col}">${v != null ? (o.fmtVol || ((x) => f2(x)))(v) : "—"}</span>`;
  }
  chart.subscribeCrosshairMove(p => { S.hover = p.time ? S.map.get(p.time) || null : null; legend(); });

  /* bottom row */
  const clock = $(".pc__clock"), tick = () => { clock.textContent = `${dfClock.format(new Date())} ${utcLabel()}`; }; tick(); S.clk = setInterval(tick, 1000);
  host.querySelectorAll(".pc__tfs button").forEach(b => b.onclick = () => { S.tf = b.dataset.tf; host.querySelectorAll(".pc__tfs button").forEach(x => x.setAttribute("aria-selected", x === b)); o.onTf && o.onTf(S.tf); });
  const sw = (m) => host.querySelector(`.pc__sw [data-m=${m}]`), flip = (b) => b.setAttribute("aria-pressed", b.getAttribute("aria-pressed") !== "true");
  const scaleMode = () => chart.priceScale("right").applyOptions({ mode: sw("pct").getAttribute("aria-pressed") !== "true" && sw("log").getAttribute("aria-pressed") === "true" ? 1 : 0, autoScale: sw("auto").getAttribute("aria-pressed") === "true" });
  host.querySelectorAll(".pc__sw button").forEach(b => b.onclick = () => { if (b.dataset.m === "pct" && b.getAttribute("aria-pressed") !== "true") sw("log").setAttribute("aria-pressed", "false"); if (b.dataset.m === "log" && b.getAttribute("aria-pressed") !== "true") sw("pct").setAttribute("aria-pressed", "false");
    flip(b); S.pct = sw("pct").getAttribute("aria-pressed") === "true"; scaleMode(); redraw(); });

  const col = (c) => c.close >= c.open ? up : down;
  const volPt = (v, c) => ({ time: v.time, value: v.value, color: c.close >= c.open ? css("--up-fade") : css("--down-fade") });
  const redraw = () => { if (!S.candles.length) return; cs.setData(S.candles.map(shown)); const l = S.candles[S.candles.length - 1]; S.last = l.close; legend(); chart.timeScale().fitContent(); soon(); setTimeout(place, 60); };
  const api = {
    set({ candles, vol, markers, base }) {
      S.candles = candles; S.base = base; S.b0 = candles.length ? candles[0].open : base; S.map = new Map(candles.map(c => [c.time, c])); S.volMap = new Map(vol.map(v => [v.time, v.value])); S.hover = null;
      api.mark(markers, true);
      cs.setData(candles.map(shown)); vs.setData(vol.map((v, i) => volPt(v, candles[i] || candles[candles.length - 1])));
      const l = candles[candles.length - 1]; S.last = l.close; S.ready = true; cs.applyOptions({ priceLineColor: col(l) }); tag.style.background = col(l); tag.style.color = l.close >= l.open ? "var(--on-up)" : "var(--on-down)";
      chart.timeScale().fitContent(); legend(); soon(); setTimeout(place, 60);
    },
    /* markers snap to the candle that contains their time; [{time, img, ring, side, text}] */
    mark(markers, quiet) {
      const times = S.candles.map(c => c.time), snap = (t) => { let lo = 0, hi = times.length - 1; if (!times.length || t < times[0] || t > times[hi] + (times[hi] - times[Math.max(0, hi - 1)])) return null; while (lo < hi) { const m = (lo + hi + 1) >> 1; if (times[m] <= t) lo = m; else hi = m - 1; } return times[lo]; };
      const by = new Map(); (markers || []).forEach(m => { const t = snap(m.time); if (t == null) return; const e = by.get(t); if (e) { e.n++; e.text += "\n" + m.text; } else by.set(t, { ...m, t, n: 1 }); });
      S.mk = [...by.values()]; S.src = markers; if (!quiet) soon();
    },
    live(c, v) {
      const i = S.candles.length - 1; if (S.candles[i].time !== c.time) { S.candles.push(c); S.map.set(c.time, c); } else Object.assign(S.candles[i], c);
      if (v != null) S.volMap.set(c.time, v);
      cs.update(shown(c)); if (v != null) vs.update(volPt({ time: c.time, value: v }, c));
      S.last = c.close; cs.applyOptions({ priceLineColor: col(c) }); tag.style.background = col(c); tag.style.color = c.close >= c.open ? "var(--on-up)" : "var(--on-down)"; if (!S.hover) legend(); place();
    },
    destroy() { clearInterval(S.clk); chart.remove(); host.innerHTML = ""; },
    get tf() { return S.tf; },
  };
  return api;
}
window.PFChart = { mount };
})();
