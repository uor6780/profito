/* M3 · sheets-m3.js — Advanced settings fully wired: language, traders, strategy, AI key + model, connection, usage cap, activity log, config folder.
 * Loaded after sheets-money.js: it replaces F.adv, F.rpc, F.logs, F.usage, F.traders, F.traderEdit and adds F.strategy, F.ai, F.language.
 * Plain English first (all text goes through tr()); the technical names (RPC, rug, holder, trailing stop, Token-2022...) live only inside the "Advanced" expanders.
 * The AI key is write-only: it is sent once and never read back. Nothing here stores secrets in the page. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv, avatarImg } = PF;
const { primary, second, sell, text, on, usd } = PF.ui;
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const num = (n, d = 2) => (+n || 0).toLocaleString(PFI18N.fmt.locale, { maximumFractionDigits: d });
const errBox = () => `<p class="err" id="err" hidden></p>`;
const showErr = (b, m) => { const e = $("#err", b); if (e) { e.textContent = m; e.hidden = !m; } };
const loading = (title) => sheet.open({ title, body: `<p class="hint">${tr("One moment…")}</p>` });
const sw = (id, on_, label) => `<label class="sw"><input type="checkbox" id="${id}" ${on_ ? "checked" : ""} aria-label="${esc(label)}"></label>`;
const copy = (t, msg) => { try { navigator.clipboard.writeText(t).then(() => toast(msg || tr("Copied")), () => toast(tr("Could not copy"))); } catch (_) { toast(tr("Could not copy")); } };
const short = (a) => (a ? a.slice(0, 4) + "…" + a.slice(-4) : "");
const get = (p) => E.api("GET", p), post = (p, b) => E.api("POST", p, b);
const adv = (inner, title = tr("Advanced")) => `<details class="adv"><summary>${title}</summary><div class="adv__in">${inner}</div></details>`;
const decComma = (v) => String(v).replace(".", PFI18N.fmt.dec);

/* ───────── Language picker (the choice is saved in profito.toml; the page reloads in the new language) ───────── */
F.language = async () => {
  loading(tr("Language"));
  const r = await get("/api/lang");
  const d = r.ok ? r.data : { language: PFI18N.lang, available: [{ code: "en", name: "English" }] };
  const list = (d.available && d.available.length ? d.available : [{ code: "en", name: "English" }]);
  const cur = PFI18N.lang;
  sheet.open({ title: tr("Language"), back: F.adv, body: `<p class="hint">${tr("English is the default. Pick another language and the whole app switches to it.")}</p>
    <div class="list-rows" role="radiogroup" aria-label="${esc(tr("Language"))}">${list.map((l) => `<button class="lrow lrow--chev" role="radio" aria-checked="${l.code === cur}" data-l="${esc(l.code)}"><span>${esc(l.name || l.code)}<small>${esc(l.code)}</small></span><span>${l.code === cur ? "✓" : ""}</span></button>`).join("")}</div>${errBox()}
    <p class="hint hint--sm">${tr("To add a language, put one JSON file in the ui/i18n folder (copy en.json and translate the values).")}</p>`,
    mount: (b) => $$("[data-l]", b).forEach((x) => x.onclick = async () => { const code = x.dataset.l; if (code === cur) return; const rr = await PFI18N.set(E.api, code); if (!rr.ok) showErr(b, rr.error); }) });
};

/* ───────── Advanced settings (hub) ───────── */
F.adv = async () => {
  loading(tr("Advanced settings"));
  const [r, c, ai, u, ap, rm, lg] = await Promise.all([get("/api/settings"), get("/api/callers"), get("/api/ai"), get("/api/usage"), get("/api/app"), PF.REMOTE ? Promise.resolve({ ok: false }) : get("/api/remote"), get("/api/lang")]);
  const app = ap.ok ? ap.data : { desktop: false };
  if (!r.ok) return toast(trs(r.error));
  const s = r.data, L = s.limits, lv = s.mode === "live", rk = E.RISK[E.risk];
  const cd = c.ok ? c.data : null, a = ai.ok ? ai.data : null, R = rm.ok ? rm.data : null;
  const lname = (() => { const l = lg.ok && (lg.data.available || []).find((x) => x.code === PFI18N.lang); return l ? l.name : PFI18N.lang; })();
  const riskPct = rk ? A.pw(rk.pct) : "";
  sheet.open({ title: tr("Advanced settings"), body: `
    <div class="sec-t">${tr("Money")}</div><div class="list-rows"><div class="lrow"><span>${lv ? tr("Real money") : tr("Paper mode")}<small>${lv ? tr("The agents trade with the USDC in your wallet") : tr("Simulated money: nothing is sent to the blockchain")}</small></span>${lv ? `<button class="link" id="topaper">${tr("Back to paper")}</button>` : `<button class="link" id="tolive">${tr("Turn on real money…")}</button>`}</div></div>
    <div class="sec-t">${tr("Risk")}</div><div class="list-rows"><button class="lrow lrow--chev" data-g="control"><span>${tr("Level: {name}", { name: esc(rk ? tr(rk.name) : "") })}<small>${tr("{pct} of your money per buy · change it in Control", { pct: riskPct })}</small></span><span></span></button></div>
    <div class="sec-t">${tr("Who it follows")}</div><div class="list-rows"><button class="lrow lrow--chev" data-g="traders"><span>${tr("Traders you follow")}<small>${cd ? tr("{on} active · you follow {n}", { on: cd.enabled, n: cd.followed }) + (cd.instant ? " · " + tr("instant alerts") : "") : ""}</small></span><span></span></button></div>
    <div class="sec-t">${tr("Strategy")}</div><div class="list-rows"><button class="lrow lrow--chev" data-g="strategy"><span>${tr("When to sell and how to avoid scams")}<small>${tr("Target gain, max loss, waiting time…")}</small></span><span></span></button></div>
    <div class="sec-t">${tr("Artificial intelligence")}</div><div class="list-rows"><button class="lrow lrow--chev" data-g="ai"><span>${tr("AI that decides the buys")}<small>${a ? (a.hasKey ? tr("Key saved · {model}", { model: esc(a.model) }) : tr("No key: a fixed rule decides")) : ""}</small></span><span></span></button></div>
    <div class="sec-t">${tr("Language")}</div><div class="list-rows"><button class="lrow lrow--chev" data-g="language"><span>${tr("Language")}<small>${esc(lname)}</small></span><span></span></button></div>
    ${R ? `<div class="sec-t">${tr("Phone")}</div><div class="list-rows"><div class="lrow"><span>${tr("Control from your phone")}<small>${R.enabled ? (R.devices.length ? tr("On · {n}", { n: R.devices.length === 1 ? tr("1 phone connected") : tr("{n} phones connected", { n: R.devices.length }) }) : tr("On: this computer accepts phones on your Wi-Fi")) : tr("Off: this computer does not accept phones")}</small></span>${sw("remsw", R.enabled, tr("Control from your phone"))}</div></div>` : ""}
    <div class="sec-t">${tr("Connection")}</div><div class="list-rows"><div class="lrow"><span>${tr("Solana connection")}<small>${s.rpcDefault ? tr("Free public server (a bit slower)") : tr("Your own server")}</small></span><button class="link" id="rpc">${tr("Change")}</button></div></div>
    ${app.desktop ? `<div class="sec-t">${tr("App")}</div><div class="list-rows"><div class="lrow"><span>${tr("Open at login")}<small>${tr("Profito keeps running in the background with the menu bar icon, even if you close the window")}</small></span>${sw("auto", app.autostart, tr("Open at login"))}</div>${kv(tr("Version"), esc(app.version))}</div>` : ""}
    <div class="sec-t">${tr("Files")}</div><div class="list-rows"><div class="lrow"><span>${tr("Settings folder")}<small>${tr("Changes apply without restarting")}</small></span><button class="link" id="open">${tr("Open folder")}</button></div><button class="lrow lrow--chev" data-g="logs"><span>${tr("Activity log")}</span><span></span></button></div>
    ${adv(`<div class="sec-t">${tr("Real-money limits (in profito.toml)")}</div><div class="list-rows">${kv(tr("Max per buy"), usd(L.maxUsdPerBuy, 0))}${kv(tr("Max SOL per transaction"), num(L.maxSolPerTx, 4))}${kv(tr("Price slippage (buy / sell)"), `${num(L.buySlippageBps / 100)} % / ${num(L.sellSlippageBps / 100)} %`)}${kv(tr("Max price impact"), A.pw(L.maxPriceImpact))}${kv(tr("SOL kept for fees"), num(L.minSolReserve, 4))}</div>
      <div class="sec-t">${tr("Server")}</div><div class="list-rows">${kv("RPC", esc(s.rpcHost))}${s.wsHost ? kv("WebSocket", esc(s.wsHost)) : ""}</div>`)}`,
    mount: (b) => {
      const au = $("#auto", b); if (au) au.onchange = async () => { const r = await post("/api/app/autostart", { enabled: au.checked }); if (!r.ok) { au.checked = !au.checked; toast(trs(r.error)); } else toast(au.checked ? tr("It will open at login") : tr("It will no longer open at login")); };
      const rs = $("#remsw", b); if (rs) rs.onchange = async () => { const want = rs.checked, r = await post("/api/remote/enable", { enabled: want }); if (!r.ok || (r.data && r.data.error)) { rs.checked = !want; return toast(trs(r.error || r.data.error)); } PF.refreshPhones && PF.refreshPhones(); toast(want ? tr("Phone control on: use Connect phone to pair one") : tr("Phone control off: this computer no longer accepts phones")); F.adv(); };
      on(b, "rpc", F.rpc); on(b, "tolive", () => F.liveConfirm(s)); on(b, "topaper", () => F.paperConfirm());
      on(b, "open", async () => { const r = await post("/api/open_config", {}); toast(r.ok ? tr("Folder: {path}", { path: r.data.path }) : trs(r.error)); });
      $$("[data-g]", b).forEach((x) => x.onclick = () => ({ traders: () => F.traders(), strategy: F.strategy, ai: F.ai, control: F.control, logs: F.logs, language: F.language })[x.dataset.g]());
    } });
};

/* ───────── Solana connection ───────── */
F.rpc = async () => {
  const r = await get("/api/settings"); const s = r.data || {};
  sheet.open({ title: tr("Solana connection"), back: F.adv, body: `
    <p class="lead">${s.rpcDefault ? tr("You use a free public server now. It works, but it is a bit slow: trader alerts arrive a few seconds late.") : tr("You use your own Solana server: alerts arrive almost instantly.")}</p>
    <p class="hint hint--sm">${tr("To go faster you can use your own server (for example the free Helius plan, no card needed). Addresses often include a private key: Profito does not show it or save it in the log.")}</p>
    ${adv(`<div class="field"><label class="field__label" for="ep">${tr("RPC server (https://…)")}</label><input class="input" id="ep" placeholder="${s.rpcDefault ? esc(tr("Automatic: {host}", { host: s.rpcHost || "" })) : esc(s.rpcHost || "")}" autocomplete="off" spellcheck="false"></div>
    <div class="field"><label class="field__label" for="ws">${tr("WebSocket (wss://…, optional)")}</label><input class="input" id="ws" placeholder="${s.wsHost ? esc(s.wsHost) : esc(tr("empty: worked out from the RPC if it is Helius"))}" autocomplete="off" spellcheck="false"></div>${errBox()}`)}`,
    foot: `${primary("ok", tr("Save"))}${s.rpcDefault ? "" : text("def", tr("Back to the free public server"))}`,
    mount: (b) => {
      const save = async (body) => { const r = await post("/api/settings", body); if (!r.ok) { const d = $("details", b); if (d) d.open = true; return showErr(b, trs(r.error)); } toast(tr("Saved")); F.adv(); };
      on(b, "ok", () => { const body = {}, e = $("#ep", b).value.trim(), w = $("#ws", b).value.trim(); if (e) body.rpcUrl = e; if (w) body.wsUrl = w; if (!e && !w) { const d = $("details", b); if (d) d.open = true; return showErr(b, tr("Open “Advanced” and type an address")); } save(body); });
      on(b, "def", () => save({ rpcUrl: "", wsUrl: "" }));
    } });
};

/* ───────── Activity log: what the agents did, in plain words ───────── */
const hhmm = (ts) => new Date(ts).toLocaleTimeString(PFI18N.fmt.locale, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
const money = (n) => A.usd(Math.abs(n), 2);
const who = (a) => ({ buyer: tr("Buy"), m1: tr("Sell 1"), m2: tr("Sell 2") }[a] || a);
const plain = (r) => { const c = r.coin && r.coin.t, tn = r.trader && r.trader.handle;
  switch (r.kind) {
    case "buy": return tn ? tr("Bought {coin} for {amount} after a callout from {trader}.", { coin: c, amount: money(r.amount), trader: tn }) : tr("Bought {coin} for {amount}.", { coin: c, amount: money(r.amount) });
    case "handoff": return tr("Handed {coin} to Seller agent {to}.", { coin: c, to: r.to });
    case "take": return tr("The Seller agent takes {coin}.", { coin: c });
    case "transfer": return tr("Seller agent {to} takes {coin} from Seller agent {from}.", { to: r.to || "", coin: c, from: r.from });
    case "sell": return `${tr("Sold {coin}: {amount} ({pct}).", { coin: c, amount: A.susd(r.amount, 2), pct: A.pct(r.pnl) })} ${r.sub ? trs(r.sub) : ""}`.trim();
    case "rug": return tr("Possible scam in {coin}: sold right away ({amount}).", { coin: c, amount: A.susd(r.amount, 2) });
    case "info": return `${r.title ? trs(r.title) : tr("Notice")}${r.sub ? ": " + trs(r.sub) : ""}`;
    default: return null; } };
F.logs = async () => {
  const paused = (r) => r.kind === "info" && (/^(Paused|En pausa)$/.test(r.title || "") || (/^(Not buying|No compra) /.test(r.title || "") && /paus/i.test(r.sub || "")));
  const lines = []; let lastP = false;
  E.feed.filter((r) => r.kind !== "watch").slice(0, 160).forEach((r) => { if (paused(r)) { if (!lastP) lines.push([hhmm(r.ts), who(r.agent), tr("Paused: not buying anything new until you resume.")]); lastP = true; return; } lastP = false; const m = plain(r); if (m) lines.push([hhmm(r.ts), who(r.agent), m]); });
  sheet.open({ title: tr("Activity log"), back: F.adv, body: lines.length ? `<ul class="logs">${lines.map(([t, a, m]) => `<li><time>${esc(t)}</time><b>${esc(a)}</b><span>${esc(m)}</span></li>`).join("")}</ul>` : `<p class="hint">${tr("No activity yet. When a trader calls a coin, you will see it here.")}</p>`,
    foot: second("cp", tr("Copy")), mount: (b) => {
      on(b, "cp", () => copy(lines.map((l) => l.join(" · ")).join("\n"), tr("Log copied")));
      const body = $(".sheet__body", b), d = document.createElement("details"); d.className = "adv"; d.innerHTML = `<summary>${tr("Advanced: technical log of the program")}</summary><div class="adv__in"><p class="hint hint--sm">${tr("The program's own messages, in English, useful if something fails.")}</p><ul class="logs" id="tech"></ul></div>`; body.append(d);
      d.addEventListener("toggle", async () => { if (!d.open || d.dataset.loaded) return; d.dataset.loaded = "1"; const r = await get("/api/logs?n=200"); const ul = $("#tech", d);
        ul.innerHTML = r.ok && r.data.lines.length ? r.data.lines.map((l) => `<li class="tech"><span>${esc(l)}</span></li>`).join("") : `<li class="tech"><span>${r.ok ? tr("No messages.") : esc(trs(r.error))}</span></li>`; });
    } });
};

/* ───────── Traders ───────── */
const traderLine = (t) => `${t.placeholder ? tr("placeholder") + " · " : ""}${esc(short(t.address))} · ${esc(t.crit)}${t.followed ? " · " + tr("you follow") : ""}`;
const countLine = (d) => tr("{on} active · you follow {n}.", { on: d.enabled, n: d.followed });
F.traders = async (keep) => {
  const body0 = keep && $(".sheet__body", sheet.box), top = body0 ? body0.scrollTop : 0;
  if (!keep) loading(tr("Traders you follow"));
  const r = await get("/api/callers"); if (!r.ok) return toast(trs(r.error));
  const d = r.data; F._callers = d.callers;
  sheet.open({ title: tr("Traders you follow"), back: F.adv, body: `
    <p class="hint hint--sm"><b id="cnt">${countLine(d)}</b> ${tr("With diversity on, each install follows only some of them, so thousands of users do not all buy the same thing at once.")} ${d.source === "wallets" ? "" : tr("Current source: {source} (no real wallets are read).", { source: esc(d.source) })}</p>
    <div class="list-rows">${d.callers.map((t) => `<div class="lrow lrow--trader"><button class="trader" data-e="${esc(t.id)}">${avatarImg(t)}<span><b>${esc(t.handle)}</b><small>${traderLine(t)}</small></span></button>${sw("tw_" + t.id, t.enabled, t.handle)}</div>`).join("")}</div>`,
    foot: primary("add", tr("Add wallet")),
    mount: (b) => {
      on(b, "add", () => F.traderEdit(null));
      $$("[data-e]", b).forEach((x) => x.onclick = () => F.traderEdit(x.dataset.e));
      $$("input[type=checkbox]", b).forEach((x) => x.onchange = async () => { const id = x.id.slice(3), want = x.checked, t = d.callers.find((c) => c.id === id);
        const rr = await post("/api/callers", { action: "toggle", id, enabled: want }); if (!rr.ok) { x.checked = !want; return toast(trs(rr.error)); }
        const r2 = await get("/api/callers"); if (r2.ok) { F._callers = r2.data.callers; const cnt = $("#cnt", sheet.box); if (cnt) cnt.textContent = countLine(r2.data);
          r2.data.callers.forEach((c) => { const row = $(`#tw_${CSS.escape(c.id)}`, sheet.box); if (row) { const sm = row.closest(".lrow").querySelector("small"); if (sm) sm.innerHTML = traderLine(c); } }); }
        const nm = t ? t.handle : tr("Trader");
        toast((want ? tr("{name} turned on", { name: nm }) : tr("{name} turned off", { name: nm })) + (r2.ok ? " · " + tr("you follow {n}", { n: r2.data.followed }) : ""), 3600, { label: tr("Undo"), fn: async () => { const u = await post("/api/callers", { action: "toggle", id, enabled: !want }); if (!u.ok) return toast(trs(u.error)); F.traders(true); } }); });
      if (top) b.querySelector(".sheet__body").scrollTop = top;
    } });
  if (top) $(".sheet__body", sheet.box).scrollTop = top;
};
F.traderEdit = (id) => {
  const t = (F._callers || []).find((c) => c.id === id);
  sheet.open({ title: t ? tr("Edit wallet") : tr("Add wallet"), back: () => F.traders(), body: `
    ${t ? `<div class="coinrow">${avatarImg(t)}<div><b>${esc(t.handle)}</b><small>${esc(short(t.address))}</small></div></div>` : ""}
    ${t && t.why ? `<p class="hint hint--sm">${esc(t.why)}${t.source ? ` <a class="link" href="${esc(t.source)}" target="_blank" rel="noopener noreferrer">${tr("source")}</a>` : ""}</p>` : ""}
    <div class="field"><label class="field__label" for="th">${tr("Name or public @handle")}</label><input class="input" id="th" value="${esc(t ? t.handle : "")}" maxlength="40" autocomplete="off"></div>
    <div class="field"><label class="field__label" for="ta">${tr("Wallet address (Solana)")}</label><input class="input" id="ta" value="${esc(t ? t.address : "")}" autocomplete="off" spellcheck="false"></div>
    <div class="field"><label class="field__label" for="tc">${tr("Why they count")}</label><input class="input" id="tc" value="${esc(t ? t.crit : "")}" maxlength="120" autocomplete="off"></div>${errBox()}
    <p class="hint hint--sm">${tr("Public identifiers only: never real names guessed from a wallet. A profitable past does not guarantee anything.")}</p>`,
    foot: `${primary("ok", t ? tr("Save") : tr("Add"))}${t ? text("rm", tr("Remove from the list"), "textbtn--down") : ""}`,
    mount: (b) => {
      on(b, "ok", async () => { const rr = await post("/api/callers", { action: "upsert", id: t ? t.id : undefined, handle: $("#th", b).value, address: $("#ta", b).value, crit: $("#tc", b).value || undefined }); if (!rr.ok) return showErr(b, trs(rr.error)); toast(t ? tr("Saved") : tr("Wallet added")); F.traders(); });
      on(b, "rm", () => confirmRemove(t));
    } });
};
/* removing a trader (even a built-in one) asks first */
const confirmRemove = (t) => sheet.open({ title: tr("Remove from the list"), back: () => F.traderEdit(t.id), body: `<div class="coinrow">${avatarImg(t)}<div><b>${esc(t.handle)}</b><small>${esc(short(t.address))}</small></div></div><p class="lead">${tr("Remove {name} from your list? You will stop getting their callouts. If you only want to pause them, use the switch.", { name: `<b>${esc(t.handle)}</b>` })}</p>${errBox()}`,
  foot: `${sell("go", tr("Remove"))}${text("no", tr("Better not"))}`, mount: (b) => { on(b, "no", () => F.traderEdit(t.id));
    on(b, "go", async () => { const rr = await post("/api/callers", { action: "remove", id: t.id }); if (!rr.ok) return showErr(b, trs(rr.error)); toast(tr("{name} removed from the list", { name: t.handle })); F.traders(); }); } });

/* ───────── Strategy (plain first, technical names under "Advanced") ───────── */
/* [group, key, label, unit, display multiplier, decimals, optional] */
const BASIC = () => [
  [tr("When to sell"), [["risk", "takeProfitPct", tr("Sell when it gains"), "%", 100, 1], ["risk", "stopLossPct", tr("Sell if I lose (empty = follows your risk)"), "%", 100, 1, true], ["risk", "maxHoldSecs", tr("Sell if it does not move in"), tr("min"), 1 / 60, 0]]]];
const ADV = () => [
  [tr("Protect gains (trailing stop)"), [["risk", "trailingArmPct", tr("Start protecting when it rises"), "%", 100, 1], ["risk", "trailingPct", tr("Sell if it falls from its high by"), "%", 100, 1]]],
  [tr("Which coins it buys"), [["risk", "minLiquidityUsd", tr("Minimum money in the coin's pool (liquidity)"), "$", 1, 0], ["risk", "minAgeSecs", tr("Minimum age of the coin"), "s", 1, 0], ["callouts", "minBuyUsd", tr("Minimum trader buy that counts"), "$", 1, 0], ["callouts", "maxTokenAgeHours", tr("Maximum age of the coin"), "h", 1, 1]]],
  [tr("Scam detector (rug pull)"), [["rug", "dropPct", tr("Sudden price drop"), "%", 100, 1], ["rug", "windowSecs", tr("…in less than"), "s", 1, 0], ["rug", "liquidityDropPct", tr("Or loss of the coin's pool"), "%", 100, 1], ["antirug", "maxTopHolderPct", tr("One owner cannot hold more than (top holder)"), "%", 100, 1], ["antirug", "maxTop10Pct", tr("The 10 biggest owners, more than"), "%", 100, 1]]],
  [tr("Avoid copying the crowd (diversity)"), [["diversity", "subsetPct", tr("Share of the traders you follow"), "%", 100, 0], ["diversity", "minCallers", tr("Minimum traders"), "", 1, 0], ["diversity", "entryDelayMaxSecs", tr("Maximum random delay"), "s", 1, 1], ["diversity", "sizeJitterPct", tr("Random size variation"), "%", 100, 1]]]];
const BOOL_BASIC = () => [["antirug", "enabled", tr("Check the coin before buying")], ["antirug", "requireNoMintAuthority", tr("Reject if the creator can mint more coins")], ["antirug", "requireNoFreezeAuthority", tr("Reject if the creator can freeze your balance")]];
const BOOL_ADV = () => [["antirug", "blockRiskyExtensions", tr("Reject risky extensions (Token-2022)")], ["antirug", "failOpen", tr("If it cannot be checked, buy anyway (fail-open)")], ["diversity", "enabled", tr("Diversity on")]];
const STRAT_INT = ["maxHoldSecs", "minAgeSecs", "windowSecs", "minCallers"];
F.strategy = async () => {
  loading(tr("Strategy"));
  const r = await get("/api/strategy"); if (!r.ok) return toast(trs(r.error));
  const d = r.data;
  const rows = (list) => list.map(([t, rs]) => `<div class="sec-t">${t}</div><div class="list-rows">${rs.map(([g, k, label, unit, mult, dec, opt]) => { const v = d[g][k]; const shown = v == null || (opt && d.risk.stopLossIsDefault) ? "" : decComma(+(v * mult).toFixed(dec)); return `<div class="lrow"><label for="f_${g}_${k}">${label}</label><span class="numin"><input class="input input--s" id="f_${g}_${k}" data-g="${g}" data-k="${k}" data-m="${mult}" data-opt="${opt ? 1 : 0}" inputmode="decimal" value="${shown}" placeholder="${opt ? esc(tr("auto")) : ""}"><em>${unit}</em></span></div>`; }).join("")}</div>`).join("");
  const bools = (list) => `<div class="list-rows">${list.map(([g, k, label]) => `<div class="lrow"><span>${label}</span>${sw(`b_${g}_${k}`, d[g][k], label)}</div>`).join("")}</div>`;
  sheet.open({ title: tr("When to sell and avoid scams"), back: F.adv, body: rows(BASIC()) + `<div class="sec-t">${tr("Before buying")}</div>${bools(BOOL_BASIC())}${errBox()}
    ${adv(rows(ADV()) + `<div class="sec-t">${tr("Technical switches")}</div>${bools(BOOL_ADV())}`, tr("Advanced"))}
    <p class="hint hint--sm">${tr("Saved in profito.toml (your comments are kept) and applied right away. The real-money limits are not changed from here.")}</p>`,
    foot: primary("ok", tr("Save")),
    mount: (b) => on(b, "ok", async () => {
      const body = {};
      for (const x of $$("input[data-k]", b)) { const raw = x.value.trim().replace(",", "."); const g = x.dataset.g; body[g] = body[g] || {};
        if (raw === "") { if (x.dataset.opt === "1") body[g][x.dataset.k] = null; continue; }
        const n = parseFloat(raw); if (!isFinite(n) || n < 0) { const dt = $("details", b); if (dt) dt.open = true; return showErr(b, tr("Check the numbers: {field}", { field: (x.closest(".lrow").querySelector("label") || {}).textContent })); }
        const v = n / +x.dataset.m; body[g][x.dataset.k] = STRAT_INT.includes(x.dataset.k) ? Math.round(v) : v; }
      for (const x of $$("input[id^=b_]", b)) { const [, g, k] = x.id.split("_"); (body[g] = body[g] || {})[k] = x.checked; }
      const rr = await post("/api/strategy", body); if (!rr.ok) return showErr(b, trs(rr.error)); toast(tr("Saved")); F.adv();
    }) });
};
F.strategy.sections = { BASIC, ADV };

/* ───────── AI: key (write-only) + model ───────── */
F.ai = async () => {
  loading(tr("Artificial intelligence"));
  const r = await get("/api/ai"); if (!r.ok) return toast(trs(r.error));
  const d = r.data, where = { env: tr("environment variable"), keychain: tr("system keychain"), file: tr("encrypted file") }[d.keySource] || d.keySource;
  sheet.open({ title: tr("AI that decides (optional)"), back: F.adv, body: `
    <p class="lead">${d.hasKey ? tr("Key saved ({where}). For safety it is never shown again.", { where: esc(where) }) : tr("No key: the Buyer agent uses a fixed rule. It is free and it works.")}</p>
    <div class="field"><label class="field__label" for="k">${d.hasKey ? tr("Change the Typesafe key") : tr("Paste your Typesafe key")}</label><input class="input" id="k" type="password" autocomplete="off" spellcheck="false" placeholder="${d.hasKey ? "••••••••" : ""}"></div>
    <div class="field"><label class="field__label" for="m">${tr("Model")}</label><select class="input" id="m">${d.models.map((m) => `<option ${m === d.model ? "selected" : ""}>${esc(m)}</option>`).join("")}</select></div>${errBox()}
    <p class="hint hint--sm">${tr("The key is saved in {where}, never in profito.toml or the log. The variable {env} also works.", { where: d.storage === "keychain" ? tr("your system keychain") : tr("this computer's encrypted file"), env: esc(d.envVar) })}</p>
    <p class="hint hint--sm">${tr("The AI can make mistakes sometimes.")}</p>`,
    foot: `${primary("ok", tr("Save"))}${d.keySource && d.keySource !== "env" ? text("forget", tr("Forget the key"), "textbtn--down") : ""}`,
    mount: (b) => {
      on(b, "ok", async () => { const k = $("#k", b).value.trim(), m = $("#m", b).value;
        if (k) { const rr = await post("/api/ai/key", { key: k }); $("#k", b).value = ""; if (!rr.ok) return showErr(b, trs(rr.error)); if (rr.data.warning) toast(trs(rr.data.warning)); }
        if (m && m !== d.model) { const rr = await post("/api/ai/model", { model: m }); if (!rr.ok) return showErr(b, trs(rr.error)); }
        toast(tr("Saved")); F.adv(); });
      on(b, "forget", async () => { const rr = await post("/api/ai/key", { key: "" }); if (!rr.ok) return showErr(b, trs(rr.error)); toast(tr("Key forgotten")); F.adv(); });
    } });
};

/* ───────── Usage + monthly cap (opened from the avatar menu: no back arrow) ───────── */
F.usage = async () => {
  loading(tr("Usage"));
  const r = await get("/api/usage"); if (!r.ok) return toast(trs(r.error));
  const u = r.data.usage, price = r.data.aiPricePerMillion;
  sheet.open({ title: tr("Usage this month"), body: `
    <p class="lead">${tr("Profito: $0. AI: your Typesafe key, usually under $1 a month, or free without AI. Solana network about $0.001 per trade plus the pool fee.")}</p>
    <div class="list-rows">${kv(tr("AI (Typesafe)"), tr("{cost} · {calls} calls · {tokens} tokens", { cost: usd(u.aiUsd, 4), calls: u.aiCalls, tokens: num(u.aiInputTokens, 0) }))}${u.rpcPaid ? kv(tr("Solana server (paid)"), tr("{n} calls", { n: num(u.rpcCalls, 0) }) + (u.rpcPriced ? " · " + usd(u.rpcUsd, 4) : "")) : kv(tr("Solana server"), tr("{n} calls (public, free)", { n: num(u.rpcCalls, 0) }))}${kv(tr("Total"), usd(u.totalUsd, 4))}</div>
    <p class="hint hint--sm">${tr("AI is counted at ${price} per million input tokens (estimate).", { price: num(price, 3) })}</p>
    <div class="field"><label class="field__label" for="cap">${tr("Monthly AI spending limit ($, empty = no limit)")}</label><input class="input" id="cap" inputmode="decimal" value="${u.capUsd ? decComma(u.capUsd) : ""}" autocomplete="off"></div>${errBox()}
    <p class="hint hint--sm">${u.blocked ? `<b>${tr("Limit reached: the AI is paused and a fixed rule decides.")}</b> ` : ""}${tr("When the limit is reached the AI pauses and a fixed rule decides. It comes back next month or when you raise the limit.")}</p>`,
    foot: primary("ok", tr("Save limit")),
    mount: (b) => on(b, "ok", async () => { const raw = $("#cap", b).value.trim().replace(",", "."); const cap = raw === "" ? null : parseFloat(raw);
      if (cap !== null && (!isFinite(cap) || cap < 0)) return showErr(b, tr("Type a number"));
      const rr = await post("/api/usage/cap", { cap }); if (!rr.ok) return showErr(b, trs(rr.error)); toast(tr("Limit saved")); F.usage(); }) });
};
})();
