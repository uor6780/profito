/* M2 · sheets-money.js — the sheets that touch the wallet and real money, wired to the daemon API (they were toasts and demos in M1).
 * Loaded after sheets*.js: it replaces F.setup (welcome / backup phrase / quiz / import), F.wallet, F.phrase, F.cash, F.withdraw, F.add,
 * F.sellAll, F.sellCoin, F.moves, F.trade, F.adv (live toggle), F.rpc, F.logs. Secrets (the phrase) live only in a local variable
 * while a sheet shows them and the sheet is wiped when it closes. Nothing here is ever written to storage, console or URL. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv, delta, coinImg } = PF;
const { primary, second, sell, text, on, done, steps, usd } = PF.ui;

const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const short = (a) => (a ? a.slice(0, 4) + "…" + a.slice(-4) : "");
const num = (n, d = 4) => (+n || 0).toLocaleString("es-ES", { maximumFractionDigits: d });
const live = () => E.live();
const STORE = { keychain: "llavero del sistema", file: "archivo cifrado en este ordenador", memory: "memoria (temporal)" };
const PHRASE_ACK = "MOSTRAR FRASE", LIVE_ACK = "DINERO REAL";
const copy = (t, msg) => { try { navigator.clipboard.writeText(t).then(() => toast(msg || "Copiado"), () => toast("No se pudo copiar")); } catch (_) { toast("No se pudo copiar"); } };
const grid = (words) => `<ol class="words">${words.map((w, i) => `<li><i>${i + 1}</i><b>${esc(w)}</b></li>`).join("")}</ol>`;
const qrSvg = (qr) => { if (!qr || !qr.bits) return ""; const n = qr.size, q = 2; let r = "";
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (qr.bits[y * n + x] === "1") r += `<rect x="${x + q}" y="${y + q}" width="1.02" height="1.02"/>`;
  return `<svg class="qr" viewBox="0 0 ${n + 2 * q} ${n + 2 * q}" fill="#000" shape-rendering="crispEdges" role="img" aria-label="Código QR de tu dirección"><rect width="100%" height="100%" fill="#fff"/>${r}</svg>`; };
const passField = (id, label) => `<div class="field"><label class="field__label" for="${id}">${label}</label><input class="input" id="${id}" type="password" autocomplete="off" spellcheck="false"></div>`;
const errBox = () => `<p class="err" id="err" hidden></p>`;
const showErr = (b, m) => { const e = $("#err", b); if (e) { e.textContent = m; e.hidden = !m; } };
const loading = (title, extra) => sheet.open({ title, body: `<p class="hint">Un momento…</p>`, ...(extra || {}) });
const explorer = (sig) => `https://solscan.io/tx/${encodeURIComponent(sig)}`;
const link = (sig, t) => (sig ? `<a class="link" href="${explorer(sig)}" target="_blank" rel="noopener noreferrer">${t || "Ver la transacción"}</a>` : "");

/* the phrase must not stay in the page after its sheet closes */
new MutationObserver(() => { const r = $(".sheet-root"); if (r && r.dataset.open === "false") $$(".words, textarea, input[type=password]", sheet.box).forEach((x) => { if (x.tagName === "OL") x.innerHTML = ""; else x.value = ""; }); })
  .observe($(".sheet-root"), { attributes: true, attributeFilter: ["data-open"] });

let W = null;                                              /* last wallet status from the daemon */
const getWallet = async () => { const r = await E.api("GET", "/api/wallet"); if (r.ok) W = r.data; return W || { exists: false, unlocked: false }; };
const getMoney = async () => { const r = await E.api("GET", "/api/money"); if (r.ok) W = r.data.wallet; return r.ok ? r.data : null; };

/* ═════════════ first run: Welcome → backup phrase → quiz (or import) → IA info → add money ═════════════ */
let pend = null;                                           /* { words, quiz } between "create" and "confirm" */
const TOTAL = "4";
F.setup = (step = 1, o = {}) => {
  if (step === 1) return welcome();
  if (step === "backup") return backup();
  if (step === "confirm") return confirmPhrase();
  if (step === "import") return importWallet();
  if (step === "ai") return aiStep();
  if (step === "cfg") return configuring();
  return F.add(true);
};
const keyline = () => `<div class="wallet"><span>${W && W.storage === "file" ? "Se guarda cifrada con tu contraseña" : "Se guarda en el llavero del sistema"}</span><b>Solo en este ordenador</b></div>`;

async function welcome() {
  const w = await getWallet();
  if (w.exists) return F.wallet();
  sheet.open({ title: "Bienvenido", step: `1 de ${TOTAL}`, body: `<div class="big big--hero"><img class="hero-logo" src="brand/tree-white.svg" alt=""><h3>Profito</h3><p>Gratis y de código abierto. Tu wallet, tu dinero, tu ordenador.</p></div>`,
    foot: `${primary("new", "Crear wallet")}${second("imp", "Importar wallet")}${text("paper", "Solo probar con dinero simulado")}`,
    mount: (b) => { on(b, "new", () => F.setup("backup")); on(b, "imp", () => F.setup("import")); on(b, "paper", async () => { const r = await E.api("POST", "/api/setup/finish", {}); if (!r.ok) return toast(r.error); PF.finishSetup(); sheet.close(); toast("Modo papel: dinero simulado. Puedes crear tu wallet cuando quieras."); }); } });
}
/* reload / × / menu: pick setup up where it was left (no wallet -> welcome; wallet -> step 3 "IA y datos") */
F.setupResume = async () => {
  const w = await getWallet();
  if (!w.exists) return welcome();
  if (!w.unlocked && w.needsPassphrase) return F.unlock();
  F.setup("ai");
};
async function backup() {
  await getWallet(); loading("Tu frase de respaldo", { step: `2 de ${TOTAL}` });
  const r = await E.api("POST", "/api/wallet/create");
  if (!r.ok) return sheet.open({ title: "Tu frase de respaldo", step: `2 de ${TOTAL}`, body: `<p class="err">${esc(r.error)}</p>`, foot: second("ok", "Cerrar"), mount: (b) => on(b, "ok", sheet.close) });
  pend = r.data;
  sheet.open({ title: "Tu frase de respaldo", step: `2 de ${TOTAL}`, body: `${grid(pend.words)}<p class="hint">Anótala en papel, en orden. Quien la tenga, tiene tu dinero. Profito no puede recuperarla y no volverá a mostrártela sin pedirte confirmación.</p>${keyline()}`,
    foot: primary("go", "Ya la he guardado"), mount: (b) => on(b, "go", () => F.setup("confirm")) });
}
function confirmPhrase() {
  if (!pend) return backup();
  const pick = {}, needPass = W && W.needsPassphrase;
  sheet.open({ title: "Confírmala", step: `2 de ${TOTAL}`, back: () => F.setup("backup"),
    body: pend.quiz.map((q) => `<div class="ask"><span>Palabra ${q.i + 1}</span><div class="chips" data-q="${q.i}">${q.options.map((w) => `<button class="fchip" data-w="${esc(w)}" aria-pressed="false">${esc(w)}</button>`).join("")}</div></div>`).join("")
      + (needPass ? passField("pp", "Contraseña para cifrar la wallet (mín. 8 caracteres)") + `<p class="hint hint--sm">Se pedirá cada vez que abras Profito. Si la olvidas, tu frase de respaldo sigue sirviendo.</p>` : "") + errBox(),
    foot: primary("go", "Continuar", "disabled"), mount: (b) => {
      const go = $("#go", b), ready = () => pend.quiz.every((q) => pick[q.i]) && (!needPass || ($("#pp", b).value || "").length >= 8); const upd = () => { go.disabled = !ready(); };
      $$("[data-q]", b).forEach((g) => $$(".fchip", g).forEach((x) => x.onclick = () => { pick[g.dataset.q] = x.dataset.w; $$(".fchip", g).forEach((y) => y.setAttribute("aria-pressed", y === x)); upd(); }));
      if (needPass) $("#pp", b).oninput = upd;
      go.onclick = async () => { go.disabled = true; go.textContent = "Guardando…"; showErr(b, "");
        const r = await E.api("POST", "/api/wallet/confirm", { answers: pick, passphrase: needPass ? $("#pp", b).value : undefined });
        if (!r.ok) { go.textContent = "Continuar"; go.disabled = false; return showErr(b, /palabra|word|respuesta|incorrect/i.test(r.error || "") || r.status === 400 ? "Alguna palabra no es la correcta. Mira tu frase de respaldo (atrás ‹) y vuelve a elegir." : r.error); }
        pend = null; W = r.data.wallet; F.setup("ai"); }; } });
}
function importWallet() {
  const needPass = W && W.needsPassphrase;
  sheet.open({ title: "Importar wallet", step: `2 de ${TOTAL}`, back: () => F.setup(1),
    body: `<div class="field"><label class="field__label" for="ph">Frase de respaldo</label><textarea class="input input--area" id="ph" placeholder="12 palabras, separadas por espacios" autocomplete="off" spellcheck="false"></textarea></div>`
      + (needPass ? passField("pp", "Contraseña para cifrar la wallet (mín. 8 caracteres)") : "") + keyline() + `<p class="hint hint--sm">Usa una wallet con poco dinero. Profito opera con ella sin pedirte permiso en cada operación.</p>` + errBox(),
    foot: primary("go", "Importar", "disabled"), mount: (b) => { const ph = $("#ph", b), go = $("#go", b);
      const chk = () => { go.disabled = ph.value.trim().split(/\s+/).filter(Boolean).length < 12 || (needPass && ($("#pp", b).value || "").length < 8); };
      ph.oninput = chk; if (needPass) $("#pp", b).oninput = chk;
      go.onclick = async () => { go.disabled = true; showErr(b, "");
        const r = await E.api("POST", "/api/wallet/import", { phrase: ph.value, passphrase: needPass ? $("#pp", b).value : undefined });
        ph.value = ""; if (!r.ok) { go.disabled = false; return showErr(b, r.error); }
        W = r.data.wallet; F.setup("ai"); }; } });
}
const open_ = (target) => E.api("POST", "/api/setup/open", { target }).then((r) => { if (!r.ok) toast(r.error); return r; });
async function aiStep() {
  loading("IA y datos", { step: `3 de ${TOTAL}` });
  const r = await E.api("GET", "/api/setup"), st = r.ok ? r.data : { ai: {}, data: {}, wallet: {} };
  const paint = (st) => sheet.open({ title: "IA y datos", step: `3 de ${TOTAL}`,
    body: `<div class="costs">${kv("Wallet", st.wallet && st.wallet.address ? esc(short(st.wallet.address)) : "sin wallet")}${kv("Profito", "0 $")}${kv("IA", "tu clave de Typesafe, normalmente < 1 $/mes, o gratis sin IA")}${kv("Red Solana", "~0,001 $ por operación + comisión del pool")}</div>
      <div class="sec-t">IA que decide (opcional)</div>
      ${st.ai.hasKey ? `<div class="wallet"><span>Clave de Typesafe guardada</span><b>Decide: ${esc(st.ai.advisor)}</b></div>`
        : `<p class="hint">Sin clave, el Agente de compra usa una regla fija. Con clave, decide la IA: solo se consulta cuando hay un aviso o un movimiento fuerte, normalmente < 1 $/mes que cobra Typesafe a tu cuenta. Consigue la clave en console.typesafe.ai/keys.</p>
           <div class="field"><label class="field__label" for="tk">Clave de Typesafe</label><input class="input" id="tk" type="password" autocomplete="off" spellcheck="false" placeholder="Pégala aquí"></div>
           <div class="two"><button class="btn btn--secondary btn--sm" id="tc">Abrir consola</button><button class="btn btn--primary btn--sm" id="ts" disabled>Guardar clave</button></div>`}
      <div class="sec-t">Datos de mercado y wallets</div>
      <div class="wallet"><span>${st.data.custom ? "Tu proveedor propio" : "Gratis: RPC público + DexScreener"}</span><b>${st.data.custom ? (st.data.instant ? "en directo" : "activo") : "por defecto"}</b></div>
      ${st.data.custom ? "" : `<button class="link" id="hu">Quiero más rapidez (Helius gratis, opcional)</button><div id="hbox" hidden>
        <p class="hint hint--sm">El plan gratis de Helius no pide tarjeta: crea una cuenta, copia tu clave de API y pégala aquí. Sin clave sigues con el RPC público gratis.</p>
        <div class="two"><button class="btn btn--secondary btn--sm" id="hdoc">Crear cuenta gratis</button></div>
        <div class="field"><label class="field__label" for="hk">Clave de Helius</label><input class="input" id="hk" type="password" autocomplete="off" spellcheck="false" placeholder="Pégala aquí"></div>
        <button class="btn btn--primary btn--sm" id="hs" disabled>Comprobar y guardar</button></div>`}
      ${errBox()}`,
    foot: `${primary("go", "Continuar")}<p class="sheet__note">Puedes seguir sin clave de IA: usará una regla fija.</p>`,
    mount: (b) => {
      const reload = async () => { const r = await E.api("GET", "/api/setup"); if (r.ok) paint(r.data); };
      on(b, "go", () => F.add(true));
      const tk = $("#tk", b); if (tk) { tk.oninput = () => { $("#ts", b).disabled = tk.value.trim().length < 8; };
        on(b, "tc", () => open_("typesafe"));
        on(b, "ts", async () => { const go = $("#ts", b); go.disabled = true; go.textContent = "Comprobando…"; showErr(b, ""); const r = await E.api("POST", "/api/ai/key", { key: tk.value }); tk.value = "";
          if (!r.ok) { go.textContent = "Guardar clave"; return showErr(b, r.error); } if (r.data.warning) toast(r.data.warning); reload(); }); }
      const hu = $("#hu", b); if (hu) { hu.onclick = () => { $("#hbox", b).hidden = false; hu.hidden = true; setTimeout(() => $("#hbox", b).scrollIntoView({ block: "nearest", behavior: "smooth" }), 30); };
        const hk = $("#hk", b); hk.oninput = () => { $("#hs", b).disabled = hk.value.trim().length < 8; };
        on(b, "hdoc", () => open_("helius"));
        on(b, "hs", async () => { const go = $("#hs", b); go.disabled = true; go.textContent = "Comprobando…"; showErr(b, ""); const r = await E.api("POST", "/api/setup/data", { key: hk.value }); hk.value = "";
          if (!r.ok) { go.textContent = "Comprobar y guardar"; return showErr(b, r.error); } toast("Datos mejorados"); reload(); }); }
    } });
  paint(st);
}
/* last step: a real checklist (IA, Datos, Wallet) while the daemon marks setup done and starts the agents (paper unless switched on) */
async function configuring() {
  const tag = "cfg", chips = (n) => `<div class="cfg">${["IA", "Datos", "Wallet"].map((t, i) => `<span class="cfg__i" data-s="${i < n ? "done" : i === n ? "active" : ""}"><i></i>${t}</span>`).join("")}</div>`;
  let funded = false;
  const show = (n, extra) => sheet.open({ tag, title: n > 2 ? "Todo listo" : "Configurando…", step: `4 de ${TOTAL}`, body: `<div class="big"><div class="ring" data-s="${n > 2 ? (funded ? "done" : "wait") : "wait"}">${n > 2 && funded ? "✓" : ""}</div><h3>${n > 2 ? (funded ? "Agentes en marcha" : "Esperando tu dinero") : "Configurando…"}</h3>${chips(n)}${extra || ""}</div>`,
    foot: n > 2 ? `${primary("ok", "Listo")}${funded ? "" : text("addm", "Cómo añadir dinero")}` : null, mount: (b) => { if (n > 2) { on(b, "ok", sheet.close); on(b, "addm", () => F.add()); } } });
  show(0); const r = await E.api("POST", "/api/setup/finish", {});
  if (!r.ok) return sheet.open({ title: "Configurando…", body: `<p class="err">${esc(r.error)}</p>`, foot: second("ok", "Cerrar"), mount: (b) => on(b, "ok", sheet.close) });
  const d = r.data; PF.finishSetup();
  const m = await getMoney(); funded = !!(m && m.chain && m.chain.usdc > 0);
  const hint = funded ? `<p class="hint">${d.mode === "live" ? "Dinero real activado." : "Modo papel: dinero simulado sobre datos reales."} ${d.steps.ai ? "La IA vota cada compra." : "Decide una regla fija (puedes añadir la IA en Ajustes avanzados)."} La primera compra llega cuando aparece un aviso: puede tardar de minutos a horas.</p>`
    : `<p class="hint">Tu wallet aún no tiene USDC. Cuando llegue, los agentes podrán operar con él. ${d.mode === "live" ? "En dinero real no comprarán nada hasta entonces." : "Mientras tanto, en modo papel prueban con dinero simulado: no es el tuyo."}</p>`;
  /* opening a sheet clears its timers, so each step schedules the next one after it is shown */
  const step = (n) => { show(n, n > 2 ? hint : ""); if (n < 3) sheet.later(() => sheet.tag() === tag && step(n + 1), 600); };
  step(1);
}
F.unlock = () => sheet.open({ title: "Desbloquear wallet", body: `<p class="lead">Tu wallet está cifrada. Escribe tu contraseña para que los agentes puedan operar.</p>${passField("pp", "Contraseña")}${errBox()}`, foot: primary("go", "Desbloquear"),
  mount: (b) => { const go = $("#go", b), inp = $("#pp", b); inp.focus(); const run = async () => { go.disabled = true; const r = await E.api("POST", "/api/wallet/unlock", { passphrase: inp.value }); inp.value = ""; go.disabled = false;
    if (!r.ok) return showErr(b, r.error); W = r.data.wallet; if (PF.setupDone === false) return F.setup("ai"); sheet.close(); toast("Wallet desbloqueada"); }; go.onclick = run; inp.onkeydown = (e) => e.key === "Enter" && run(); } });

/* ═════════════ Tu wallet · frase de respaldo (guarded) ═════════════ */
F.wallet = async () => {
  loading("Tu wallet"); const m = await getMoney(), w = (m && m.wallet) || await getWallet();
  if (!w.exists) return sheet.open({ title: "Tu wallet", body: `<p class="lead">Aún no tienes wallet. Créala o importa una para poder usar dinero real.</p>`, foot: `${primary("new", "Crear wallet")}${second("imp", "Importar wallet")}`, mount: (b) => { on(b, "new", () => F.setup("backup")); on(b, "imp", () => F.setup("import")); } });
  if (!w.unlocked) return F.unlock();
  const c = m && m.chain;
  sheet.open({ title: "Tu wallet", body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>Tu dinero nunca sale de tu ordenador</h3></div>${qrSvg(w.qr)}
      <div class="addr"><span>${esc(w.address.slice(0, 22))}<br>${esc(w.address.slice(22))}</span><button class="btn btn--secondary btn--sm" id="cp">Copiar</button></div>
      <div class="costs">${kv("Guardada en", STORE[w.storage] || esc(w.storage))}${c ? kv("SOL", num(c.sol)) + kv("USDC", usd(c.usdc)) : kv("Saldo", "no se pudo leer")}${kv("Modo", live() ? "Dinero real" : "Papel (simulado)")}</div>`,
    foot: `${primary("add", "Añadir dinero")}${second("ph", "Ver frase de respaldo")}`, mount: (b) => { on(b, "cp", () => copy(w.address, "Dirección copiada")); on(b, "add", () => F.add()); on(b, "ph", () => F.phrase()); } });
};
F.phrase = async (words) => {
  if (words) return sheet.open({ title: "Tu frase de respaldo", back: F.wallet, body: `${grid(words)}<p class="hint">Anótala en papel y no la fotografíes.</p>`, foot: second("hide", "Ocultar"), mount: (b) => on(b, "hide", () => { words.length = 0; F.wallet(); }) });
  const w = await getWallet(), need = w.needsPassphrase;
  sheet.open({ title: "Tu frase de respaldo", back: F.wallet, body: `<p class="hint">Quien la vea, puede vaciar tu wallet. Mira que nadie esté mirando tu pantalla.</p>
      <div class="field"><label class="field__label" for="ack">Escribe ${PHRASE_ACK} para continuar</label><input class="input" id="ack" autocomplete="off" spellcheck="false"></div>${need ? passField("pp", "Contraseña") : ""}${errBox()}`,
    foot: primary("go", "Mostrar frase", "disabled"), mount: (b) => { const go = $("#go", b), ack = $("#ack", b), upd = () => { go.disabled = ack.value.trim() !== PHRASE_ACK; }; ack.oninput = upd;
      go.onclick = async () => { go.disabled = true; showErr(b, ""); const r = await E.api("POST", "/api/wallet/reveal", { ack: ack.value.trim(), passphrase: need ? $("#pp", b).value : undefined });
        if (!r.ok) { go.disabled = false; return showErr(b, r.status === 429 ? "Espera unos segundos y vuelve a intentarlo." : r.error); } F.phrase(r.data.words); }; } });
};

/* ═════════════ Tu dinero ═════════════ */
const chainBlock = (c, wlt) => !wlt || !wlt.exists ? "" : !c ? `<p class="hint hint--sm">No se pudo leer tu wallet en Solana (revisa el endpoint RPC en Ajustes avanzados).</p>`
  : `<div class="sec-t">Tu wallet en Solana</div><div class="costs">${kv("SOL", `${num(c.sol)}${c.solUsd ? ` · ${usd(c.sol * c.solUsd)}` : ""}`)}${kv("USDC", usd(c.usdc))}${c.tokens && c.tokens.length ? kv("Otras monedas", `${c.tokens.length}`) : ""}</div>`;
const coinRows = () => E.positions.length ? `<div class="sec-t">Monedas abiertas</div><div class="sellrows">${E.positions.map((p) => `<div class="srow">${coinImg(p.coin, "coin--sm")}<b>${esc(p.coin.t)}</b><em>${usd(E.val(p))} · ${delta(p.pnl, A.pct(p.pnl))}</em></div>`).join("")}</div>` : "";
F.cash = async () => {
  const eq = E.equity(), coins = eq - E.cash, lv = live();
  const render = (m) => sheet.open({ tag: "cash", title: "Tu dinero", body: `<div class="total"><small>Total${lv ? "" : " · simulado"}</small><b>${usd(eq)}</b></div>
      <div class="costs">${kv(lv ? "USDC en tu wallet · se puede retirar" : "Efectivo simulado", usd(E.cash))}${kv("En monedas · valor estimado", usd(coins))}</div>${coinRows()}${chainBlock(m && m.chain, m && m.wallet)}
      <p class="hint hint--sm">${lv ? "Las monedas se valoran al precio de venta estimado, tras comisiones. Necesitas algo de SOL en la wallet para las comisiones de red." : "Modo papel: el dinero es simulado, así que no hay nada que retirar. Tu wallet real no se toca."}</p>`,
    foot: `${primary("add", "Añadir dinero")}${lv || E.positions.length ? `<div class="foot-row">${lv ? second("out", "Retirar") : ""}${E.positions.length ? second("sw", "Vender todo") : ""}</div>` : ""}`,
    mount: (b) => { on(b, "add", () => F.add()); on(b, "out", () => F.withdraw()); on(b, "sw", () => (lv ? F.sellWithdraw() : F.sellAll())); } });
  render(null); const m = await getMoney(); if (sheet.tag() === "cash" && m) render(m);
};

/* ═════════════ Retirar (send SOL / USDC from your wallet to an address you type) ═════════════ */
F.withdraw = async (st) => {
  if (!live()) return sheet.open({ title: "Retirar", body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>Nada que retirar</h3></div><p class="lead">Modo papel: el dinero es simulado, no hay nada que retirar.</p>`, foot: second("ok", "Entendido"), mount: (b) => on(b, "ok", sheet.close) });
  st = st || {}; loading("Retirar");
  const m = await getMoney();
  if (!m || !m.wallet.exists) return sheet.open({ title: "Retirar", body: `<p class="lead">Primero crea o importa tu wallet.</p>`, foot: primary("w", "Tu wallet"), mount: (b) => on(b, "w", F.wallet) });
  if (!m.wallet.unlocked) return F.unlock();
  const c = m.chain; if (!c) return sheet.open({ title: "Retirar", body: `<p class="err">No se puede leer tu wallet en Solana ahora mismo. Revisa el endpoint RPC en Ajustes avanzados.</p>`, foot: second("ok", "Cerrar"), mount: (b) => on(b, "ok", sheet.close) });
  const asset = st.asset || "usdc", RES = 0.01, avail = asset === "usdc" ? c.usdc : Math.max(0, c.sol - RES), fmt = (v) => (asset === "usdc" ? usd(v) : `${num(v)} SOL`);
  sheet.open({ title: "Retirar", body: `<div class="chips">${[["usdc", "USDC"], ["sol", "SOL"]].map(([k, t]) => `<button class="fchip fchip--coin" data-c="${k}" aria-pressed="${asset === k}"><img class="coin coin--xs" src="vendor/logos/${k}.svg" alt="${t}">${t}</button>`).join("")}</div>
      <div class="costs">${kv("Disponible en tu wallet", fmt(avail))}</div>
      <div class="field"><label class="field__label" for="to">Dirección de destino (Solana)</label><input class="input" id="to" value="${esc(st.to || "")}" placeholder="Pega la dirección" autocomplete="off" spellcheck="false"></div>
      <div class="field"><label class="field__label" for="amt">Importe (${asset === "usdc" ? "USDC" : "SOL"})</label><div class="amount"><input class="input" id="amt" inputmode="decimal" value="${st.amt != null ? esc(st.amt) : ""}" autocomplete="off"></div></div>
      <div class="quick"><button class="btn btn--secondary btn--sm" id="all">Todo</button></div>${errBox()}
      <p class="hint hint--sm">${asset === "sol" ? `Se deja ${RES} SOL en la wallet para comisiones. ` : ""}${live() && asset === "usdc" ? "Los agentes compran con el USDC de esta wallet: retirarlo reduce su dinero. " : ""}Una vez enviado no se puede deshacer. Solo red Solana.</p>`,
    foot: primary("go", "Revisar", "disabled"), mount: (b) => {
      $$(".fchip", b).forEach((x) => x.onclick = () => F.withdraw({ asset: x.dataset.c, to: $("#to", b).value }));
      const to = $("#to", b), amt = $("#amt", b), go = $("#go", b), val = () => PF.parseAmt(amt.value);
      const upd = () => { const v = val(), t = to.value.trim(); go.disabled = !(t.length >= 32 && v > 0 && v <= avail + 1e-9); };
      to.oninput = upd; amt.oninput = upd; on(b, "all", () => { amt.value = String(Math.floor(avail * 1e6) / 1e6).replace(".", ","); upd(); }); upd();
      go.onclick = async () => { go.disabled = true; go.textContent = "Comprobando…"; showErr(b, "");
        const r = await E.api("POST", "/api/withdraw/prepare", { asset, to: to.value.trim(), amount: val() });
        go.textContent = "Revisar"; go.disabled = false; if (!r.ok) return showErr(b, r.error); wdReview(r.data.preview, { asset, to: to.value.trim(), amt: amt.value }); }; } });
};
function wdReview(p, st) {
  const fmt = (v) => (p.asset === "usdc" ? usd(v) : `${num(v, 6)} SOL`);
  sheet.open({ title: "Revisar", back: () => F.withdraw(st), body: `<div class="receipt">${kv("Importe", fmt(p.amount))}${kv("Destino", `<span class="mono" style="word-break:break-all">${esc(p.to)}</span>`)}${kv("Comisión Profito", "0 $")}${kv("Red Solana", `${num(p.feeSol, 6)} SOL`)}${p.newAccountSol > 0 ? kv("Cuenta nueva del destinatario", `${num(p.newAccountSol, 6)} SOL`) : ""}</div>
      ${p.warning ? `<p class="err">${esc(p.warning)}</p>` : ""}<p class="hint">Revisa la dirección carácter por carácter. Una vez enviado no se puede deshacer.</p>`,
    foot: `${sell("go", `Enviar ${fmt(p.amount)}`)}${text("no", "Cancelar")}`, mount: (b) => { on(b, "no", sheet.close);
      on(b, "go", async () => { const tag = "wd-" + Date.now(), view = (n, note) => sheet.open({ tag, title: "Retirada", body: steps([["done", "Confirmado"], [n === 0 ? "active" : "done", "Enviando a Solana", note || ""], [n === 2 ? "done" : "", "Completado"]]) + `<p class="hint">No cierres Profito hasta que termine.</p>` });
        view(0); const r = await E.api("POST", "/api/withdraw/confirm", { token: p.token }); V.balance();
        if (!r.ok) return sheet.tag() === tag ? sheet.open({ title: "Retirada", body: steps([["done", "Confirmado"], ["fail", "No se pudo enviar", ""], ["", "Completado"]]) + `<p class="err">${esc(r.error)}</p><p class="hint">Tu dinero no se ha movido, salvo que el error diga lo contrario. Mira Movimientos para comprobarlo.</p>`, foot: primary("again", "Volver"), mount: (c) => on(c, "again", () => F.withdraw(st)) }) : toast("No se pudo enviar: " + r.error);
        const d = r.data.done;
        if (sheet.tag() === tag) sheet.open({ title: "Retirada", body: done("Enviado", `${fmt(d.amount)} a ${esc(short(p.to))}.`) + `<div style="align-self:center">${link(d.signature)}</div>`, foot: primary("ok", "Listo"), mount: (c) => on(c, "ok", sheet.close) }); else toast("Retirada completada"); }); } });
}
F.sellWithdraw = () => {                                   /* sell every coin, then send the USDC */
  const list = E.positions.slice(); if (!list.length) return F.withdraw();
  sheet.open({ title: "Vender todo y retirar", body: `<p class="lead">Venderemos <b>${list.length} ${list.length === 1 ? "moneda" : "monedas"}</b> (~${usd(list.reduce((s, p) => s + E.val(p), 0))}) y pausaremos los agentes. Luego eliges a qué dirección enviar el USDC. El precio puede variar.</p>`, foot: `${sell("go", "Vender todo")}${text("no", "Mejor no")}`,
    mount: (b) => { on(b, "no", () => F.withdraw()); on(b, "go", () => F.sellAll(true)); } });
};

/* ═════════════ Añadir dinero (send USDC / SOL to your address; card on-ramp = external placeholder) ═════════════ */
const D = { tab: "send", coin: "usdc" };
F.add = async (first, tab) => {
  if (tab) D.tab = tab; loading("Añadir dinero", { step: first ? `4 de ${TOTAL}` : "" });
  const w = await getWallet();
  if (!w.exists) return sheet.open({ title: "Añadir dinero", body: `<p class="lead">Primero crea o importa tu wallet: ahí es donde recibirás el dinero.</p>`, foot: `${primary("new", "Crear wallet")}${second("imp", "Importar wallet")}`, mount: (b) => { on(b, "new", () => F.setup("backup")); on(b, "imp", () => F.setup("import")); } });
  const addr = w.address || "";
  sheet.open({ title: "Añadir dinero", step: first ? `4 de ${TOTAL}` : "", body: `<div class="seg" id="dt"><button data-t="send">Enviar (gratis)</button><button data-t="buy">Comprar</button></div><div class="col" id="dpane"></div>`,
    foot: `${primary("go", "")}${first ? text("later", "") : ""}`, mount: (b) => {
      const pane = $("#dpane", b), go = $("#go", b), later = $("#later", b);
      const paint = () => { $$("#dt button", b).forEach((x) => x.setAttribute("aria-pressed", x.dataset.t === D.tab));
        if (D.tab === "buy") { pane.innerHTML = `<p class="lead">Lo más barato es enviar USDC o SOL desde tu exchange (gratis, pestaña Enviar). Si no tienes, puedes comprar USDC con tarjeta o Apple Pay en un proveedor externo. Se abre en tu navegador con tu dirección ya puesta (solo red Solana).</p><p class="hint">El proveedor cobra su comisión y puede pedirte verificar tu identidad: es cosa suya, Profito no interviene ni cobra nada. Suele haber un mínimo de 20–30 $; para menos, envía USDC desde un exchange.</p>`;
          go.textContent = "Abrir proveedor en el navegador"; go.disabled = !addr; go.onclick = () => open_("onramp"); if (later) later.textContent = "Continuar sin añadir dinero"; return; }
        pane.innerHTML = `<div class="chips">${[["usdc", "USDC"], ["sol", "SOL"]].map(([k, t]) => `<button class="fchip fchip--coin" data-c="${k}" aria-pressed="${D.coin === k}"><img class="coin coin--xs" src="vendor/logos/${k}.svg" alt="${t}">${t}</button>`).join("")}</div>
          ${w.unlocked || w.address ? qrSvg(w.qr) : ""}<div class="addr"><span>${esc(addr.slice(0, 22))}<br>${esc(addr.slice(22))}</span><button class="btn btn--secondary btn--sm" id="cp">Copiar</button></div>
          <p class="err">Solo red Solana. Otras redes se pierden.</p>
          <div class="costs">${kv("Profito", "0 $")}${kv("Red Solana", "~0,001 $ por operación + comisión del pool")}${kv("Para operar", "USDC (las compras) y ≈ 0,05 SOL (comisiones)")}${kv("Llega en", "unos segundos")}</div>`;
        $$(".fchip", pane).forEach((x) => x.onclick = () => { D.coin = x.dataset.c; paint(); }); $("#cp", pane).onclick = () => copy(addr, "Dirección copiada");
        go.textContent = first ? "Ya he enviado el dinero" : "Cerrar"; go.disabled = !addr; go.onclick = () => (first ? F.setup("cfg") : sheet.close()); if (later) later.textContent = "Más tarde"; };
      $$("#dt button", b).forEach((x) => x.onclick = () => { D.tab = x.dataset.t; paint(); }); on(b, "later", () => F.setup("cfg")); paint(); } });
};

/* ═════════════ Vender (live-aware: errors are shown, the sale can take a while) ═════════════ */
F.sellAll = (thenWithdraw) => {
  const list = E.positions.slice(), val = list.reduce((s, p) => s + E.val(p), 0), lv = live();
  if (!list.length) return toast("Nada que vender");
  const row = (p, st) => `<div class="srow" id="sr-${p.id}">${coinImg(p.coin, "coin--sm")}<b>${esc(p.coin.t)}</b><em>${st || delta(p.pnl, A.pct(p.pnl))}</em></div>`;
  sheet.open({ tag: "sellall", title: "Vender todo", body: `<p class="lead">Venderemos <b>${list.length} ${list.length === 1 ? "moneda" : "monedas"}</b> (~${usd(val)}) y pausaremos los agentes. El precio puede variar${lv ? "; con dinero real puede tardar un minuto" : ""}.</p><div class="sellrows">${list.map((p) => row(p)).join("")}</div>${errBox()}`,
    foot: `${sell("go", "Vender todo")}${text("no", "Mejor no")}`, mount: (b) => { on(b, "no", sheet.close);
      on(b, "go", () => { $(".sheet__foot", b).innerHTML = sell("x", "Vendiendo…", "disabled"); $(".sheet__step", b).textContent = `0 de ${list.length}`; list.forEach((p) => { $(`#sr-${p.id} em`, b).textContent = "Vendiendo…"; });
        E.sellAll((i, n, p) => { if (sheet.tag() !== "sellall") return; if (p) $(`#sr-${p.id} em`, b).textContent = "Vendida"; $(".sheet__step", b).textContent = `${i} de ${n}`; },
          (r) => { if (sheet.tag() !== "sellall") return; const left = E.positions.filter((p) => list.some((l) => l.id === p.id));
            if (!r.ok || left.length) { $(".sheet__foot", b).innerHTML = second("ok", "Cerrar"); on(b, "ok", sheet.close); left.forEach((p) => { const e = $(`#sr-${p.id} em`, b); if (e) e.textContent = "No se pudo"; }); return showErr(b, (r.error || `No se pudieron vender ${left.length} ${left.length === 1 ? "moneda" : "monedas"}.`) + " Los agentes lo seguirán intentando."); }
            sheet.later(() => thenWithdraw === true ? F.withdraw() : sheet.open({ tag: "", title: "Vender todo", body: done("Listo", `Tienes ${usd(E.cash)} en efectivo.`), foot: `${primary("rs", "Reanudar agentes")}${lv ? second("wd", "Retirar") : second("ok", "Cerrar")}`, mount: (c) => { on(c, "rs", () => { F.resume(); sheet.close(); }); on(c, "wd", () => F.withdraw()); on(c, "ok", sheet.close); } }), 500); }); }); } });
};
F.sellCoin = (id) => {
  const p = E.positions.find((x) => x.id == id); if (!p) return;
  sheet.open({ title: `Vender ${esc(p.coin.t)}`, body: `<div class="coinrow">${coinImg(p.coin)}<div><b>${esc(p.coin.t)}</b><small>${A.usd(E.val(p), 2)} ahora</small></div></div><div class="receipt">${kv("Pagaste", usd(p.cost))}${kv("Vale ahora (estimado)", usd(E.val(p)))}${kv("Resultado estimado", delta(E.val(p) - p.cost, A.susd(E.val(p) - p.cost)))}</div><p class="hint">Si la vendes, el agente deja de vigilarla. El importe final puede variar un poco con el precio.</p>${errBox()}`,
    foot: `${sell("go", `Vender ${esc(p.coin.t)}`)}${text("no", "Mejor no")}`, mount: (b) => { on(b, "no", sheet.close); on(b, "go", async () => { const go = $("#go", b); go.disabled = true; go.textContent = "Vendiendo…";
      const r = await E.sell(p); if (r.ok) { if (sheet.isOpen()) sheet.close(); const t = r.trade; toast(t ? `${p.coin.t} vendida · recibes ${usd(t.proceeds != null ? t.proceeds : t.cost + t.usd)} (${A.susd(t.usd)} neto)` : `${p.coin.t} vendida`); } else { go.disabled = false; go.textContent = `Vender ${p.coin.t}`; if (sheet.isOpen()) showErr(b, r.status === 409 ? "Ya se está vendiendo." : r.error); else toast("No se pudo vender: " + r.error); } }); } });
};

/* ═════════════ Movimientos (from the database) · recibo · venta ═════════════ */
F.moves = async (flt = "all") => {
  if (!F._mv || flt === "all" && !F._mvFresh) { loading("Movimientos"); const r = await E.api("GET", "/api/movements"); F._mv = r.ok ? r.data.items : []; F._mvFresh = true; setTimeout(() => (F._mvFresh = false), 5000); }
  const oldest = Math.min(Date.now(), ...F._mv.map((m) => m.ts)) - 1;      /* the simulated starting deposit is the oldest row, never pinned above newer ones */
  const all = [...F._mv, ...(live() ? [] : S.moves.map((m) => ({ ...m, ts: oldest })))].sort((a, b) => b.ts - a.ts), list = all.filter((m) => flt === "all" || (flt === "money" ? m.k !== "op" : m.k === "op"));
  sheet.open({ title: "Movimientos", body: `<div class="chips">${[["all", "Todo"], ["money", "Dinero"], ["ops", "Operaciones"]].map(([k, l]) => `<button class="fchip" data-f="${k}" aria-pressed="${k === flt}">${l}</button>`).join("")}</div>
      <div>${list.length ? list.map((m) => `<button class="mrow" data-m="${esc(m.id)}"><span class="mrow__l">${m.coin ? coinImg(m.coin, "coin--sm") : ""}<div><b>${esc(m.title)}</b><small>${esc(m.sub)} · ${A.dshort(m.ts)}</small></div></span><span class="mrow__r"><b>${m.amt > 0 ? "+" : "−"}${usd(Math.abs(m.amt))}</b></span></button>`).join("") : `<p class="hint">Todavía no hay movimientos.</p>`}</div>`,
    foot: `${text("csv", "Exportar (CSV)")}<p class="sheet__note">Cada venta puede ser un hecho imponible. Consulta a un asesor.</p>`,
    mount: (b) => { $$("[data-f]", b).forEach((x) => x.onclick = () => F.moves(x.dataset.f)); $$("[data-m]", b).forEach((x) => x.onclick = () => F.receipt(all.find((m) => String(m.id) === x.dataset.m)));
      on(b, "csv", async () => { const btn = $("#csv", b); btn.disabled = true;
        try { const r = await fetch("/api/movements.csv", { headers: { "X-Profito": "1" } }); if (!r.ok) throw new Error(); const txt = await r.text(), n = Math.max(0, txt.trim().split("\n").length - 1);
          if (!n) toast("No hay movimientos que exportar todavía");
          else if (document.documentElement.dataset.shell) { await navigator.clipboard.writeText(txt); toast(`${n} ${n === 1 ? "movimiento copiado" : "movimientos copiados"} al portapapeles: pégalos en una hoja de cálculo`); }
          else { const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([txt], { type: "text/csv" })); a.download = "profito-movimientos.csv"; document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(a.href), 4000); toast(`Descargado profito-movimientos.csv (${n} ${n === 1 ? "fila" : "filas"})`); }
        } catch (_) { toast("No se pudo exportar el CSV. Prueba otra vez"); } btn.disabled = false; }); } });
};
const origReceipt = F.receipt;
F.receipt = (m, back) => { origReceipt(m, back); const a = $("a.link", sheet.box); if (!a) return; a.removeAttribute("onclick"); a.onclick = null;
  if (m && m.sig) { a.href = explorer(m.sig); a.target = "_blank"; a.rel = "noopener noreferrer"; } else a.hidden = true; };
const REASON = { takeProfit: "Llegó al objetivo y el Agente de venta aseguró la ganancia.", trailingStop: "Subió y luego retrocedió: el freno móvil aseguró lo ganado.", stopLoss: "Cayó hasta tu límite de pérdida y salimos para no perder más.", timeout: "Pasó el tiempo máximo sin avanzar y salimos.", manual: "La vendiste tú.", stale: "Dejamos de recibir su precio (o desapareció de la fuente de datos) y salimos con prudencia." };
/* a sale can leave a net loss even when it hit the target (fees + slippage): never say it "asegura" or "aseguró" a gain then */
const REASON_LOSS = { takeProfit: "Llegó al objetivo, pero con las comisiones y el deslizamiento el resultado neto quedó en una pequeña pérdida.", trailingStop: "Subió y luego retrocedió: el freno móvil salió a tiempo, pero tras los costes el resultado neto es una pérdida.", timeout: "Pasó el tiempo máximo sin avanzar y salimos; con los costes quedó una pequeña pérdida." };
F.trade = (t) => {
  if (!t) return; const reason = t.rug ? `El creador de la moneda se llevó el dinero del fondo. Salimos lo más rápido posible. Lo máximo que podías perder en esta compra: ${usd(t.cost)} (tu límite por compra).` : (t.usd < 0 && REASON_LOSS[t.reason]) || REASON[t.reason] || (t.manual ? REASON.manual : REASON.takeProfit);
  sheet.open({ title: `Venta ${esc(t.coin.t)}`, body: `<div class="coinrow">${coinImg(t.coin)}<div><b>${esc(t.coin.t)}</b><small>${A.dlong(t.closedAt)}</small></div></div>
      <div class="receipt">${kv("Pagaste", usd(t.cost))}${kv("Recibiste", usd(t.proceeds != null ? t.proceeds : t.cost + t.usd))}${kv("Resultado neto", delta(t.usd, A.susd(t.usd)))}${kv("Costes incluidos (estimado)", `≈ ${usd(t.cost * 0.06)}`)}${kv("Valor de mercado", `${A.mc(t.mc0)} → ${A.mc(t.mc1)}`)}</div>
      <p class="hint">${esc(reason)}</p>${t.trader && !t.manual ? `<p class="hint hint--sm">Aviso de ${esc(t.trader.handle)} · ${esc(t.trader.crit)}</p>` : ""}${t.buyTx || t.sellTx ? `<p class="hint hint--sm">${link(t.buyTx, "Compra en Solscan")} ${link(t.sellTx, "Venta en Solscan")}</p>` : ""}`,
    foot: text("rp", "Reportar en GitHub"), mount: (b) => on(b, "rp", () => E.api("POST", "/api/open_url", { url: "https://github.com/uor6780/profito/issues" }).then((r) => { if (!r.ok) window.open("https://github.com/uor6780/profito/issues", "_blank", "noopener"); })) });
};

/* ═════════════ Ajustes avanzados: modo, límites, RPC, logs ═════════════ */
F.adv = async () => {
  loading("Ajustes avanzados"); const r = await E.api("GET", "/api/settings"); if (!r.ok) return toast(r.error);
  const s = r.data, lv = s.mode === "live", L = s.limits, rk = E.RISK[E.risk];
  sheet.open({ title: "Ajustes avanzados", body: `
    <div class="sec-t">Dinero</div><div class="list-rows"><div class="lrow"><span>${lv ? "Dinero real" : "Modo papel"}<small>${lv ? "Los agentes operan con los USDC de tu wallet" : "Dinero simulado: no se envía nada a la blockchain"}</small></span>${lv ? `<button class="link" id="topaper">Volver a papel</button>` : `<button class="link" id="tolive">Activar dinero real…</button>`}</div></div>
    <div class="sec-t">Riesgo (se cambia en Control)</div><div class="list-rows">${kv("Por compra", `${Math.round(rk.pct * 100)} %`)}${kv("Monedas a la vez", rk.coins)}${kv("Parar si hoy pierdes", `${Math.round(rk.stop * 100)} %`)}</div>
    <div class="sec-t">Límites de dinero real (en profito.toml)</div><div class="list-rows">${kv("Máx. por compra", usd(L.maxUsdPerBuy, 0))}${kv("Máx. SOL por operación", num(L.maxSolPerTx))}${kv("Deslizamiento compra / venta", `${num(L.buySlippageBps / 100, 2)} % / ${num(L.sellSlippageBps / 100, 2)} %`)}${kv("Impacto máx. en precio", `${Math.round(L.maxPriceImpact * 100)} %`)}${kv("SOL de reserva", num(L.minSolReserve))}${kv("Prioridad de la red", `${esc(L.priorityLevel)} · máx. ${num(L.priorityMaxLamports, 0)} lamports`)}</div>
    <div class="sec-t">Conexión</div><div class="list-rows"><div class="lrow"><span>Endpoint RPC<small>${s.rpcDefault ? "Automático" : "Personalizado"} · ${esc(s.rpcHost)}</small></span><button class="link" id="rpc">Cambiar</button></div></div>
    <div class="sec-t">Archivos</div><div class="list-rows"><div class="lrow"><span>Configuración<small class="path">${esc(s.config)} (junto al programa)</small></span></div><button class="lrow lrow--chev" data-g="logs"><span>Registro de actividad</span><span></span></button></div>`,
    mount: (b) => { on(b, "rpc", F.rpc); $$("[data-g]", b).forEach((x) => x.onclick = F.logs); on(b, "tolive", () => F.liveConfirm(s)); on(b, "topaper", () => F.paperConfirm()); } });
};
F.liveConfirm = (s) => {
  const rk = E.RISK[E.risk], L = s.limits;
  sheet.open({ title: "Dinero real · la IA puede equivocarse", back: F.adv, body: `<p class="lead">Con dinero real, los agentes comprarán y venderán con los USDC de tu wallet <b>sin pedirte permiso en cada operación</b>.</p>
      <ul class="hint" style="padding-left:1.1em;display:grid;gap:6px"><li>Las memecoins pueden perder casi todo su valor en segundos. <b>Puedes perder todo lo que pongas.</b></li><li>La IA y las reglas se equivocan. Una estafa puede atraparte antes de que salgas.</li><li>Profito es de código abierto, sin garantías ni asesoramiento financiero.</li><li>Usa una wallet solo con dinero que puedas perder. Empieza con poco.</li></ul>
      <div class="costs">${kv("Por compra", `${Math.round(rk.pct * 100)} % de tu dinero (máx. ${usd(L.maxUsdPerBuy, 0)})`)}${kv("Monedas a la vez", `hasta ${rk.coins}`)}${kv("Se frena si hoy pierdes", `${Math.round(rk.stop * 100)} %`)}${kv("Máx. SOL por operación", num(L.maxSolPerTx))}</div>
      <div class="field"><label class="field__label" for="ack">Escribe ${LIVE_ACK} para activarlo</label><input class="input" id="ack" autocomplete="off" spellcheck="false"></div>${errBox()}`,
    foot: `${sell("go", "Activar dinero real", "disabled")}${text("no", "Mejor no")}`, mount: (b) => { const go = $("#go", b), ack = $("#ack", b); ack.oninput = () => { go.disabled = ack.value.trim() !== LIVE_ACK; }; on(b, "no", F.adv);
      go.onclick = async () => { go.disabled = true; showErr(b, ""); const r = await E.api("POST", "/api/mode", { mode: "live", confirm: ack.value.trim() }); if (!r.ok) { go.disabled = false; return showErr(b, r.error); } restarting("Activando dinero real…"); }; } });
};
F.paperConfirm = () => sheet.open({ title: "Volver al modo papel", back: F.adv, body: `<p class="lead">Los agentes dejarán de usar tu wallet y pasarán a dinero simulado. Tu dinero real no se toca.</p><p class="hint">Si tienes monedas abiertas, véndelas antes: en modo papel nadie las vigilaría.</p>${errBox()}`, foot: `${primary("go", "Volver a papel")}${text("no", "Cancelar")}`,
  mount: (b) => { on(b, "no", F.adv); on(b, "go", async () => { const r = await E.api("POST", "/api/mode", { mode: "paper" }); if (!r.ok) return showErr(b, r.error); restarting("Cambiando a modo papel…"); }); } });
function restarting(t) { sheet.open({ title: t, body: `<p class="lead">Profito se reinicia en el nuevo modo. Esta pantalla se recarga sola.</p>` }); setTimeout(() => sheet.isOpen() && location.reload(), 12000); }
F.rpc = async () => {
  const r = await E.api("GET", "/api/settings"); const s = r.data || {};
  sheet.open({ title: "Endpoint RPC", back: F.adv, body: `<div class="field"><label class="field__label" for="ep">Dirección (https://…)</label><input class="input" id="ep" placeholder="${s.rpcDefault ? "Automático: " + esc(s.rpcHost || "") : esc(s.rpcHost || "")}" autocomplete="off" spellcheck="false"></div>${errBox()}
      <p class="hint hint--sm">Se usa para leer saldos y enviar operaciones. Muchas direcciones RPC incluyen una clave privada: Profito no la muestra ni la guarda en logs (solo el servidor).</p>`,
    foot: `${primary("ok", "Guardar")}${s.rpcDefault ? "" : text("def", "Usar el automático")}`, mount: (b) => { const save = async (v) => { const r = await E.api("POST", "/api/settings", { rpcUrl: v }); if (!r.ok) return showErr(b, r.error); toast("Endpoint guardado"); F.adv(); };
      on(b, "ok", () => save($("#ep", b).value.trim())); on(b, "def", () => save("")); } });
};
F.logs = () => { const rows = E.feed.slice(0, 80).map((r) => [new Date(r.ts).toLocaleTimeString("es-ES"), (A.AGENTS[r.agent] || {}).short || r.agent, r.title || (r.coin && r.coin.t) || r.kind, r.sub]);
  sheet.open({ title: "Registro de actividad", back: F.adv, body: rows.length ? `<ul class="logs">${rows.map(([t, a, m, s]) => `<li><time>${esc(t)}</time><b>${esc(a)}</b><span>${esc(m)}${s ? " · " + esc(s) : ""}</span></li>`).join("")}</ul>` : `<p class="hint">Aún no hay actividad.</p>`,
    foot: second("cp", "Copiar"), mount: (b) => on(b, "cp", () => copy(rows.map((r) => r.filter(Boolean).join(" · ")).join("\n"), "Copiado"))}); };

/* honest placeholders for what is not built yet */
F.usage = () => sheet.open({ title: "Uso", body: `<p class="lead">Profito: 0 $. IA: tu clave de Typesafe, normalmente < 1 $/mes, o gratis sin IA.</p><p class="hint">El contador de gasto llega en una versión posterior.</p>`, foot: second("ok", "Cerrar"), mount: (b) => on(b, "ok", sheet.close) });
F.pair = () => sheet.open({ title: "Conectar móvil", body: `<p class="lead">Controlar Profito desde el móvil llega en una versión posterior.</p><p class="hint">Por seguridad, hoy Profito solo se puede controlar desde este ordenador.</p>`, foot: second("ok", "Cerrar"), mount: (b) => on(b, "ok", sheet.close) });

/* mode banner + first-run hooks */
PF.modeBanner = () => { const t = $("#modetxt"); if (!t) return; t.textContent = live() ? "Dinero real: la IA puede equivocarse." : "Modo papel: dinero simulado."; t.style.color = live() ? "var(--sell, #e5484d)" : ""; };
PF.afterBoot = async () => { const w = await getWallet();
  if (w.exists && !w.unlocked && w.needsPassphrase) return F.unlock();
  if (PF.setupDone === false) F.setupResume();           /* a reload during first run picks setup up again */
  PF.checkApp && PF.checkApp(); };
})();
