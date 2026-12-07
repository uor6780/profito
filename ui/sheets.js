/* sheets.js — the small shared sheet helpers (buttons, steps), the risk picker used by Control, and the sheets that are
 * not part of the money flows: Pause / Resume, Control (risk), How it works, Your results.
 * The money, wallet, setup and settings sheets live in sheets-money.js / sheets-m3.js / sheets-remote.js (they load later).
 * All text goes through tr() (see i18n.js). */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv, delta } = PF;
const usd = (n, d) => A.usd(n, d === undefined ? 2 : d);   /* sale amounts: always 2 decimals, in the language's number format */
const primary = (id, t, x = "") => `<button class="btn btn--primary btn--lg btn--block" id="${id}" ${x}>${t}</button>`;
const second = (id, t, x = "") => `<button class="btn btn--secondary btn--lg btn--block" id="${id}" ${x}>${t}</button>`;
const sell = (id, t, x = "") => `<button class="btn btn--sell is-solid btn--lg btn--block" id="${id}" ${x}>${t}</button>`;
const text = (id, t, c = "") => `<button class="textbtn ${c}" id="${id}">${t}</button>`;
const on = (b, id, fn) => { const el = $("#" + id, b); if (el) el.onclick = fn; };
const done = (h, p, s = "done", mark = "✓") => `<div class="big"><div class="ring" data-s="${s}">${mark}</div><h3>${h}</h3><p>${p}</p></div>`;
const steps = (a) => `<ol class="steps">${a.map(([s, t, n]) => `<li data-s="${s}"><i></i><span>${t}</span>${n ? `<time>${n}</time>` : ""}</li>`).join("")}</ol>`;

/* ───────── RiskPicker (Control): three quick picks + Custom ─────────
 * Mild / Medium / Strong set everything at once. Custom lets you set the share of your total per buy (slider + number, 1–100 %)
 * and, under "Advanced", the max coins, the daily stop, the stop loss and the take profit.
 * Picking a quick pick fills the Custom numbers, so Custom starts from the pick you were on. The daemon validates and saves
 * to profito.toml; the hard limits (max per buy in real money, never more than your cash) stay in force whatever you type. */
const RISK_ORDER = ["mild", "medium", "strong", "custom"];
const riskTxt = () => ({ mild: tr("Lose less, win less."), medium: tr("A balance between winning and risking."), strong: tr("You can win more, but also lose more."), custom: tr("Your own numbers.") });
const riskKeys = () => RISK_ORDER.filter((k) => E.RISK[k]).concat(Object.keys(E.RISK).filter((k) => !RISK_ORDER.includes(k)));
const riskName = (k) => tr((E.RISK[k] && E.RISK[k].name) || k);
const riskNums = (k) => { const r = E.RISK[k]; return kv(tr("Per buy"), tr("{pct} of your money", { pct: A.pw(r.pct) })) + kv(tr("Coins at once"), tr("up to {n}", { n: r.coins })) + kv(tr("Stops buying if you lose today"), A.pw(r.stop)); };
const riskLines = () => `<ul class="risk__lines">${riskKeys().map((k) => `<li data-k="${k}"${k === E.risk ? ' aria-current="true"' : ""}><b>${riskName(k)}</b><span>${riskTxt()[k] || ""}</span></li>`).join("")}</ul>`;
const dec = () => PFI18N.fmt.dec;
const shown = (frac, d = 1) => String(+(frac * 100).toFixed(d)).replace(".", dec());
const field = (id, label, unit, v, extra = "") => `<div class="lrow"><label for="${id}">${label}</label><span class="numin"><input class="input input--s" id="${id}" inputmode="decimal" value="${v}" autocomplete="off" ${extra}><em>${unit}</em></span></div>`;
const customPanel = (r) => `<div class="cust" id="cust"${E.risk === "custom" ? "" : " hidden"}>
  <div class="field"><label class="field__label" for="cpn">${tr("Per buy (share of your total money)")}</label>
    <div class="cust__row"><input type="range" id="cpr" min="1" max="100" step="1" value="${Math.round(r.pct * 100)}" aria-label="${tr("Per buy")}"><span class="numin"><input class="input input--s" id="cpn" inputmode="decimal" value="${shown(r.pct)}" autocomplete="off"><em>%</em></span></div></div>
  <p class="hint hint--sm cust__warn" id="cwarn" hidden></p>
  <details class="adv"><summary>${tr("Advanced")}</summary><div class="adv__in"><div class="list-rows">
    ${field("cmc", tr("Max coins at once"), "", r.coins, 'data-int="1"')}
    ${field("cds", tr("Stop buying for the day if I lose"), "%", shown(r.stop))}
    ${field("csl", tr("Sell a coin if it loses"), "%", shown(r.loss))}
    ${field("ctp", tr("Sell a coin when it gains"), "%", shown(r.tp))}</div>
    <p class="hint hint--sm">${tr("Hard limits stay on: a buy never uses more than the cash you have, and with real money never more than your max per buy.")}</p></div></details>
  <p class="err" id="cerr" hidden></p></div>`;
const riskPicker = () => `<div class="risk"><div class="seg" id="risk">${riskKeys().map((k) => `<button data-r="${k}" aria-pressed="${k === E.risk}">${riskName(k)}</button>`).join("")}</div>${riskLines()}<div class="risk__nums" id="rnums"${E.risk === "custom" ? " hidden" : ""}>${E.RISK[E.risk] && E.risk !== "custom" ? riskNums(E.risk) : ""}</div>${E.RISK.custom ? customPanel(E.RISK[E.risk] || E.RISK.custom) : ""}</div>`;
let pending = null;                                           /* the debounced save of the Custom numbers, so "Done" can flush it */
const riskFlush = () => (pending ? pending.flush() : Promise.resolve());
const wireRisk = (b, cb) => {
  const num = (id) => parseFloat(String(($("#" + id, b) || {}).value).replace(",", "."));
  const err = (m) => { const e = $("#cerr", b); if (e) { e.textContent = m ? trs(m) : ""; e.hidden = !m; } };
  const warn = () => { const w = $("#cwarn", b), p = num("cpn"); if (!w) return; const msg = p > 50 ? tr("More than half of your money in one coin: one bad coin can wipe out most of it.") : ""; w.textContent = msg; w.hidden = !msg; };
  const fill = (r) => { if (!$("#cpn", b)) return; $("#cpr", b).value = Math.round(r.pct * 100); $("#cpn", b).value = shown(r.pct); $("#cmc", b).value = r.coins; $("#cds", b).value = shown(r.stop); $("#csl", b).value = shown(r.loss); $("#ctp", b).value = shown(r.tp); warn(); err(""); };
  const show = (k) => { E.risk !== k && (E.risk = k); $$("#risk button", b).forEach((y) => y.setAttribute("aria-pressed", y.dataset.r === k)); $$(".risk__lines li", b).forEach((li) => li.toggleAttribute("aria-current", li.dataset.k === k));
    const cust = k === "custom", n = $("#rnums", b); if (n) { n.hidden = cust; if (!cust && E.RISK[k]) n.innerHTML = riskNums(k); } const c = $("#cust", b); if (c) c.hidden = !cust; V.pill(); };
  /* the numbers as the daemon expects them (fractions); null = leave out (back to the default) */
  const body = () => { const p = num("cpn"), mc = num("cmc"), ds = num("cds"), sl = num("csl"), tp = num("ctp");
    if (![p, mc, ds, sl, tp].every(isFinite)) return { error: tr("Type numbers in every field") };
    return { body: { level: "custom", pct: p / 100, maxCoins: Math.round(mc), dailyStopPct: ds / 100, stopLossPct: sl / 100, takeProfitPct: tp / 100 } }; };
  const save = async () => { const o = body(); if (o.error) return err(o.error); const r = await E.setRisk(o.body); if (!r.ok) return err(r.error); err(""); cb && cb(); };
  let timer = null;
  const later = () => { warn(); clearTimeout(timer); const o = body(); if (o.error) return; timer = setTimeout(() => { timer = null; save(); }, 700); pending = { flush: async () => { if (timer) { clearTimeout(timer); timer = null; await save(); } } }; };
  $$("#risk button", b).forEach((x) => x.onclick = async () => {
    const k = x.dataset.r, prev = E.risk;
    if (k === "custom") {                                    /* start from the quick pick you were on, then edit */
      const from = E.RISK[prev] || E.RISK.custom; show(k); fill(from);
      const o = body(); if (!o.error) { const r = await E.setRisk(o.body); if (!r.ok) err(r.error); }
    } else { show(k); const r = E.RISK[k]; if (r) fill(r); }
    cb && cb(); });
  const cpn = $("#cpn", b), cpr = $("#cpr", b);
  if (cpn) {
    cpr.oninput = () => { cpn.value = String(cpr.value).replace(".", dec()); later(); };
    cpn.oninput = () => { const v = num("cpn"); if (isFinite(v)) cpr.value = Math.max(1, Math.min(100, Math.round(v))); later(); };
    ["cmc", "cds", "csl", "ctp"].forEach((id) => { $("#" + id, b).oninput = later; });
    warn();
  }
};

/* ═════════════ CONTROL ═════════════ */
F.pause = () => { E.paused = true; E.emit("mgr"); toast(tr("Paused. Your open coins are still watched.")); };
F.resume = () => { E.paused = false; E.emit("mgr"); toast(tr("Agents are running again.")); };
F.control = () => sheet.open({ title: tr("Control"), body: `${riskPicker()}<p class="hint">${tr("The rest of your money stays in cash. A change counts from the next buy; going down a level sells nothing.")}</p><p class="hint hint--sm">${tr("Your agents trade 24 h with these limits, even when you are not looking.")}</p>`,
  foot: primary("ok", tr("Done")), mount: (b) => { wireRisk(b); on(b, "ok", async () => { await riskFlush(); sheet.close(); }); } });

/* ═════════════ HISTORY ═════════════ */
F.stats = () => {
  const d = V.statsData();
  sheet.open({ title: tr("Your results"), body: d.rate === undefined ? `<p class="lead">${tr("No data yet. After 10 trades you will see how you are doing here.")}</p><div class="costs">${kv(tr("Trades"), tr("{n} of 10", { n: d.n }))}</div>` :
    `<div class="receipt">${kv(tr("Winners"), tr("{wins} of {n} · {pct}", { wins: d.wins, n: d.n, pct: A.pw(d.rate) }))}${kv(tr("Losers"), d.losses)}${kv(tr("Net after costs"), delta(d.net, A.susd(d.net)))}${kv(tr("Best trade"), `${d.best.coin.t} ${A.susd(d.best.usd)}`)}${kv(tr("Worst trade"), `${d.worst.coin.t} ${A.susd(d.worst.usd)}`)}${kv(tr("Possible scams"), d.rugs)}</div><p class="hint">${tr("To cover costs you need to win {pct} on average per buy.", { pct: A.pct(0.06, 0) })}</p><p class="hint hint--sm">${tr("Last 30 days, in dollars on your money. Includes market fees.")}</p>`, foot: second("ok", tr("Close")), mount: (b) => on(b, "ok", sheet.close) });
};

F.how = () => sheet.open({ title: tr("How it works"), back: F.help, body: `<ol class="how how--wide"><li><b>1</b><span>${tr("A big trader calls a coin and the Buyer agent buys a small part.")}</span></li><li><b>2</b><span>${tr("The Seller agents watch it and sell when there is a profit.")}</span></li><li><b>3</b><span>${tr("You choose the risk and can Pause or Sell all whenever you want.")}</span></li></ol><p class="hint">${tr("The big traders come from your list (Advanced settings). Every computer trades on its own.")}</p><p class="hint hint--sm">${tr("A callout is when a big trader buys a coin. The AI can make mistakes sometimes.")}</p>` });

PF.ui = { primary, second, sell, text, on, done, steps, usd, riskPicker, wireRisk, riskFlush };
})();
