/* M2 · sheets-money.js — the sheets that touch the wallet and real money, wired to the daemon API (they were toasts and demos in M1).
 * Loaded after sheets*.js: it replaces F.setup (welcome / backup phrase / quiz / import), F.wallet, F.phrase, F.cash, F.withdraw, F.add,
 * F.sellAll, F.sellCoin, F.moves, F.trade, F.liveConfirm, F.paperConfirm. Secrets (the phrase) live only in a local variable
 * while a sheet shows them and the sheet is wiped when it closes. Nothing here is ever written to storage, console or URL. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv, delta, coinImg } = PF;
const { primary, second, sell, text, on, done, steps, usd } = PF.ui;

const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const short = (a) => (a ? a.slice(0, 4) + "…" + a.slice(-4) : "");
const num = (n, d = 4) => (+n || 0).toLocaleString(PFI18N.fmt.locale, { maximumFractionDigits: d });
const live = () => E.live();
const STORE = { keychain: tr("system keychain"), file: tr("encrypted file on this computer"), memory: tr("memory (temporary)") };
const PHRASE_ACK = "SHOW PHRASE", LIVE_ACK = "REAL MONEY";   /* typed confirmations: must equal the daemon constants (crates/profito-api/src/money_api.rs) */
const copy = (t, msg) => { try { navigator.clipboard.writeText(t).then(() => toast(msg || tr("Copied")), () => toast(tr("Could not copy"))); } catch (_) { toast(tr("Could not copy")); } };
const grid = (words) => `<ol class="words">${words.map((w, i) => `<li><i>${i + 1}</i><b>${esc(w)}</b></li>`).join("")}</ol>`;
const qrSvg = (qr) => { if (!qr || !qr.bits) return ""; const n = qr.size, q = 2; let r = "";
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (qr.bits[y * n + x] === "1") r += `<rect x="${x + q}" y="${y + q}" width="1.02" height="1.02"/>`;
  return `<svg class="qr" viewBox="0 0 ${n + 2 * q} ${n + 2 * q}" fill="#000" shape-rendering="crispEdges" role="img" aria-label="${tr("QR code of your address")}"><rect width="100%" height="100%" fill="#fff"/>${r}</svg>`; };
const passField = (id, label) => `<div class="field"><label class="field__label" for="${id}">${label}</label><input class="input" id="${id}" type="password" autocomplete="off" spellcheck="false"></div>`;
const errBox = () => `<p class="err" id="err" hidden></p>`;
const showErr = (b, m) => { const e = $("#err", b); if (e) { e.textContent = trs(m); e.hidden = !m; } };
const loading = (title, extra) => sheet.open({ title, body: `<p class="hint">${tr("One moment…")}</p>`, ...(extra || {}) });
const explorer = (sig) => `https://solscan.io/tx/${encodeURIComponent(sig)}`;
const link = (sig, t) => (sig ? `<a class="link" href="${explorer(sig)}" target="_blank" rel="noopener noreferrer">${t || tr("View the transaction")}</a>` : "");

/* the phrase must not stay in the page after its sheet closes */
new MutationObserver(() => { const r = $(".sheet-root"); if (r && r.dataset.open === "false") $$(".words, textarea, input[type=password]", sheet.box).forEach((x) => { if (x.tagName === "OL") x.innerHTML = ""; else x.value = ""; }); })
  .observe($(".sheet-root"), { attributes: true, attributeFilter: ["data-open"] });

let W = null;                                              /* last wallet status from the daemon */
const getWallet = async () => { const r = await E.api("GET", "/api/wallet"); if (r.ok) W = r.data; return W || { exists: false, unlocked: false }; };
const getMoney = async () => { const r = await E.api("GET", "/api/money"); if (r.ok) W = r.data.wallet; return r.ok ? r.data : null; };

/* ═════════════ first run: Welcome → backup phrase → quiz (or import) → AI info → add money ═════════════ */
let pend = null;                                           /* { words, quiz } between "create" and "confirm" */
const TOTAL = "4", stepOf = (i, n) => tr("{i} of {n}", { i, n });
F.setup = (step = 1, o = {}) => {
  if (step === 1) return welcome();
  if (step === "backup") return backup();
  if (step === "confirm") return confirmPhrase();
  if (step === "import") return importWallet();
  if (step === "ai") return aiStep();
  if (step === "cfg") return configuring();
  return F.add(true);
};
const keyline = () => `<div class="wallet"><span>${W && W.storage === "file" ? tr("Saved encrypted with your password") : tr("Saved in the system keychain")}</span><b>${tr("Only on this computer")}</b></div>`;

async function welcome() {
  const w = await getWallet();
  if (w.exists) return F.wallet();
  sheet.open({ title: tr("Welcome"), step: stepOf(1, TOTAL), body: `<div class="big big--hero"><img class="hero-logo" src="brand/tree-white.svg" alt=""><h3>Profito</h3><p>${tr("Free and open source. Your wallet, your money, your computer.")}</p></div>`,
    foot: `${primary("new", tr("Create wallet"))}${second("imp", tr("Import wallet"))}${text("paper", tr("Just try it with simulated money"))}${text("lang", tr("Language"))}`,
    mount: (b) => { on(b, "new", () => F.setup("backup")); on(b, "imp", () => F.setup("import")); on(b, "lang", () => F.language()); on(b, "paper", async () => { const r = await E.api("POST", "/api/setup/finish", {}); if (!r.ok) return toast(trs(r.error)); PF.finishSetup(); sheet.close(); toast(tr("Paper mode: simulated money. You can create your wallet whenever you like.")); }); } });
}
/* reload / × / menu: pick setup up where it was left (no wallet -> welcome; wallet -> step 3 "AI and data") */
F.setupResume = async () => {
  const w = await getWallet();
  if (!w.exists) return welcome();
  if (!w.unlocked && w.needsPassphrase) return F.unlock();
  F.setup("ai");
};
async function backup() {
  await getWallet(); loading(tr("Your backup phrase"), { step: stepOf(2, TOTAL) });
  const r = await E.api("POST", "/api/wallet/create");
  if (!r.ok) return sheet.open({ title: tr("Your backup phrase"), step: stepOf(2, TOTAL), body: `<p class="err">${esc(trs(r.error))}</p>`, foot: second("ok", tr("Close")), mount: (b) => on(b, "ok", sheet.close) });
  pend = r.data;
  sheet.open({ title: tr("Your backup phrase"), step: stepOf(2, TOTAL), body: `${grid(pend.words)}<p class="hint">${tr("Write it on paper, in order. Whoever has it has your money. Profito cannot recover it and will not show it again without asking you to confirm.")}</p>${keyline()}`,
    foot: primary("go", tr("I have saved it")), mount: (b) => on(b, "go", () => F.setup("confirm")) });
}
function confirmPhrase() {
  if (!pend) return backup();
  const pick = {}, needPass = W && W.needsPassphrase;
  sheet.open({ title: tr("Confirm it"), step: stepOf(2, TOTAL), back: () => F.setup("backup"),
    body: pend.quiz.map((q) => `<div class="ask"><span>${tr("Word {n}", { n: q.i + 1 })}</span><div class="chips" data-q="${q.i}">${q.options.map((w) => `<button class="fchip" data-w="${esc(w)}" aria-pressed="false">${esc(w)}</button>`).join("")}</div></div>`).join("")
      + (needPass ? passField("pp", tr("Password to encrypt the wallet (min. 8 characters)")) + `<p class="hint hint--sm">${tr("It will be asked every time you open Profito. If you forget it, your backup phrase still works.")}</p>` : "") + errBox(),
    foot: primary("go", tr("Continue"), "disabled"), mount: (b) => {
      const go = $("#go", b), ready = () => pend.quiz.every((q) => pick[q.i]) && (!needPass || ($("#pp", b).value || "").length >= 8); const upd = () => { go.disabled = !ready(); };
      $$("[data-q]", b).forEach((g) => $$(".fchip", g).forEach((x) => x.onclick = () => { pick[g.dataset.q] = x.dataset.w; $$(".fchip", g).forEach((y) => y.setAttribute("aria-pressed", y === x)); upd(); }));
      if (needPass) $("#pp", b).oninput = upd;
      go.onclick = async () => { go.disabled = true; go.textContent = tr("Saving…"); showErr(b, "");
        const r = await E.api("POST", "/api/wallet/confirm", { answers: pick, passphrase: needPass ? $("#pp", b).value : undefined });
        if (!r.ok) { go.textContent = tr("Continue"); go.disabled = false; return showErr(b, /palabra|word|respuesta|answer|incorrect/i.test(r.error || "") || r.status === 400 ? tr("One of the words is wrong. Check your backup phrase (back ‹) and choose again.") : r.error); }
        pend = null; W = r.data.wallet; F.setup("ai"); }; } });
}
function importWallet() {
  const needPass = W && W.needsPassphrase;
  sheet.open({ title: tr("Import wallet"), step: stepOf(2, TOTAL), back: () => F.setup(1),
    body: `<div class="field"><label class="field__label" for="ph">${tr("Backup phrase")}</label><textarea class="input input--area" id="ph" placeholder="${tr("12 words, separated by spaces")}" autocomplete="off" spellcheck="false"></textarea></div>`
      + (needPass ? passField("pp", tr("Password to encrypt the wallet (min. 8 characters)")) : "") + keyline() + `<p class="hint hint--sm">${tr("Use a wallet with little money. Profito trades with it without asking you for each trade.")}</p>` + errBox(),
    foot: primary("go", tr("Import"), "disabled"), mount: (b) => { const ph = $("#ph", b), go = $("#go", b);
      const chk = () => { go.disabled = ph.value.trim().split(/\s+/).filter(Boolean).length < 12 || (needPass && ($("#pp", b).value || "").length < 8); };
      ph.oninput = chk; if (needPass) $("#pp", b).oninput = chk;
      go.onclick = async () => { go.disabled = true; showErr(b, "");
        const r = await E.api("POST", "/api/wallet/import", { phrase: ph.value, passphrase: needPass ? $("#pp", b).value : undefined });
        ph.value = ""; if (!r.ok) { go.disabled = false; return showErr(b, r.error); }
        W = r.data.wallet; F.setup("ai"); }; } });
}
const open_ = (target) => E.api("POST", "/api/setup/open", { target }).then((r) => { if (!r.ok) toast(trs(r.error)); return r; });
async function aiStep() {
  loading(tr("AI and data"), { step: stepOf(3, TOTAL) });
  const r = await E.api("GET", "/api/setup"), st = r.ok ? r.data : { ai: {}, data: {}, wallet: {} };
  const paint = (st) => sheet.open({ title: tr("AI and data"), step: stepOf(3, TOTAL),
    body: `<div class="costs">${kv(tr("Wallet"), st.wallet && st.wallet.address ? esc(short(st.wallet.address)) : tr("no wallet"))}${kv("Profito", usd(0, 0))}${kv(tr("AI"), tr("your Typesafe key, usually < {amt}/month, or free with no AI", { amt: usd(1, 0) }))}${kv(tr("Solana network"), tr("~{amt} per trade + pool fee", { amt: usd(0.001, 3) }))}</div>
      <div class="sec-t">${tr("AI that decides (optional)")}</div>
      ${st.ai.hasKey ? `<div class="wallet"><span>${tr("Typesafe key saved")}</span><b>${tr("Decides: {name}", { name: esc(trs(st.ai.advisor)) })}</b></div>`
        : `<p class="hint">${tr("Without a key, the Buyer agent uses a fixed rule. With a key, the AI decides: it is only asked when there is a callout or a big move, usually < {amt}/month, billed by Typesafe to your account. Get the key at console.typesafe.ai/keys.", { amt: usd(1, 0) })}</p>
           <div class="field"><label class="field__label" for="tk">${tr("Typesafe key")}</label><input class="input" id="tk" type="password" autocomplete="off" spellcheck="false" placeholder="${tr("Paste it here")}"></div>
           <div class="two"><button class="btn btn--secondary btn--sm" id="tc">${tr("Open console")}</button><button class="btn btn--primary btn--sm" id="ts" disabled>${tr("Save key")}</button></div>`}
      <div class="sec-t">${tr("Market and wallet data")}</div>
      <div class="wallet"><span>${st.data.custom ? tr("Your own provider") : tr("Free: public RPC + DexScreener")}</span><b>${st.data.custom ? (st.data.instant ? tr("live") : tr("active")) : tr("default")}</b></div>
      ${st.data.custom ? "" : `<button class="link" id="hu">${tr("I want more speed (free Helius, optional)")}</button><div id="hbox" hidden>
        <p class="hint hint--sm">${tr("The free Helius plan needs no card: create an account, copy your API key and paste it here. Without a key you stay on the free public RPC.")}</p>
        <div class="two"><button class="btn btn--secondary btn--sm" id="hdoc">${tr("Create a free account")}</button></div>
        <div class="field"><label class="field__label" for="hk">${tr("Helius key")}</label><input class="input" id="hk" type="password" autocomplete="off" spellcheck="false" placeholder="${tr("Paste it here")}"></div>
        <button class="btn btn--primary btn--sm" id="hs" disabled>${tr("Check and save")}</button></div>`}
      ${errBox()}`,
    foot: `${primary("go", tr("Continue"))}<p class="sheet__note">${tr("You can go on without an AI key: it will use a fixed rule.")}</p>`,
    mount: (b) => {
      const reload = async () => { const r = await E.api("GET", "/api/setup"); if (r.ok) paint(r.data); };
      on(b, "go", () => F.add(true));
      const tk = $("#tk", b); if (tk) { tk.oninput = () => { $("#ts", b).disabled = tk.value.trim().length < 8; };
        on(b, "tc", () => open_("typesafe"));
        on(b, "ts", async () => { const go = $("#ts", b); go.disabled = true; go.textContent = tr("Checking…"); showErr(b, ""); const r = await E.api("POST", "/api/ai/key", { key: tk.value }); tk.value = "";
          if (!r.ok) { go.textContent = tr("Save key"); return showErr(b, r.error); } if (r.data.warning) toast(trs(r.data.warning)); reload(); }); }
      const hu = $("#hu", b); if (hu) { hu.onclick = () => { $("#hbox", b).hidden = false; hu.hidden = true; setTimeout(() => $("#hbox", b).scrollIntoView({ block: "nearest", behavior: "smooth" }), 30); };
        const hk = $("#hk", b); hk.oninput = () => { $("#hs", b).disabled = hk.value.trim().length < 8; };
        on(b, "hdoc", () => open_("helius"));
        on(b, "hs", async () => { const go = $("#hs", b); go.disabled = true; go.textContent = tr("Checking…"); showErr(b, ""); const r = await E.api("POST", "/api/setup/data", { key: hk.value }); hk.value = "";
          if (!r.ok) { go.textContent = tr("Check and save"); return showErr(b, r.error); } toast(tr("Data improved")); reload(); }); }
    } });
  paint(st);
}
/* last step: a real checklist (IA, Datos, Wallet) while the daemon marks setup done and starts the agents (paper unless switched on) */
async function configuring() {
  const tag = "cfg", chips = (n) => `<div class="cfg">${[tr("AI"), tr("Data"), tr("Wallet")].map((t, i) => `<span class="cfg__i" data-s="${i < n ? "done" : i === n ? "active" : ""}"><i></i>${t}</span>`).join("")}</div>`;
  let funded = false;
  const show = (n, extra) => sheet.open({ tag, title: n > 2 ? tr("All set") : tr("Setting up…"), step: stepOf(4, TOTAL), body: `<div class="big"><div class="ring" data-s="${n > 2 ? (funded ? "done" : "wait") : "wait"}">${n > 2 && funded ? "✓" : ""}</div><h3>${n > 2 ? (funded ? tr("Agents running") : tr("Waiting for your money")) : tr("Setting up…")}</h3>${chips(n)}${extra || ""}</div>`,
    foot: n > 2 ? `${primary("ok", tr("Done"))}${funded ? "" : text("addm", tr("How to add money"))}` : null, mount: (b) => { if (n > 2) { on(b, "ok", sheet.close); on(b, "addm", () => F.add()); } } });
  show(0); const r = await E.api("POST", "/api/setup/finish", {});
  if (!r.ok) return sheet.open({ title: tr("Setting up…"), body: `<p class="err">${esc(trs(r.error))}</p>`, foot: second("ok", tr("Close")), mount: (b) => on(b, "ok", sheet.close) });
  const d = r.data; PF.finishSetup();
  const m = await getMoney(); funded = !!(m && m.chain && m.chain.usdc > 0);
  const hint = funded ? `<p class="hint">${d.mode === "live" ? tr("Real money is on.") : tr("Paper mode: simulated money on real data.")} ${d.steps.ai ? tr("The AI votes on every buy.") : tr("A fixed rule decides (you can add the AI in Advanced settings).")} ${tr("The first buy comes when a callout appears: it can take minutes to hours.")}</p>`
    : `<p class="hint">${tr("Your wallet has no USDC yet. When it arrives, the agents can trade with it.")} ${d.mode === "live" ? tr("With real money they will buy nothing until then.") : tr("Meanwhile, in paper mode they practise with simulated money: it is not yours.")}</p>`;
  /* opening a sheet clears its timers, so each step schedules the next one after it is shown */
  const step = (n) => { show(n, n > 2 ? hint : ""); if (n < 3) sheet.later(() => sheet.tag() === tag && step(n + 1), 600); };
  step(1);
}
F.unlock = () => sheet.open({ title: tr("Unlock wallet"), body: `<p class="lead">${tr("Your wallet is encrypted. Type your password so the agents can trade.")}</p>${passField("pp", tr("Password"))}${errBox()}`, foot: primary("go", tr("Unlock")),
  mount: (b) => { const go = $("#go", b), inp = $("#pp", b); inp.focus(); const run = async () => { go.disabled = true; const r = await E.api("POST", "/api/wallet/unlock", { passphrase: inp.value }); inp.value = ""; go.disabled = false;
    if (!r.ok) return showErr(b, r.error); W = r.data.wallet; if (PF.setupDone === false) return F.setup("ai"); sheet.close(); toast(tr("Wallet unlocked")); }; go.onclick = run; inp.onkeydown = (e) => e.key === "Enter" && run(); } });

/* ═════════════ Your wallet · backup phrase (guarded) ═════════════ */
F.wallet = async () => {
  loading(tr("Your wallet")); const m = await getMoney(), w = (m && m.wallet) || await getWallet();
  if (!w.exists) return sheet.open({ title: tr("Your wallet"), body: `<p class="lead">${tr("You have no wallet yet. Create or import one to use real money.")}</p>`, foot: `${primary("new", tr("Create wallet"))}${second("imp", tr("Import wallet"))}`, mount: (b) => { on(b, "new", () => F.setup("backup")); on(b, "imp", () => F.setup("import")); } });
  if (!w.unlocked) return F.unlock();
  const c = m && m.chain;
  sheet.open({ title: tr("Your wallet"), body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>${tr("Your money never leaves your computer")}</h3></div>${qrSvg(w.qr)}
      <div class="addr"><span>${esc(w.address.slice(0, 22))}<br>${esc(w.address.slice(22))}</span><button class="btn btn--secondary btn--sm" id="cp">${tr("Copy")}</button></div>
      <div class="costs">${kv(tr("Saved in"), STORE[w.storage] || esc(w.storage))}${c ? kv("SOL", num(c.sol)) + kv("USDC", usd(c.usdc)) : kv(tr("Balance"), tr("could not be read"))}${kv(tr("Mode"), live() ? tr("Real money") : tr("Paper (simulated)"))}</div>`,
    foot: `${primary("add", tr("Add money"))}${second("ph", tr("View backup phrase"))}`, mount: (b) => { on(b, "cp", () => copy(w.address, tr("Address copied"))); on(b, "add", () => F.add()); on(b, "ph", () => F.phrase()); } });
};
F.phrase = async (words) => {
  if (words) return sheet.open({ title: tr("Your backup phrase"), back: F.wallet, body: `${grid(words)}<p class="hint">${tr("Write it on paper and do not photograph it.")}</p>`, foot: second("hide", tr("Hide")), mount: (b) => on(b, "hide", () => { words.length = 0; F.wallet(); }) });
  const w = await getWallet(), need = w.needsPassphrase;
  sheet.open({ title: tr("Your backup phrase"), back: F.wallet, body: `<p class="hint">${tr("Whoever sees it can empty your wallet. Make sure nobody is looking at your screen.")}</p>
      <div class="field"><label class="field__label" for="ack">${tr("Type {word} to continue", { word: PHRASE_ACK })}</label><input class="input" id="ack" autocomplete="off" spellcheck="false"></div>${need ? passField("pp", tr("Password")) : ""}${errBox()}`,
    foot: primary("go", tr("Show phrase"), "disabled"), mount: (b) => { const go = $("#go", b), ack = $("#ack", b), upd = () => { go.disabled = ack.value.trim() !== PHRASE_ACK; }; ack.oninput = upd;
      go.onclick = async () => { go.disabled = true; showErr(b, ""); const r = await E.api("POST", "/api/wallet/reveal", { ack: ack.value.trim(), passphrase: need ? $("#pp", b).value : undefined });
        if (!r.ok) { go.disabled = false; return showErr(b, r.status === 429 ? tr("Wait a few seconds and try again.") : r.error); } F.phrase(r.data.words); }; } });
};

/* ═════════════ Your money ═════════════ */
const chainBlock = (c, wlt) => !wlt || !wlt.exists ? "" : !c ? `<p class="hint hint--sm">${tr("Could not read your wallet on Solana (check the RPC endpoint in Advanced settings).")}</p>`
  : `<div class="sec-t">${tr("Your wallet on Solana")}</div><div class="costs">${kv("SOL", `${num(c.sol)}${c.solUsd ? ` · ${usd(c.sol * c.solUsd)}` : ""}`)}${kv("USDC", usd(c.usdc))}${c.tokens && c.tokens.length ? kv(tr("Other coins"), `${c.tokens.length}`) : ""}</div>`;
const coinRows = () => E.positions.length ? `<div class="sec-t">${tr("Open coins")}</div><div class="sellrows">${E.positions.map((p) => `<div class="srow">${coinImg(p.coin, "coin--sm")}<b>${esc(p.coin.t)}</b><em>${usd(E.val(p))} · ${delta(p.pnl, A.pct(p.pnl))}</em></div>`).join("")}</div>` : "";
F.cash = async () => {
  const eq = E.equity(), coins = eq - E.cash, lv = live();
  const render = (m) => sheet.open({ tag: "cash", title: tr("Your money"), body: `<div class="total"><small>${tr("Total")}${lv ? "" : " · " + tr("simulated")}</small><b>${usd(eq)}</b></div>
      <div class="costs">${kv(lv ? tr("USDC in your wallet · can be withdrawn") : tr("Simulated cash"), usd(E.cash))}${kv(tr("In coins · estimated value"), usd(coins))}</div>${coinRows()}${chainBlock(m && m.chain, m && m.wallet)}
      <p class="hint hint--sm">${lv ? tr("Coins are valued at the estimated sale price, after fees. You need some SOL in the wallet for network fees.") : tr("Paper mode: the money is simulated, so there is nothing to withdraw. Your real wallet is not touched.")}</p>`,
    foot: `${primary("add", tr("Add money"))}${lv || E.positions.length ? `<div class="foot-row">${lv ? second("out", tr("Withdraw")) : ""}${E.positions.length ? second("sw", tr("Sell all")) : ""}</div>` : ""}`,
    mount: (b) => { on(b, "add", () => F.add()); on(b, "out", () => F.withdraw()); on(b, "sw", () => (lv ? F.sellWithdraw() : F.sellAll())); } });
  render(null); const m = await getMoney(); if (sheet.tag() === "cash" && m) render(m);
};

/* ═════════════ Withdraw (send SOL / USDC from your wallet to an address you type) ═════════════ */
F.withdraw = async (st) => {
  if (!live()) return sheet.open({ title: tr("Withdraw"), body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>${tr("Nothing to withdraw")}</h3></div><p class="lead">${tr("Paper mode: the money is simulated, there is nothing to withdraw.")}</p>`, foot: second("ok", tr("Got it")), mount: (b) => on(b, "ok", sheet.close) });
  st = st || {}; loading(tr("Withdraw"));
  const m = await getMoney();
  if (!m || !m.wallet.exists) return sheet.open({ title: tr("Withdraw"), body: `<p class="lead">${tr("First create or import your wallet.")}</p>`, foot: primary("w", tr("Your wallet")), mount: (b) => on(b, "w", F.wallet) });
  if (!m.wallet.unlocked) return F.unlock();
  const c = m.chain; if (!c) return sheet.open({ title: tr("Withdraw"), body: `<p class="err">${tr("Your wallet on Solana cannot be read right now. Check the RPC endpoint in Advanced settings.")}</p>`, foot: second("ok", tr("Close")), mount: (b) => on(b, "ok", sheet.close) });
  const asset = st.asset || "usdc", RES = 0.01, avail = asset === "usdc" ? c.usdc : Math.max(0, c.sol - RES), fmt = (v) => (asset === "usdc" ? usd(v) : `${num(v)} SOL`);
  sheet.open({ title: tr("Withdraw"), body: `<div class="chips">${[["usdc", "USDC"], ["sol", "SOL"]].map(([k, t]) => `<button class="fchip fchip--coin" data-c="${k}" aria-pressed="${asset === k}"><img class="coin coin--xs" src="vendor/logos/${k}.svg" alt="${t}">${t}</button>`).join("")}</div>
      <div class="costs">${kv(tr("Available in your wallet"), fmt(avail))}</div>
      <div class="field"><label class="field__label" for="to">${tr("Destination address (Solana)")}</label><input class="input" id="to" value="${esc(st.to || "")}" placeholder="${tr("Paste the address")}" autocomplete="off" spellcheck="false"></div>
      <div class="field"><label class="field__label" for="amt">${tr("Amount ({asset})", { asset: asset === "usdc" ? "USDC" : "SOL" })}</label><div class="amount"><input class="input" id="amt" inputmode="decimal" value="${st.amt != null ? esc(st.amt) : ""}" autocomplete="off"></div></div>
      <div class="quick"><button class="btn btn--secondary btn--sm" id="all">${tr("All")}</button></div>${errBox()}
      <p class="hint hint--sm">${asset === "sol" ? tr("{n} SOL stays in the wallet for fees.", { n: RES }) + " " : ""}${live() && asset === "usdc" ? tr("The agents buy with this wallet's USDC: withdrawing it reduces their money.") + " " : ""}${tr("Once sent it cannot be undone. Solana network only.")}</p>`,
    foot: primary("go", tr("Review"), "disabled"), mount: (b) => {
      $$(".fchip", b).forEach((x) => x.onclick = () => F.withdraw({ asset: x.dataset.c, to: $("#to", b).value }));
      const to = $("#to", b), amt = $("#amt", b), go = $("#go", b), val = () => PF.parseAmt(amt.value);
      const upd = () => { const v = val(), t = to.value.trim(); go.disabled = !(t.length >= 32 && v > 0 && v <= avail + 1e-9); };
      to.oninput = upd; amt.oninput = upd; on(b, "all", () => { amt.value = String(Math.floor(avail * 1e6) / 1e6).replace(".", PFI18N.fmt.dec); upd(); }); upd();
      go.onclick = async () => { go.disabled = true; go.textContent = tr("Checking…"); showErr(b, "");
        const r = await E.api("POST", "/api/withdraw/prepare", { asset, to: to.value.trim(), amount: val() });
        go.textContent = tr("Review"); go.disabled = false; if (!r.ok) return showErr(b, r.error); wdReview(r.data.preview, { asset, to: to.value.trim(), amt: amt.value }); }; } });
};
function wdReview(p, st) {
  const fmt = (v) => (p.asset === "usdc" ? usd(v) : `${num(v, 6)} SOL`);
  sheet.open({ title: tr("Review"), back: () => F.withdraw(st), body: `<div class="receipt">${kv(tr("Amount"), fmt(p.amount))}${kv(tr("Destination"), `<span class="mono" style="word-break:break-all">${esc(p.to)}</span>`)}${kv(tr("Profito fee"), usd(0, 0))}${kv(tr("Solana network"), `${num(p.feeSol, 6)} SOL`)}${p.newAccountSol > 0 ? kv(tr("Recipient's new account"), `${num(p.newAccountSol, 6)} SOL`) : ""}</div>
      ${p.warning ? `<p class="err">${esc(trs(p.warning))}</p>` : ""}<p class="hint">${tr("Check the address character by character. Once sent it cannot be undone.")}</p>`,
    foot: `${sell("go", tr("Send {amt}", { amt: fmt(p.amount) }))}${text("no", tr("Cancel"))}`, mount: (b) => { on(b, "no", sheet.close);
      on(b, "go", async () => { const tag = "wd-" + Date.now(), view = (n, note) => sheet.open({ tag, title: tr("Withdrawal"), body: steps([["done", tr("Confirmed")], [n === 0 ? "active" : "done", tr("Sending to Solana"), note || ""], [n === 2 ? "done" : "", tr("Completed")]]) + `<p class="hint">${tr("Do not close Profito until it finishes.")}</p>` });
        view(0); const r = await E.api("POST", "/api/withdraw/confirm", { token: p.token }); V.balance();
        if (!r.ok) return sheet.tag() === tag ? sheet.open({ title: tr("Withdrawal"), body: steps([["done", tr("Confirmed")], ["fail", tr("Could not send"), ""], ["", tr("Completed")]]) + `<p class="err">${esc(trs(r.error))}</p><p class="hint">${tr("Your money has not moved, unless the error says otherwise. Check Activity to be sure.")}</p>`, foot: primary("again", tr("Back")), mount: (c) => on(c, "again", () => F.withdraw(st)) }) : toast(tr("Could not send: {err}", { err: trs(r.error) }));
        const d = r.data.done;
        if (sheet.tag() === tag) sheet.open({ title: tr("Withdrawal"), body: done(tr("Sent"), tr("{amt} to {to}.", { amt: fmt(d.amount), to: esc(short(p.to)) })) + `<div style="align-self:center">${link(d.signature)}</div>`, foot: primary("ok", tr("Done")), mount: (c) => on(c, "ok", sheet.close) }); else toast(tr("Withdrawal completed")); }); } });
}
/* "We will sell N coin(s) (~$X) and pause the agents. ..." in the two flavours used by the sell sheets */
const coinsLead = (list, val, kind) => {
  const n = list.length, vars = { n: `<b>${n}</b>`, amt: usd(val) };
  if (kind === "sw") return n === 1 ? tr("We will sell {n} coin (~{amt}) and pause the agents. Then you choose which address to send the USDC to. The price may vary.", vars) : tr("We will sell {n} coins (~{amt}) and pause the agents. Then you choose which address to send the USDC to. The price may vary.", vars);
  return n === 1 ? tr("We will sell {n} coin (~{amt}) and pause the agents. The price may vary{live}.", { ...vars, live: kind === "live" ? "; " + tr("with real money it can take a minute") : "" }) : tr("We will sell {n} coins (~{amt}) and pause the agents. The price may vary{live}.", { ...vars, live: kind === "live" ? "; " + tr("with real money it can take a minute") : "" });
};
F.sellWithdraw = () => {                                   /* sell every coin, then send the USDC */
  const list = E.positions.slice(); if (!list.length) return F.withdraw();
  sheet.open({ title: tr("Sell all and withdraw"), body: `<p class="lead">${coinsLead(list, list.reduce((s, p) => s + E.val(p), 0), "sw")}</p>`, foot: `${sell("go", tr("Sell all"))}${text("no", tr("Not now"))}`,
    mount: (b) => { on(b, "no", () => F.withdraw()); on(b, "go", () => F.sellAll(true)); } });
};

/* ═════════════ Add money (send USDC / SOL to your address; card on-ramp = external placeholder) ═════════════ */
const D = { tab: "send", coin: "usdc" };
F.add = async (first, tab) => {
  if (tab) D.tab = tab; loading(tr("Add money"), { step: first ? stepOf(4, TOTAL) : "" });
  const w = await getWallet();
  if (!w.exists) return sheet.open({ title: tr("Add money"), body: `<p class="lead">${tr("First create or import your wallet: that is where you will receive the money.")}</p>`, foot: `${primary("new", tr("Create wallet"))}${second("imp", tr("Import wallet"))}`, mount: (b) => { on(b, "new", () => F.setup("backup")); on(b, "imp", () => F.setup("import")); } });
  const addr = w.address || "";
  sheet.open({ title: tr("Add money"), step: first ? stepOf(4, TOTAL) : "", body: `<div class="seg" id="dt"><button data-t="send">${tr("Send (free)")}</button><button data-t="buy">${tr("Buy")}</button></div><div class="col" id="dpane"></div>`,
    foot: `${primary("go", "")}${first ? text("later", "") : ""}`, mount: (b) => {
      const pane = $("#dpane", b), go = $("#go", b), later = $("#later", b);
      const paint = () => { $$("#dt button", b).forEach((x) => x.setAttribute("aria-pressed", x.dataset.t === D.tab));
        if (D.tab === "buy") { pane.innerHTML = `<p class="lead">${tr("The cheapest way is to send USDC or SOL from your exchange (free, Send tab). If you have none, you can buy USDC with a card or Apple Pay from an external provider. It opens in your browser with your address already filled in (Solana network only).")}</p><p class="hint">${tr("The provider charges its own fee and may ask you to verify your identity: that is their business, Profito does not take part and charges nothing. There is usually a minimum of {min}; for less, send USDC from an exchange.", { min: usd(20, 0) + "–" + usd(30, 0) })}</p>`;
          go.textContent = tr("Open provider in the browser"); go.disabled = !addr; go.onclick = () => open_("onramp"); if (later) later.textContent = tr("Continue without adding money"); return; }
        pane.innerHTML = `<div class="chips">${[["usdc", "USDC"], ["sol", "SOL"]].map(([k, t]) => `<button class="fchip fchip--coin" data-c="${k}" aria-pressed="${D.coin === k}"><img class="coin coin--xs" src="vendor/logos/${k}.svg" alt="${t}">${t}</button>`).join("")}</div>
          ${w.unlocked || w.address ? qrSvg(w.qr) : ""}<div class="addr"><span>${esc(addr.slice(0, 22))}<br>${esc(addr.slice(22))}</span><button class="btn btn--secondary btn--sm" id="cp">${tr("Copy")}</button></div>
          <p class="err">${tr("Solana network only. Other networks are lost.")}</p>
          <div class="costs">${kv("Profito", usd(0, 0))}${kv(tr("Solana network"), tr("~{amt} per trade + pool fee", { amt: usd(0.001, 3) }))}${kv(tr("To trade"), tr("USDC (the buys) and ≈ 0.05 SOL (fees)"))}${kv(tr("Arrives in"), tr("a few seconds"))}</div>`;
        $$(".fchip", pane).forEach((x) => x.onclick = () => { D.coin = x.dataset.c; paint(); }); $("#cp", pane).onclick = () => copy(addr, tr("Address copied"));
        go.textContent = first ? tr("I have sent the money") : tr("Close"); go.disabled = !addr; go.onclick = () => (first ? F.setup("cfg") : sheet.close()); if (later) later.textContent = tr("Later"); };
      $$("#dt button", b).forEach((x) => x.onclick = () => { D.tab = x.dataset.t; paint(); }); on(b, "later", () => F.setup("cfg")); paint(); } });
};

/* ═════════════ Sell (live-aware: errors are shown, the sale can take a while) ═════════════ */
F.sellAll = (thenWithdraw) => {
  const list = E.positions.slice(), val = list.reduce((s, p) => s + E.val(p), 0), lv = live();
  if (!list.length) return toast(tr("Nothing to sell"));
  const row = (p, st) => `<div class="srow" id="sr-${p.id}">${coinImg(p.coin, "coin--sm")}<b>${esc(p.coin.t)}</b><em>${st || delta(p.pnl, A.pct(p.pnl))}</em></div>`;
  sheet.open({ tag: "sellall", title: tr("Sell all"), body: `<p class="lead">${coinsLead(list, val, lv ? "live" : "paper")}</p><div class="sellrows">${list.map((p) => row(p)).join("")}</div>${errBox()}`,
    foot: `${sell("go", tr("Sell all"))}${text("no", tr("Not now"))}`, mount: (b) => { on(b, "no", sheet.close);
      on(b, "go", () => { $(".sheet__foot", b).innerHTML = sell("x", tr("Selling…"), "disabled"); $(".sheet__step", b).textContent = stepOf(0, list.length); list.forEach((p) => { $(`#sr-${p.id} em`, b).textContent = tr("Selling…"); });
        E.sellAll((i, n, p) => { if (sheet.tag() !== "sellall") return; if (p) $(`#sr-${p.id} em`, b).textContent = tr("Sold"); $(".sheet__step", b).textContent = stepOf(i, n); },
          (r) => { if (sheet.tag() !== "sellall") return; const left = E.positions.filter((p) => list.some((l) => l.id === p.id));
            if (!r.ok || left.length) { $(".sheet__foot", b).innerHTML = second("ok", tr("Close")); on(b, "ok", sheet.close); left.forEach((p) => { const e = $(`#sr-${p.id} em`, b); if (e) e.textContent = tr("Could not"); }); return showErr(b, (trs(r.error) || (left.length === 1 ? tr("Could not sell 1 coin.") : tr("Could not sell {n} coins.", { n: left.length }))) + " " + tr("The agents will keep trying.")); }
            sheet.later(() => thenWithdraw === true ? F.withdraw() : sheet.open({ tag: "", title: tr("Sell all"), body: done(tr("Done"), tr("You have {amt} in cash.", { amt: usd(E.cash) })), foot: `${primary("rs", tr("Resume agents"))}${lv ? second("wd", tr("Withdraw")) : second("ok", tr("Close"))}`, mount: (c) => { on(c, "rs", () => { F.resume(); sheet.close(); }); on(c, "wd", () => F.withdraw()); on(c, "ok", sheet.close); } }), 500); }); }); } });
};
F.sellCoin = (id) => {
  const p = E.positions.find((x) => x.id == id); if (!p) return;
  sheet.open({ title: tr("Sell {coin}", { coin: esc(p.coin.t) }), body: `<div class="coinrow">${coinImg(p.coin)}<div><b>${esc(p.coin.t)}</b><small>${tr("{amt} now", { amt: A.usd(E.val(p), 2) })}</small></div></div><div class="receipt">${kv(tr("You paid"), usd(p.cost))}${kv(tr("Worth now (estimated)"), usd(E.val(p)))}${kv(tr("Estimated result"), delta(E.val(p) - p.cost, A.susd(E.val(p) - p.cost)))}</div><p class="hint">${tr("If you sell it, the agent stops watching it. The final amount may vary a little with the price.")}</p>${errBox()}`,
    foot: `${sell("go", tr("Sell {coin}", { coin: esc(p.coin.t) }))}${text("no", tr("Not now"))}`, mount: (b) => { on(b, "no", sheet.close); on(b, "go", async () => { const go = $("#go", b); go.disabled = true; go.textContent = tr("Selling…");
      const r = await E.sell(p); if (r.ok) { if (sheet.isOpen()) sheet.close(); const t = r.trade; toast(t ? tr("{coin} sold · you receive {amt} ({net} net)", { coin: p.coin.t, amt: usd(t.proceeds != null ? t.proceeds : t.cost + t.usd), net: A.susd(t.usd) }) : tr("{coin} sold", { coin: p.coin.t })); } else { go.disabled = false; go.textContent = tr("Sell {coin}", { coin: p.coin.t }); if (sheet.isOpen()) showErr(b, r.status === 409 ? tr("It is already being sold.") : r.error); else toast(tr("Could not sell: {err}", { err: trs(r.error) })); } }); } });
};

/* ═════════════ Activity (from the database) · recibo · venta ═════════════ */
F.moves = async (flt = "all") => {
  if (!F._mv || flt === "all" && !F._mvFresh) { loading(tr("Activity")); const r = await E.api("GET", "/api/movements"); F._mv = r.ok ? r.data.items : []; F._mvFresh = true; setTimeout(() => (F._mvFresh = false), 5000); }
  const oldest = Math.min(Date.now(), ...F._mv.map((m) => m.ts)) - 1;      /* the simulated starting deposit is the oldest row, never pinned above newer ones */
  const all = [...F._mv, ...(live() ? [] : S.moves.map((m) => ({ ...m, ts: oldest })))].sort((a, b) => b.ts - a.ts), list = all.filter((m) => flt === "all" || (flt === "money" ? m.k !== "op" : m.k === "op"));
  sheet.open({ title: tr("Activity"), body: `<div class="chips">${[["all", tr("All")], ["money", tr("Money")], ["ops", tr("Trades")]].map(([k, l]) => `<button class="fchip" data-f="${k}" aria-pressed="${k === flt}">${l}</button>`).join("")}</div>
      <div>${list.length ? list.map((m) => `<button class="mrow" data-m="${esc(m.id)}"><span class="mrow__l">${m.coin ? coinImg(m.coin, "coin--sm") : ""}<div><b>${esc(trs(m.title))}</b><small>${esc(trs(m.sub))} · ${A.dshort(m.ts)}</small></div></span><span class="mrow__r"><b>${m.amt > 0 ? "+" : "−"}${usd(Math.abs(m.amt))}</b></span></button>`).join("") : `<p class="hint">${tr("No activity yet.")}</p>`}</div>`,
    foot: `${text("csv", tr("Export (CSV)"))}<p class="sheet__note">${tr("Each sale may be a taxable event. Ask an advisor.")}</p>`,
    mount: (b) => { $$("[data-f]", b).forEach((x) => x.onclick = () => F.moves(x.dataset.f)); $$("[data-m]", b).forEach((x) => x.onclick = () => F.receipt(all.find((m) => String(m.id) === x.dataset.m)));
      on(b, "csv", async () => { const btn = $("#csv", b); btn.disabled = true;
        try { const r = await fetch("/api/movements.csv", { headers: { "X-Profito": "1" } }); if (!r.ok) throw new Error(); const txt = await r.text(), n = Math.max(0, txt.trim().split("\n").length - 1);
          if (!n) toast(tr("No activity to export yet"));
          else if (document.documentElement.dataset.shell) { await navigator.clipboard.writeText(txt); toast(n === 1 ? tr("1 row copied to the clipboard: paste it into a spreadsheet") : tr("{n} rows copied to the clipboard: paste them into a spreadsheet", { n })); }
          else { const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([txt], { type: "text/csv" })); a.download = "profito-activity.csv"; document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(a.href), 4000); toast(n === 1 ? tr("Downloaded profito-activity.csv (1 row)") : tr("Downloaded profito-activity.csv ({n} rows)", { n })); }
        } catch (_) { toast(tr("Could not export the CSV. Try again")); } btn.disabled = false; }); } });
};
const origReceipt = F.receipt;
F.receipt = (m, back) => { origReceipt(m, back); const a = $("a.link", sheet.box); if (!a) return; a.removeAttribute("onclick"); a.onclick = null;
  if (m && m.sig) { a.href = explorer(m.sig); a.target = "_blank"; a.rel = "noopener noreferrer"; } else a.hidden = true; };
const REASON = { takeProfit: tr("It reached the target and the Seller agent locked in the gain."), trailingStop: tr("It went up and then fell back: the trailing stop locked in what was won."), stopLoss: tr("It fell to your loss limit and we got out to lose no more."), timeout: tr("The maximum time passed without progress and we got out."), manual: tr("You sold it yourself."), stale: tr("We stopped receiving its price (or it vanished from the data source) and got out to be safe.") };
/* a sale can leave a net loss even when it hit the target (fees + slippage): never say it "locks in" a gain then */
const REASON_LOSS = { takeProfit: tr("It reached the target, but after fees and slippage the net result was a small loss."), trailingStop: tr("It went up and then fell back: the trailing stop got out in time, but after costs the net result is a loss."), timeout: tr("The maximum time passed without progress and we got out; after costs it ended in a small loss.") };
F.trade = (t) => {
  if (!t) return; const reason = t.rug ? tr("The coin's creator took the money from the pool. We got out as fast as possible. The most you could lose on this buy: {amt} (your limit per buy).", { amt: usd(t.cost) }) : (t.usd < 0 && REASON_LOSS[t.reason]) || REASON[t.reason] || (t.manual ? REASON.manual : REASON.takeProfit);
  sheet.open({ title: tr("Sale {coin}", { coin: esc(t.coin.t) }), body: `<div class="coinrow">${coinImg(t.coin)}<div><b>${esc(t.coin.t)}</b><small>${A.dlong(t.closedAt)}</small></div></div>
      <div class="receipt">${kv(tr("You paid"), usd(t.cost))}${kv(tr("You received"), usd(t.proceeds != null ? t.proceeds : t.cost + t.usd))}${kv(tr("Net result"), delta(t.usd, A.susd(t.usd)))}${kv(tr("Costs included (estimated)"), `≈ ${usd(t.cost * 0.06)}`)}${kv(tr("Market value"), `${A.mc(t.mc0)} → ${A.mc(t.mc1)}`)}</div>
      <p class="hint">${esc(reason)}</p>${t.trader && !t.manual ? `<p class="hint hint--sm">${tr("Callout from {name}", { name: esc(t.trader.handle) })} · ${esc(trs(t.trader.crit))}</p>` : ""}${t.buyTx || t.sellTx ? `<p class="hint hint--sm">${link(t.buyTx, tr("Buy on Solscan"))} ${link(t.sellTx, tr("Sale on Solscan"))}</p>` : ""}`,
    foot: text("rp", tr("Report on GitHub")), mount: (b) => on(b, "rp", () => E.api("POST", "/api/open_url", { url: "https://github.com/uor6780/profito/issues" }).then((r) => { if (!r.ok) window.open("https://github.com/uor6780/profito/issues", "_blank", "noopener"); })) });
};

/* ═════════════ Real money: confirm / back to paper (opened from Advanced settings) ═════════════ */
F.liveConfirm = (s) => {
  const rk = E.RISK[E.risk], L = s.limits;
  sheet.open({ title: tr("Real money · the AI can make mistakes"), back: F.adv, body: `<p class="lead">${tr("With real money, the agents will buy and sell with your wallet's USDC {b}.", { b: `<b>${tr("without asking you for each trade")}</b>` })}</p>
      <ul class="hint" style="padding-left:1.1em;display:grid;gap:6px"><li>${tr("Memecoins can lose almost all their value in seconds. {b}", { b: `<b>${tr("You can lose everything you put in.")}</b>` })}</li><li>${tr("The AI and the rules make mistakes. A scam can catch you before you get out.")}</li><li>${tr("Profito is open source, with no warranty and no financial advice.")}</li><li>${tr("Use a wallet with only money you can afford to lose. Start small.")}</li></ul>
      <div class="costs">${kv(tr("Per buy"), tr("{pct} of your money (max. {max})", { pct: A.pw(rk.pct), max: usd(L.maxUsdPerBuy, 0) }))}${kv(tr("Coins at a time"), tr("up to {n}", { n: rk.coins }))}${kv(tr("It stops if you lose today"), A.pw(rk.stop))}${kv(tr("Max. SOL per trade"), num(L.maxSolPerTx))}</div>
      <div class="field"><label class="field__label" for="ack">${tr("Type {word} to turn it on", { word: LIVE_ACK })}</label><input class="input" id="ack" autocomplete="off" spellcheck="false"></div>${errBox()}`,
    foot: `${sell("go", tr("Turn on real money"), "disabled")}${text("no", tr("Not now"))}`, mount: (b) => { const go = $("#go", b), ack = $("#ack", b); ack.oninput = () => { go.disabled = ack.value.trim() !== LIVE_ACK; }; on(b, "no", F.adv);
      go.onclick = async () => { go.disabled = true; showErr(b, ""); const r = await E.api("POST", "/api/mode", { mode: "live", confirm: ack.value.trim() }); if (!r.ok) { go.disabled = false; return showErr(b, r.error); } restarting(tr("Turning on real money…")); }; } });
};
F.paperConfirm = () => sheet.open({ title: tr("Back to paper mode"), back: F.adv, body: `<p class="lead">${tr("The agents will stop using your wallet and switch to simulated money. Your real money is not touched.")}</p><p class="hint">${tr("If you have open coins, sell them first: in paper mode nobody would watch them.")}</p>${errBox()}`, foot: `${primary("go", tr("Back to paper"))}${text("no", tr("Cancel"))}`,
  mount: (b) => { on(b, "no", F.adv); on(b, "go", async () => { const r = await E.api("POST", "/api/mode", { mode: "paper" }); if (!r.ok) return showErr(b, r.error); restarting(tr("Switching to paper mode…")); }); } });
function restarting(t) { sheet.open({ title: t, body: `<p class="lead">${tr("Profito is restarting in the new mode. This screen reloads by itself.")}</p>` }); setTimeout(() => sheet.isOpen() && location.reload(), 12000); }
/* mode banner + first-run hooks */
PF.modeBanner = () => { const t = $("#modetxt"); if (!t) return; t.textContent = live() ? tr("Real money: the AI can make mistakes.") : tr("Paper mode: simulated money."); t.style.color = live() ? "var(--sell, #e5484d)" : ""; };
PF.afterBoot = async () => { const w = await getWallet();
  if (w.exists && !w.unlocked && w.needsPassphrase) return F.unlock();
  if (PF.setupDone === false) F.setupResume();           /* a reload during first run picks setup up again */
  PF.checkApp && PF.checkApp(); };
})();
