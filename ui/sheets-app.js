/* v4.0 · sheets-app.js — the self-hosted app's own sheets: Uso · Tu wallet (+ guarded phrase) · Conectar móvil · Ajustes avanzados (+ traders, logs) · Ayuda · openSheet router.
 * Leptos port: `ui/usage.rs`, `ui/wallet.rs`, `ui/pair.rs`, `ui/advanced/*.rs`. Settings persist to config.toml via a Tauri command. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv, parseAmt, avatarImg } = PF;
const { primary, second, text, on, done, usd, qr, wordGrid, ADDR } = PF.ui;
const sw = (id, on_, label) => `<label class="sw"><input type="checkbox" id="${id}" ${on_ ? "checked" : ""} aria-label="${label}"></label>`;
const CONFIG = "~/Library/Application Support/Profito/config.toml";

/* ───────── Uso: this month's AI + data cost, paid by you to the providers, plus a spending cap ───────── */
const USE = { ai: 1.12, data: 0.72, tokens: "28 M" };
F.usage = () => {
  const tot = USE.ai + USE.data;
  sheet.open({ title: "Uso", body: `<div class="total"><small>Este mes</small><b>${usd(tot)}</b></div>
      <div class="meter"><i style="width:${Math.min(100, (tot / S.cap) * 100)}%"></i></div><p class="hint hint--sm meter__t" id="mt">de ${S.cap ? usd(S.cap, 0) : "sin"} límite</p>
      <div class="costs">${kv(`IA · ${USE.tokens} tokens`, usd(USE.ai))}${kv("Datos de Solana", usd(USE.data))}${kv("Profito", "0 $")}</div>
      <div class="wallet"><span>Tarjeta •••• 4242</span><b>Cobro directo de los proveedores</b></div>
      <div class="sec-t">Límite de gasto al mes</div>
      <div class="quick" id="cap">${[3, 5, 10, 0].map((v) => `<button class="btn btn--secondary btn--sm" data-v="${v}" aria-pressed="${v === S.cap}">${v ? v + " $" : "Sin límite"}</button>`).join("")}</div>
      <p class="hint hint--sm">Al llegar al límite, el Agente de compra se detiene. Los de venta siguen.</p>`,
    foot: `${primary("ok", "Guardar límite")}${text("card", "Cambiar tarjeta")}`,
    mount: (b) => { let cap = S.cap; $$("#cap .btn", b).forEach((x) => x.onclick = () => { cap = +x.dataset.v; $$("#cap .btn", b).forEach((y) => y.setAttribute("aria-pressed", y === x)); $("#mt", b).textContent = `de ${cap ? usd(cap, 0) : "sin"} límite`; $(".meter i", b).style.width = Math.min(100, (tot / (cap || 1e9)) * 100) + "%"; });
      on(b, "ok", () => { S.cap = cap; sheet.close(); toast(cap ? `Límite de ${usd(cap, 0)} al mes guardado` : "Sin límite de gasto"); }); on(b, "card", () => F.setup("ai", { filled: true })); } });
};

/* ───────── Tu wallet ───────── */
F.wallet = () => sheet.open({ title: "Tu wallet", body: `<div class="big big--tight"><img class="hero-logo hero-logo--sm" src="brand/tree-white.svg" alt=""><h3>Tu dinero nunca sale de tu ordenador</h3></div>
    <div class="addr"><span>${ADDR.slice(0, 18)}<br>${ADDR.slice(18)}</span><button class="btn btn--secondary btn--sm" id="cp">Copiar</button></div>
    <div class="costs">${kv("Guardada en", "llavero de macOS")}${kv("Total", usd(E.equity()))}</div>`,
  foot: `${primary("add", "Añadir dinero")}${second("ph", "Ver frase de respaldo")}`, mount: (b) => { on(b, "cp", () => toast("Dirección copiada")); on(b, "add", () => F.add()); on(b, "ph", () => F.phrase()); } });
F.phrase = (shown) => shown
  ? sheet.open({ title: "Tu frase de respaldo", back: F.wallet, body: `${wordGrid()}<p class="hint">Anótala en papel y no la fotografíes.</p>`, foot: second("hide", "Ocultar"), mount: (b) => on(b, "hide", F.wallet) })
  : sheet.open({ title: "Tu frase de respaldo", back: F.wallet, body: `${wordGrid(true)}<p class="hint">Quien la vea, puede vaciar tu wallet. Mira que nadie esté mirando tu pantalla.</p>`, foot: primary("go", "Verificar con Touch ID"), mount: (b) => on(b, "go", () => F.phrase(true)) });

/* ───────── Conectar móvil ───────── */
F.pair = (paired = !!S.phone) => {
  if (!paired) { const tag = "pair"; sheet.open({ tag, title: "Conectar móvil", body: `${qr(23)}<p class="hint pair__t">Escanéalo con Profito en tu móvil</p><div class="costs">${kv("Conexión", "directa y cifrada")}${kv("Caduca en", "1:58")}</div>`, foot: second("cl", "Cancelar"), mount: (b) => on(b, "cl", sheet.close) });
    sheet.later(() => { if (sheet.tag() === tag) { S.phone = { name: "iPhone de Ana", ts: Date.now() }; V.phone(); F.pair(true); } }, 4500); return; }
  sheet.open({ title: "Conectar móvil", body: `<div class="list-rows"><div class="lrow"><span class="dev"><i class="dot"></i><b>${S.phone ? S.phone.name : "iPhone de Ana"}</b><small>Conectado · ahora</small></span><button class="link" id="off">Desconectar</button></div></div>
    <p class="hint hint--sm">Desde el móvil puedes Pausar, Vender todo y cambiar el riesgo.</p>`, foot: second("more", "Conectar otro móvil"),
  mount: (b) => { on(b, "off", () => { S.phone = null; V.phone(); sheet.close(); toast("Móvil desconectado"); }); on(b, "more", () => F.pair(false)); } });
};

/* ───────── Ajustes avanzados ───────── */
const numRow = (id, t, v, u) => `<div class="lrow"><span>${t}</span><span class="numin"><input class="input input--s" id="${id}" inputmode="decimal" value="${v}" aria-label="${t}"><em>${u}</em></span></div>`;
F.adv = () => { const r = E.RISK[E.risk];
  sheet.open({ title: "Ajustes avanzados", body: `
    <div class="sec-t">Riesgo</div><div class="list-rows">${numRow("n1", "Por compra", Math.round(r.pct * 100), "%")}${numRow("n2", "Monedas a la vez", r.coins, "")}${numRow("n3", "Parar si hoy pierdes", Math.round(r.stop * 100), "%")}${numRow("n4", "Vender con ganancia de", 25, "%")}</div>
    <div class="sec-t">Estrategias</div><div class="list-rows">${[["Comprar con un solo aviso", 1], ["Salir ante posible estafa", 1], ["Vender ganancias parciales", 1], ["Avisos de redes sociales", 0]].map(([t, d], i) => `<div class="lrow"><span>${t}</span>${sw("st" + i, d, t)}</div>`).join("")}</div>
    <div class="sec-t">Traders</div><div class="list-rows"><button class="lrow lrow--chev" data-g="traders"><span>Wallets de traders<small>${A.TRADERS.length} activas</small></span><span></span></button></div>
    <div class="sec-t">Modelo</div><div class="list-rows"><div class="lrow"><span>Decide con</span><select class="input input--s input--sel" id="model" aria-label="Modelo"><option>Typesafe</option><option>Otro (API compatible)</option></select></div></div>
    <div class="sec-t">Conexión</div><div class="list-rows"><div class="lrow"><span>Endpoint RPC<small>Automático · Solana</small></span><button class="link" id="rpc">Cambiar</button></div></div>
    <div class="sec-t">Archivos</div><div class="list-rows"><div class="lrow"><span>Configuración<small class="path">${CONFIG}</small></span></div><button class="lrow lrow--chev" data-g="logs"><span>Logs</span><span></span></button></div>`,
    foot: `${primary("save", "Guardar")}${second("open", "Abrir carpeta de configuración")}`,
    mount: (b) => { $$("[data-g]", b).forEach((x) => x.onclick = () => ({ traders: F.traders, logs: F.logs })[x.dataset.g]()); on(b, "rpc", () => F.rpc()); on(b, "save", () => { sheet.close(); toast("Guardado en config.toml"); }); on(b, "open", () => toast("Se abre la carpeta en Finder")); } });
};
F.rpc = () => sheet.open({ title: "Endpoint RPC", back: F.adv, body: `<div class="field"><label class="field__label" for="ep">Dirección</label><input class="input" id="ep" value="https://rpc.solana.example/v1" autocomplete="off" spellcheck="false"></div><p class="hint hint--sm">Déjalo vacío para usar el automático.</p>`, foot: primary("ok", "Guardar"), mount: (b) => on(b, "ok", F.adv) });

/* traders: avatar + handle + short address + switch; row opens edit; "Añadir wallet" */
const short = (t, i) => ["8fQ2", "3mTk", "Zp7c", "Hx4v", "9bNw", "2rLd", "Ke6s", "Yt1j"][i % 8] + "…" + ["a91x", "c4Rw", "7Qm2", "pD3f", "uV8h", "n0Ez", "Gb5k", "wT2y"][i % 8];
F.traders = () => sheet.open({ title: "Wallets de traders", back: F.adv, body: `<div class="list-rows">${A.TRADERS.map((t, i) => `<div class="lrow lrow--trader" data-i="${i}"><button class="trader" data-e="${i}">${avatarImg(t)}<span><b>${t.handle}</b><small>${short(t, i)} · ${t.crit}</small></span></button>${sw("tw" + i, i !== 6, t.handle)}</div>`).join("")}</div>`,
  foot: primary("add", "Añadir wallet"), mount: (b) => { on(b, "add", () => F.traderEdit(-1)); $$("[data-e]", b).forEach((x) => x.onclick = () => F.traderEdit(+x.dataset.e)); } });
F.traderEdit = (i) => { const t = A.TRADERS[i];
  sheet.open({ title: t ? "Editar wallet" : "Añadir wallet", back: F.traders, body: `${t ? `<div class="coinrow">${avatarImg(t)}<div><b>${t.handle}</b><small>${t.crit}</small></div></div>` : ""}
    <div class="field"><label class="field__label" for="tn">Nombre</label><input class="input" id="tn" value="${t ? t.handle : ""}" placeholder="@usuario" autocomplete="off"></div>
    <div class="field"><label class="field__label" for="ta">Dirección Solana</label><input class="input" id="ta" value="${t ? ADDR.slice(0, 4) + short(t, i) + ADDR.slice(-4) : ""}" placeholder="Pega la dirección" autocomplete="off" spellcheck="false"></div>`,
    foot: `${primary("ok", t ? "Guardar" : "Añadir")}${t ? text("rm", "Quitar de la lista", "textbtn--down") : ""}`, mount: (b) => { on(b, "ok", F.traders); on(b, "rm", () => { F.traders(); toast("Wallet quitada"); }); } });
};
const LOGS = [["12:04:11", "Compra", "aviso de @valecruz · MOCHI · 40 $"], ["12:04:12", "Venta 1", "recibe MOCHI"], ["12:03:58", "Venta 1", "mirando GLORP +8 %"], ["12:03:20", "Venta 1", "vende KIWI +12 $"], ["12:02:47", "IA", "decisión en 0,3 s"], ["12:01:09", "Datos", "RPC conectado"], ["12:01:08", "Wallet", "desbloqueada con el llavero"], ["12:01:07", "App", "Profito v0.9.2 iniciado"]];
F.logs = () => sheet.open({ title: "Logs", back: F.adv, body: `<ul class="logs">${LOGS.map(([t, a, m]) => `<li><time>${t}</time><b>${a}</b><span>${m}</span></li>`).join("")}</ul>`, foot: `${second("cp", "Copiar logs")}${text("op", "Abrir archivo")}`, mount: (b) => { on(b, "cp", () => toast("Logs copiados")); on(b, "op", () => toast("Se abre profito.log")); } });

/* ───────── Ayuda ───────── */
F.help = () => sheet.open({ title: "Ayuda", body: `<div class="list-rows"><button class="lrow lrow--chev" data-h="how"><span>Cómo funciona</span><span></span></button><button class="lrow lrow--chev" data-h="logs"><span>Ver logs</span><span></span></button><button class="lrow lrow--chev" data-h="gh"><span>Reportar un problema en GitHub</span><span></span></button></div><p class="hint hint--sm">No hay soporte de pago: Profito es de código abierto y lo mantiene su comunidad.</p>`,
  mount: (b) => $$("[data-h]", b).forEach((x) => x.onclick = () => ({ how: F.how, logs: F.logs, gh: () => toast("Se abre GitHub en tu navegador") })[x.dataset.h]()) });

/* ───────── ?sheet=name opens any sheet directly (review + deep links) ───────── */
const max = () => Math.floor(E.cash * 100) / 100;
PF.openSheet = (n) => ({ welcome: () => F.setup(1), import: () => F.setup("import"), importfilled: () => F.setup("import", { filled: true }), backup: () => F.setup("backup"), confirm: () => F.setup("confirm", { pick: { 2: "canyon", 6: "thunder" } }),
  ai: () => F.setup("ai"), aifilled: () => F.setup("ai", { filled: true }), cfg: () => F.setup("cfg", { state: 1 }), cfgdone: () => F.setup("cfg", { state: "done" }), add: () => F.add(true), addsend: () => F.add(false, "send"), addfirst: () => F.add(true), addstatus: () => F.addStatus(), addfail: F.addFail, started: F.started,
  usage: F.usage, wallet: F.wallet, phrase: () => F.phrase(), phraseshown: () => F.phrase(true), pair: () => F.pair(true), pair0: () => F.pair(false), adv: F.adv, traders: F.traders, traderedit: () => F.traderEdit(0), traderadd: () => F.traderEdit(-1), logs: F.logs, rpc: F.rpc,
  withdraw: () => F.withdraw(), wdreview: () => F.wdReview(max()), wdstatus: () => F.wdStatus(Math.min(100, max())), wdfail: F.wdFail, sellwithdraw: F.sellWithdraw,
  cash: F.cash, sellall: F.sellAll, sellfail: F.sellFail, sellcoin: () => F.sellCoin(E.positions[0] && E.positions[0].id), control: F.control, moves: () => F.moves(), receipt: () => F.receipt(S.moves[0]),
  trade: () => F.trade(E.closed[0]), stats: F.stats, help: F.help, how: F.how }[n] || (() => {}))();
})();
