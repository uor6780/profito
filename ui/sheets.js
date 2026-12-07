/* v3.3 · sheets.js — every sheet of the product (PF.F.*). One function = one Leptos <Sheet/> content component.
 * Money: Activate · Deposit · Kyc · Withdraw · Cash. Control: SellAll · SellCoin · Control · Plan · CancelPlan. History: Moves · Receipt · Trade · Stats.
 * Account: Settings · Notifications · Sessions · DeleteAccount · Help · Legal. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, NB, $, $$, E, S, F, V, sheet, toast, kv, delta, coinImg, avatarImg, parseAmt, nextTs, store } = PF;
const usd = (n, d) => A.usd(n, d === undefined ? 2 : d);   /* sale amounts: always 2 decimals, comma decimals (es-ES) */
const dS = A.dshort, dL = A.dlong;
const primary = (id, t, x = "") => `<button class="btn btn--primary btn--lg btn--block" id="${id}" ${x}>${t}</button>`;
const second = (id, t, x = "") => `<button class="btn btn--secondary btn--lg btn--block" id="${id}" ${x}>${t}</button>`;
const sell = (id, t, x = "") => `<button class="btn btn--sell is-solid btn--lg btn--block" id="${id}" ${x}>${t}</button>`;
const text = (id, t, c = "") => `<button class="textbtn ${c}" id="${id}">${t}</button>`;
const on = (b, id, fn) => { const el = $("#" + id, b); if (el) el.onclick = fn; };
const WALLET = "7xK2…9fQ2", EXT = "4mQ8…Rt3x";
const done = (h, p, s = "done", mark = "✓") => `<div class="big"><div class="ring" data-s="${s}">${mark}</div><h3>${h}</h3><p>${p}</p></div>`;
const steps = (a) => `<ol class="steps">${a.map(([s, t, n]) => `<li data-s="${s}"><i></i><span>${t}</span>${n ? `<time>${n}</time>` : ""}</li>`).join("")}</ol>`;

/* ───────── RiskPicker (used in Activate step 2 and Control) ───────── */
const riskNums = (k) => { const r = E.RISK[k]; return kv("Por compra", `${Math.round(r.pct * 100)} % de tu dinero`) + kv("Monedas a la vez", `hasta ${r.coins}`) + kv("Se frena si hoy pierdes", `${Math.round(r.stop * 100)} %`); };
const RISK_ORDER = ["suave", "medio", "fuerte"];
const RISK_TXT = { suave: "Pierdes menos, ganas menos.", medio: "Equilibrio entre ganar y arriesgar.", fuerte: "Puedes ganar más, pero también perder más." };
const riskKeys = () => RISK_ORDER.filter((k) => E.RISK[k]).concat(Object.keys(E.RISK).filter((k) => !RISK_ORDER.includes(k)));
const riskLines = () => `<ul class="risk__lines">${riskKeys().map((k) => `<li data-k="${k}"${k === E.risk ? ' aria-current="true"' : ""}><b>${E.RISK[k].name}</b><span>${RISK_TXT[k] || ""}</span></li>`).join("")}</ul>`;
const riskPicker = () => `<div class="risk"><div class="seg" id="risk">${riskKeys().map((k) => `<button data-r="${k}" aria-pressed="${k === E.risk}">${E.RISK[k].name}</button>`).join("")}</div>${riskLines()}<div class="risk__nums" id="rnums">${riskNums(E.risk)}</div></div>`;
const wireRisk = (b, cb) => $$("#risk button", b).forEach((x) => x.onclick = () => { E.risk = x.dataset.r; $$("#risk button", b).forEach((y) => y.setAttribute("aria-pressed", y === x)); $$(".risk__lines li", b).forEach((li) => li.toggleAttribute("aria-current", li.dataset.k === E.risk)); $("#rnums", b).innerHTML = riskNums(E.risk); V.pill(); cb && cb(); });

/* ═════════════ MONEY ═════════════ */
/* Withdraw */
const maxCash = () => Math.floor(E.cash * 100) / 100;
F.withdraw = (amt) => {
  const max = maxCash(), coins = E.equity() - E.cash, v0 = amt !== undefined ? amt : max;
  sheet.open({ title: "Retirar efectivo", body: `<div class="costs">${kv("Efectivo · se puede retirar", usd(max))}${kv("En monedas", `${usd(coins, 0)} · se libera al vender`)}</div>
      <div class="field"><label class="sr" for="amt">Importe</label><div class="amount"><input class="input" id="amt" inputmode="decimal" value="${v0 ? String(v0).replace(".", ",") : ""}" autocomplete="off"></div><p class="err" id="err" hidden></p></div>
      <div class="quick"><button class="btn btn--secondary btn--sm" id="all">Todo el efectivo</button></div>
      <div class="wallet"><span>Destino<br><b>Otra wallet · ${EXT}</b></span><span>USDC · Solana</span></div>
      <div class="costs">${kv("Comisión Profito", "0 $")}${kv("Red Solana", "0,01 $")}${kv("Llega en", "unos minutos")}${kv("Recibirás", `<span id="get"></span>`)}</div>
      <p class="hint hint--sm">Sale directo de tu wallet a la dirección que indiques.</p>`,
    foot: `${primary("go", "Retirar efectivo")}${E.positions.length ? text("sw", "Vender todo y retirar") : ""}`,
    mount: (b) => { const inp = $("#amt", b), go = $("#go", b);
      const upd = () => { const v = parseAmt(inp.value), msg = max < 10 ? (E.positions.length ? "Tu dinero está en monedas. Véndelo para retirarlo." : "No tienes efectivo para retirar.") : v < 10 ? "Mínimo 10 $" : v > max ? `Solo tienes ${usd(max)} en efectivo` : "";
        $("#err", b).hidden = !msg; $("#err", b).textContent = msg; $("#get", b).textContent = usd(Math.max(0, v - 0.01)); go.disabled = !!msg; };
      inp.oninput = upd; on(b, "all", () => { inp.value = String(max).replace(".", ","); upd(); }); upd();
      go.onclick = () => F.wdReview(parseAmt(inp.value)); on(b, "sw", F.sellWithdraw); } });
};
F.wdReview = (v) => sheet.open({ title: "Revisar", back: () => F.withdraw(v), body: `<div class="receipt">${kv("Importe", usd(v))}${kv("Comisión Profito", "0 $")}${kv("Red Solana", "0,01 $")}${kv("Recibirás", usd(v - 0.01))}${kv("Destino", `Otra wallet · ${EXT}`)}${kv("Llega en", "unos minutos")}</div><p class="hint">Confirmarás con Touch ID. Una vez enviado no se puede deshacer.</p>`, foot: primary("ok", `Confirmar retiro de ${usd(v)}`), mount: (b) => on(b, "ok", () => F.wdStatus(v)) });
F.wdStatus = (v, all) => {
  const id = PF.newId(), tag = "wd-" + id, entry = { id, k: "wd", title: "Retirada", sub: "A tu wallet externa", amt: -v, fee: 0.01, ts: Date.now(), st: "pending" };
  if (!all) E.withdraw(v); S.moves.unshift(entry); V.balance();
  const show = (n) => sheet.open({ tag, title: "Retirada", body: steps([[n > 0 ? "done" : "active", "Confirma con Touch ID", ""], [n > 1 ? "done" : n === 1 ? "active" : "", "Enviando"], ["", "Completado"]]) + `<p class="hint">Importe ${usd(v)} a ${EXT}.</p>` });
  show(0); sheet.later(() => show(1), 1400);
  sheet.later(() => { entry.st = "ok"; entry.id = id; sheet.open({ title: "Retirada", body: done("Retirada completada", `${usd(v - 0.01)} enviados a la otra wallet.`) + `<a class="link" style="align-self:center" href="#" onclick="return false">Ver la transacción</a>`, foot: second("mv", "Ver recibo"), mount: (b) => on(b, "mv", () => F.receipt(entry)) }); }, 2800);
};
F.wdFail = () => sheet.open({ title: "Retirada", body: steps([["done", "Confirmado"], ["fail", "No se pudo enviar", "dirección no válida"], ["", "Completado"]]) + `<p class="hint">Revisa la dirección: debe ser de Solana. Tu dinero ha vuelto a Efectivo.</p>`, foot: primary("again", "Revisar la dirección"), mount: (b) => on(b, "again", () => F.withdraw()) });
F.sellWithdraw = () => {                               /* Vender todo y retirar */
  const list = E.positions.slice(), val = list.reduce((s, p) => s + E.val(p), 0), total = E.cash + val;
  if (!list.length) return F.withdraw();
  sheet.open({ title: "Vender todo y retirar", body: `<p class="lead">Venderemos <b>${list.length} ${list.length === 1 ? "moneda" : "monedas"}</b> (~${usd(val, 0)}), pausaremos los agentes y retiraremos todo (~${usd(total, 0)}) a otra wallet. El precio puede variar.</p>`, foot: `${sell("go", "Vender y retirar")}${text("no", "Mejor no")}`,
    mount: (b) => { on(b, "no", () => F.withdraw()); on(b, "go", () => { const tag = "sw"; sheet.open({ tag, title: "Vender todo y retirar", step: `0 de ${list.length}`, body: steps([["active", "Vendiendo monedas"], ["", "Enviando a tu wallet"], ["", "Completado"]]) });
      E.sellAll((i, n) => { if (sheet.tag() !== tag) return; $(".sheet__step").textContent = `${i} de ${n}`; if (i === n) { const out = Math.floor(E.cash * 100) / 100; sheet.later(() => F.wdStatus(out), 500); } }); }); } });
};

/* Tu dinero (balance chip) */
F.cash = () => {
  const eq = E.equity(), coins = eq - E.cash, pend = S.pending.reduce((s, x) => s + x.amt, 0);
  sheet.open({ title: "Tu dinero", body: `<div class="total"><small>Total</small><b>${usd(eq)}</b></div>
      <div class="costs">${kv("Efectivo · se puede retirar", usd(E.cash))}${kv("En monedas · valor estimado", usd(coins))}${pend ? kv("Pendiente", `<span class="muted">+${usd(pend)}</span>`) : ""}</div>
      <div class="wallet"><span>Tu wallet</span><b>Solo tú puedes retirar</b></div><p class="hint hint--sm">Las monedas se valoran al precio de venta estimado, tras comisiones.</p>`,
    foot: `${primary("add", "Añadir dinero")}<div class="foot-row">${second("out", "Retirar efectivo")}${E.positions.length ? second("sw", "Vender todo y retirar") : ""}</div>`,
    mount: (b) => { on(b, "add", () => F.add()); on(b, "out", () => F.withdraw()); on(b, "sw", F.sellWithdraw); } });
};

/* ═════════════ CONTROL ═════════════ */
const sellRow = (p, state) => `<div class="srow" id="sr-${p.id}">${coinImg(p.coin, "coin--sm")}<b>${p.coin.t}</b><em>${state || delta(p.pnl, A.pct(p.pnl))}</em></div>`;
F.sellAll = () => {
  const list = E.positions.slice(), val = list.reduce((s, p) => s + E.val(p), 0);
  if (!list.length) return toast("Nada que vender");
  sheet.open({ tag: "sellall", title: "Vender todo", body: `<p class="lead">Venderemos <b>${list.length} ${list.length === 1 ? "moneda" : "monedas"}</b> (~${usd(val, 0)}) y pausaremos los agentes. Recibirás ~${usd(val, 0)}; el precio puede variar.</p><div class="sellrows">${list.map((p) => sellRow(p)).join("")}</div>`,
    foot: `${sell("go", "Vender todo")}${text("no", "Mejor no")}`,
    mount: (b) => { on(b, "no", sheet.close); on(b, "go", () => {
      $(".sheet__foot", b).innerHTML = sell("x", "Vendiendo…", "disabled"); $(".sheet__step", b).textContent = `0 de ${list.length}`; list.forEach((p) => { $(`#sr-${p.id} em`, b).textContent = "Vendiendo…"; });
      E.sellAll((i, n, p) => { if (sheet.tag() !== "sellall") return; if (p) $(`#sr-${p.id} em`, b).innerHTML = "Vendida"; $(".sheet__step", b).textContent = `${i} de ${n}`;
        if (i === n) sheet.later(() => sheet.open({ tag: "", title: "Vender todo", body: done("Listo", `Tienes ${usd(E.cash)} en efectivo.`), foot: `${primary("rs", "Reanudar agentes")}${second("wd", "Retirar efectivo")}`, mount: (c) => { on(c, "rs", () => { F.resume(); sheet.close(); }); on(c, "wd", () => F.withdraw()); } }), 500); }); }); } });
};
F.sellFail = () => sheet.open({ title: "Vender todo", step: "2 de 3", body: `<p class="lead">No pudimos vender <b>GLORP</b>. Reintentando…</p><div class="sellrows"><div class="srow"><img class="coin coin--sm" src="vendor/logos/mochi.svg" alt="MOCHI"><b>MOCHI</b><em>Vendida</em></div><div class="srow"><img class="coin coin--sm" src="vendor/logos/hoppy.svg" alt="HOPPY"><b>HOPPY</b><em>Vendida</em></div><div class="srow"><img class="coin coin--sm" src="vendor/logos/glorp.svg" alt="GLORP"><b>GLORP</b><em style="color:var(--down)">Reintentando</em></div></div>`, foot: sell("x", "Vendiendo…", "disabled") });
F.sellCoin = (id) => {
  const p = E.positions.find((x) => x.id == id); if (!p) return;
  sheet.open({ title: `Vender ${p.coin.t}`, body: `<div class="coinrow">${coinImg(p.coin)}<div><b>${p.coin.t}</b><small>${A.usd(E.val(p), 0)} ahora</small></div></div><div class="receipt">${kv("Pagaste", usd(p.cost, 0))}${kv("Vale ahora", usd(E.val(p)))}${kv("Resultado", delta(E.val(p) - p.cost, A.susd(E.val(p) - p.cost)))}</div><p class="hint">Si la vendes, el agente deja de vigilarla. El precio puede variar.</p>`,
    foot: `${sell("go", `Vender ${p.coin.t}`)}${text("no", "Mejor no")}`, mount: (b) => { on(b, "no", sheet.close); on(b, "go", () => { const v = E.val(p); E.sell(p); sheet.close(); toast(`${p.coin.t} vendida · ${usd(v)} en tu efectivo`); }); } });
};
F.pause = () => { E.paused = true; E.emit("mgr"); toast("En pausa. Tus monedas abiertas siguen vigiladas."); };
F.resume = () => { E.paused = false; E.emit("mgr"); toast("Agentes en marcha otra vez."); };
F.control = () => sheet.open({ title: "Control", body: `${riskPicker()}<p class="hint">El resto de tu dinero queda en efectivo. El cambio vale desde la próxima compra; bajar de nivel no vende nada.</p><p class="hint hint--sm">Tus agentes operan 24 h con estos límites, aunque no mires.</p>`, foot: primary("ok", "Listo"), mount: (b) => { wireRisk(b); on(b, "ok", sheet.close); } });

/* ═════════════ HISTORY ═════════════ */
const ops = () => E.closed.slice(0, 4).map((t) => ({ id: "PF-" + (31000 + t.id), k: "op", coin: t.coin, title: `Venta ${t.coin.t}`, sub: `Resultado ${A.susd(t.usd)}`, amt: t.cost + t.usd, fee: t.cost * 0.06, ts: t.closedAt, st: "ok" }));
F.moves = (flt = "all") => {
  const all = [...S.moves, ...ops()].sort((a, b) => b.ts - a.ts), list = all.filter((m) => flt === "all" || (flt === "money" ? m.k !== "op" : m.k === "op"));
  sheet.open({ title: "Movimientos", body: `<div class="chips">${[["all", "Todo"], ["money", "Dinero"], ["ops", "Operaciones"]].map(([k, l]) => `<button class="fchip" data-f="${k}" aria-pressed="${k === flt}">${l}</button>`).join("")}</div><div>${list.map((m) => `<button class="mrow" data-m="${m.id}"><span class="mrow__l">${m.coin ? coinImg(m.coin, "coin--sm") : ""}<div><b>${m.title}</b><small>${m.sub} · ${dS(m.ts)}</small></div></span><span class="mrow__r"><span>${m.amt > 0 ? "+" : "−"}${usd(Math.abs(m.amt))}</span>${m.st === "pending" ? '<span class="tag">En camino</span>' : ""}</span></button>`).join("")}</div>`,
    foot: `${text("csv", "Exportar año (CSV)")}<p class="sheet__note">Cada venta puede ser un hecho imponible. Consulta a un asesor.</p>`,
    mount: (b) => { $$("[data-f]", b).forEach((x) => x.onclick = () => F.moves(x.dataset.f)); $$("[data-m]", b).forEach((x) => x.onclick = () => F.receipt(all.find((m) => m.id === x.dataset.m))); on(b, "csv", () => toast("movimientos-2026.csv guardado en Descargas")); } });
};
F.receipt = (m, back) => {
  if (!m) return F.moves();
  sheet.open({ title: "Recibo", back: back || (() => F.moves()), body: `<div class="rcp-h"><small>${m.title}${m.coin ? "" : ` · ${m.sub}`}</small><b>${m.amt > 0 ? "+" : "−"}${usd(Math.abs(m.amt))}</b>${m.st === "pending" ? '<span class="tag">En camino</span>' : ""}</div>
      <div class="receipt">${kv("Número", m.id)}${kv("Fecha", dL(m.ts))}${kv("Importe", usd(Math.abs(m.amt) + (m.k === "dep" ? (m.fee || 0) : 0)))}${m.k === "fee" ? "" : kv("Comisión Profito", "0 $")}${m.k === "dep" ? kv("Proveedor de pago", usd(m.fee || 0)) : m.k === "wd" ? kv("Red Solana", usd(m.fee || 0)) : ""}${kv("Estado", m.st === "pending" ? "En camino" : "Completado")}</div><a class="link" href="#" onclick="return false">Ver la transacción</a>`,
    mount: () => {} });
};
F.trade = (t) => {
  const reason = t.rug ? `El creador de la moneda se llevó el dinero del fondo. Salimos lo más rápido posible. Lo máximo que podías perder en esta compra: ${usd(t.cost, 0)} (tu límite por compra).` : t.manual ? "La vendiste tú." : "Llegó al objetivo y el Agente de venta aseguró la ganancia.";
  sheet.open({ title: `Venta ${t.coin.t}`, body: `<div class="coinrow">${coinImg(t.coin)}<div><b>${t.coin.t}</b><small>${dL(t.closedAt)}</small></div></div>
      <div class="receipt">${kv("Pagaste", usd(t.cost, 0))}${kv("Recibiste", usd(t.cost + t.usd))}${kv("Costes incluidos", `≈ ${usd(t.cost * 0.06)}`)}${kv("Resultado neto", delta(t.usd, A.susd(t.usd)))}${kv("Valor de mercado", `${A.mc(t.mc0)} → ${A.mc(t.mc1)}`)}</div>
      <p class="hint">${reason}</p>${t.trader && !t.manual ? `<p class="hint hint--sm">Aviso de ${t.trader.handle} · ${t.trader.crit}</p>` : ""}`, foot: text("rp", "Reportar en GitHub"), mount: (b) => on(b, "rp", () => toast("Se abre GitHub en tu navegador")) });
};
F.stats = () => {
  const d = V.statsData();
  sheet.open({ title: "Tus resultados", body: d.rate === undefined ? `<p class="lead">Aún sin datos. Con 10 operaciones verás aquí cómo te va.</p><div class="costs">${kv("Operaciones", `${d.n} de 10`)}</div>` :
    `<div class="receipt">${kv("Acertadas", `${d.wins} de ${d.n} · ${Math.round(d.rate * 100)} %`)}${kv("Falladas", d.losses)}${kv("Neto tras costes", delta(d.net, A.susd(d.net)))}${kv("Mejor operación", `${d.best.coin.t} ${A.susd(d.best.usd)}`)}${kv("Peor operación", `${d.worst.coin.t} ${A.susd(d.worst.usd)}`)}${kv("Posibles estafas", d.rugs)}</div><p class="hint">Para cubrir costes necesitas ganar de media un +6 % por compra.</p><p class="hint hint--sm">Últimos 30 días, en dólares sobre tu dinero. Incluye las comisiones del mercado.</p>`, foot: second("ok", "Cerrar"), mount: (b) => on(b, "ok", sheet.close) });
};

F.how = () => sheet.open({ title: "Cómo funciona", back: F.help, body: `<ol class="how how--wide"><li><b>1</b><span>Un gran trader avisa de una moneda y el Agente de compra compra una parte pequeña.</span></li><li><b>2</b><span>Los Agentes de venta la vigilan y venden cuando hay ganancia.</span></li><li><b>3</b><span>Tú eliges el riesgo y puedes Pausar o Vender todo cuando quieras.</span></li></ol><p class="hint">Los grandes traders salen de tu lista (Ajustes avanzados). Cada ordenador opera por su cuenta.</p><p class="hint hint--sm">Un aviso es cuando un gran trader dice que compraría una moneda. La IA puede equivocarse a veces.</p>` });

PF.ui = { primary, second, sell, text, on, done, steps, usd, riskPicker, wireRisk };
})();
