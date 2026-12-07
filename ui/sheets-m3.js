/* M3 · sheets-m3.js — Ajustes avanzados fully wired: traders, strategy, AI key + model, connection, usage cap, activity log, config folder.
 * Loaded after sheets-money.js: it replaces F.adv, F.rpc, F.logs, F.usage, F.traders, F.traderEdit and adds F.strategy, F.ai, F.cap.
 * Plain Spanish first; the technical names (RPC, rug, holder, stop móvil, Token-2022...) live only inside the "Avanzado" expanders.
 * The AI key is write-only: it is sent once and never read back. Nothing here stores secrets in the page. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv, avatarImg } = PF;
const { primary, second, sell, text, on, usd } = PF.ui;
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const num = (n, d = 2) => (+n || 0).toLocaleString("es-ES", { maximumFractionDigits: d });
const errBox = () => `<p class="err" id="err" hidden></p>`;
const showErr = (b, m) => { const e = $("#err", b); if (e) { e.textContent = m; e.hidden = !m; } };
const loading = (title) => sheet.open({ title, body: `<p class="hint">Un momento…</p>` });
const sw = (id, on_, label) => `<label class="sw"><input type="checkbox" id="${id}" ${on_ ? "checked" : ""} aria-label="${esc(label)}"></label>`;
const copy = (t, msg) => { try { navigator.clipboard.writeText(t).then(() => toast(msg || "Copiado"), () => toast("No se pudo copiar")); } catch (_) { toast("No se pudo copiar"); } };
const short = (a) => (a ? a.slice(0, 4) + "…" + a.slice(-4) : "");
const get = (p) => E.api("GET", p), post = (p, b) => E.api("POST", p, b);
const adv = (inner, title = "Avanzado") => `<details class="adv"><summary>${title}</summary><div class="adv__in">${inner}</div></details>`;
const decComma = (v) => String(v).replace(".", ",");

/* ───────── Ajustes avanzados (hub) ───────── */
F.adv = async () => {
  loading("Ajustes avanzados");
  const [r, c, ai, u, ap, rm] = await Promise.all([get("/api/settings"), get("/api/callers"), get("/api/ai"), get("/api/usage"), get("/api/app"), PF.REMOTE ? Promise.resolve({ ok: false }) : get("/api/remote")]);
  const app = ap.ok ? ap.data : { desktop: false };
  if (!r.ok) return toast(r.error);
  const s = r.data, L = s.limits, lv = s.mode === "live", rk = E.RISK[E.risk];
  const cd = c.ok ? c.data : null, a = ai.ok ? ai.data : null, us = u.ok ? u.data.usage : null, R = rm.ok ? rm.data : null;
  sheet.open({ title: "Ajustes avanzados", body: `
    <div class="sec-t">Dinero</div><div class="list-rows"><div class="lrow"><span>${lv ? "Dinero real" : "Modo papel"}<small>${lv ? "Los agentes operan con los USDC de tu wallet" : "Dinero simulado: no se envía nada a la blockchain"}</small></span>${lv ? `<button class="link" id="topaper">Volver a papel</button>` : `<button class="link" id="tolive">Activar dinero real…</button>`}</div></div>
    <div class="sec-t">Riesgo</div><div class="list-rows"><button class="lrow lrow--chev" data-g="control"><span>Nivel: ${esc(rk.name)}<small>${Math.round(rk.pct * 100)} % de tu dinero por compra · se cambia en Control</small></span><span></span></button></div>
    <div class="sec-t">A quién sigue</div><div class="list-rows"><button class="lrow lrow--chev" data-g="traders"><span>Traders a los que sigues<small>${cd ? `${cd.enabled} activos · sigues a ${cd.followed}${cd.instant ? " · avisos al instante" : ""}` : ""}</small></span><span></span></button></div>
    <div class="sec-t">Estrategia</div><div class="list-rows"><button class="lrow lrow--chev" data-g="strategy"><span>Cuándo vender y cómo evitar estafas<small>Ganancia objetivo, pérdida máxima, tiempo de espera…</small></span><span></span></button></div>
    <div class="sec-t">Inteligencia artificial</div><div class="list-rows"><button class="lrow lrow--chev" data-g="ai"><span>IA que decide las compras<small>${a ? (a.hasKey ? `Clave guardada · ${esc(a.model)}` : "Sin clave: decide una regla fija") : ""}</small></span><span></span></button></div>
    ${R ? `<div class="sec-t">Móvil</div><div class="list-rows"><div class="lrow"><span>Controlar desde el móvil<small>${R.enabled ? (R.devices.length ? `Activado · ${R.devices.length} ${R.devices.length === 1 ? "móvil conectado" : "móviles conectados"}` : "Activado: este ordenador acepta móviles de tu Wi-Fi") : "Desactivado: este ordenador no acepta móviles"}</small></span>${sw("remsw", R.enabled, "Controlar desde el móvil")}</div></div>` : ""}
    <div class="sec-t">Conexión</div><div class="list-rows"><div class="lrow"><span>Conexión a Solana<small>${s.rpcDefault ? "Servidor público gratis (algo más lento)" : "Servidor propio"}</small></span><button class="link" id="rpc">Cambiar</button></div></div>
    ${app.desktop ? `<div class="sec-t">Aplicación</div><div class="list-rows"><div class="lrow"><span>Abrir al iniciar sesión<small>Profito sigue en segundo plano con el icono de la barra, aunque cierres la ventana</small></span>${sw("auto", app.autostart, "Abrir al iniciar sesión")}</div>${kv("Versión", esc(app.version))}</div>` : ""}
    <div class="sec-t">Archivos</div><div class="list-rows"><div class="lrow"><span>Carpeta de configuración<small>Los cambios se aplican sin reiniciar</small></span><button class="link" id="open">Abrir carpeta</button></div><button class="lrow lrow--chev" data-g="logs"><span>Registro de actividad</span><span></span></button></div>
    ${adv(`<div class="sec-t">Límites de dinero real (en profito.toml)</div><div class="list-rows">${kv("Máx. por compra", usd(L.maxUsdPerBuy, 0))}${kv("Máx. SOL por operación", num(L.maxSolPerTx, 4))}${kv("Deslizamiento de precio (compra / venta)", `${num(L.buySlippageBps / 100)} % / ${num(L.sellSlippageBps / 100)} %`)}${kv("Impacto máx. en el precio", `${Math.round(L.maxPriceImpact * 100)} %`)}${kv("SOL que se guarda para comisiones", num(L.minSolReserve, 4))}</div>
      <div class="sec-t">Servidor</div><div class="list-rows">${kv("RPC", esc(s.rpcHost))}${s.wsHost ? kv("WebSocket", esc(s.wsHost)) : ""}</div>`)}`,
    mount: (b) => {
      const au = $("#auto", b); if (au) au.onchange = async () => { const r = await post("/api/app/autostart", { enabled: au.checked }); if (!r.ok) { au.checked = !au.checked; toast(r.error); } else toast(au.checked ? "Se abrirá al iniciar sesión" : "Ya no se abrirá al iniciar sesión"); };
      const rs = $("#remsw", b); if (rs) rs.onchange = async () => { const want = rs.checked, r = await post("/api/remote/enable", { enabled: want }); if (!r.ok || (r.data && r.data.error)) { rs.checked = !want; return toast(r.error || r.data.error); } PF.refreshPhones && PF.refreshPhones(); toast(want ? "Móvil activado: usa Conectar móvil para emparejar uno" : "Móvil desactivado: este ordenador ya no acepta móviles"); F.adv(); };
      on(b, "rpc", F.rpc); on(b, "tolive", () => F.liveConfirm(s)); on(b, "topaper", () => F.paperConfirm());
      on(b, "open", async () => { const r = await post("/api/open_config", {}); toast(r.ok ? "Carpeta: " + r.data.path : r.error); });
      $$("[data-g]", b).forEach((x) => x.onclick = () => ({ traders: () => F.traders(), strategy: F.strategy, ai: F.ai, control: F.control, logs: F.logs })[x.dataset.g]());
    } });
};

/* ───────── Conexión a Solana ───────── */
F.rpc = async () => {
  const r = await get("/api/settings"); const s = r.data || {};
  sheet.open({ title: "Conexión a Solana", back: F.adv, body: `
    <p class="lead">${s.rpcDefault ? "Ahora usas un servidor público gratis. Funciona, pero algo lento: los avisos de los traders llegan con unos segundos de retraso." : "Usas tu propio servidor de Solana: los avisos llegan casi al instante."}</p>
    <p class="hint hint--sm">Para ir más rápido puedes poner tu propio servidor (por ejemplo el plan gratis de Helius, sin tarjeta). Las direcciones suelen incluir una clave privada: Profito no la muestra ni la guarda en el registro.</p>
    ${adv(`<div class="field"><label class="field__label" for="ep">Servidor RPC (https://…)</label><input class="input" id="ep" placeholder="${s.rpcDefault ? "Automático: " + esc(s.rpcHost || "") : esc(s.rpcHost || "")}" autocomplete="off" spellcheck="false"></div>
    <div class="field"><label class="field__label" for="ws">WebSocket (wss://…, opcional)</label><input class="input" id="ws" placeholder="${s.wsHost ? esc(s.wsHost) : "vacío: se deduce del RPC si es Helius"}" autocomplete="off" spellcheck="false"></div>${errBox()}`)}`,
    foot: `${primary("ok", "Guardar")}${s.rpcDefault ? "" : text("def", "Volver al servidor público gratis")}`,
    mount: (b) => {
      const save = async (body) => { const r = await post("/api/settings", body); if (!r.ok) { const d = $("details", b); if (d) d.open = true; return showErr(b, r.error); } toast("Guardado"); F.adv(); };
      on(b, "ok", () => { const body = {}, e = $("#ep", b).value.trim(), w = $("#ws", b).value.trim(); if (e) body.rpcUrl = e; if (w) body.wsUrl = w; if (!e && !w) { const d = $("details", b); if (d) d.open = true; return showErr(b, "Abre «Avanzado» y escribe una dirección"); } save(body); });
      on(b, "def", () => save({ rpcUrl: "", wsUrl: "" }));
    } });
};

/* ───────── Registro de actividad: what the agents did, in plain Spanish ───────── */
const hhmm = (ts) => new Date(ts).toLocaleTimeString("es-ES", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
const money = (n) => A.usd(Math.abs(n), 2);
const who = { buyer: "Compra", m1: "Venta 1", m2: "Venta 2" };
const plain = (r) => { const c = r.coin && r.coin.t, tr = r.trader && r.trader.handle;
  switch (r.kind) {
    case "buy": return `Compró ${c} por ${money(r.amount)}${tr ? ` tras un aviso de ${tr}` : ""}.`;
    case "handoff": return `Pasó ${c} al Agente de venta ${r.to}.`;
    case "take": return `El Agente de venta recibe ${c}.`;
    case "transfer": return `El Agente de venta ${r.to || ""} recibe ${c} del Agente de venta ${r.from}.`;
    case "sell": return `Vendió ${c}: ${A.susd(r.amount, 2)} (${A.pct(r.pnl)}). ${r.sub || ""}`.trim();
    case "rug": return `Posible estafa en ${c}: vendió enseguida (${A.susd(r.amount, 2)}).`;
    case "info": return `${r.title || "Aviso"}${r.sub ? ": " + r.sub : ""}${c && !/^No compra/.test(r.title || "") ? "" : ""}`;
    default: return null; } };
F.logs = async () => {
  const paused = (r) => r.kind === "info" && (r.title === "En pausa" || (/^No compra /.test(r.title || "") && /pausa/i.test(r.sub || "")));
  const lines = []; let lastP = false;
  E.feed.filter((r) => r.kind !== "watch").slice(0, 160).forEach((r) => { if (paused(r)) { if (!lastP) lines.push([hhmm(r.ts), who[r.agent] || r.agent, "En pausa: no compra nada nuevo hasta que reanudes."]); lastP = true; return; } lastP = false; const m = plain(r); if (m) lines.push([hhmm(r.ts), who[r.agent] || r.agent, m]); });
  sheet.open({ title: "Registro de actividad", back: F.adv, body: lines.length ? `<ul class="logs">${lines.map(([t, a, m]) => `<li><time>${esc(t)}</time><b>${esc(a)}</b><span>${esc(m)}</span></li>`).join("")}</ul>` : `<p class="hint">Aún no hay actividad. Cuando un trader avise de una moneda, lo verás aquí.</p>`,
    foot: second("cp", "Copiar"), mount: (b) => {
      on(b, "cp", () => copy(lines.map((l) => l.join(" · ")).join("\n"), "Registro copiado"));
      const body = $(".sheet__body", b), d = document.createElement("details"); d.className = "adv"; d.innerHTML = `<summary>Avanzado: registro técnico del programa</summary><div class="adv__in"><p class="hint hint--sm">Mensajes en inglés del propio programa, útiles si algo falla.</p><ul class="logs" id="tech"></ul></div>`; body.append(d);
      d.addEventListener("toggle", async () => { if (!d.open || d.dataset.loaded) return; d.dataset.loaded = "1"; const r = await get("/api/logs?n=200"); const ul = $("#tech", d);
        ul.innerHTML = r.ok && r.data.lines.length ? r.data.lines.map((l) => `<li class="tech"><span>${esc(l)}</span></li>`).join("") : `<li class="tech"><span>${r.ok ? "Sin mensajes." : esc(r.error)}</span></li>`; });
    } });
};

/* ───────── Traders ───────── */
const traderLine = (t) => `${t.placeholder ? "ficticio · " : ""}${esc(short(t.address))} · ${esc(t.crit)}${t.followed ? " · sigues" : ""}`;
F.traders = async (keep) => {
  const body0 = keep && $(".sheet__body", sheet.box), top = body0 ? body0.scrollTop : 0;
  if (!keep) loading("Traders a los que sigues");
  const r = await get("/api/callers"); if (!r.ok) return toast(r.error);
  const d = r.data; F._callers = d.callers;
  sheet.open({ title: "Traders a los que sigues", back: F.adv, body: `
    <p class="hint hint--sm"><b id="cnt">${d.enabled} activos · sigues a ${d.followed}.</b> Con la diversidad activada, cada instalación sigue solo a una parte de ellos para que miles de usuarios no compren a la vez lo mismo. ${d.source === "wallets" ? "" : "Fuente actual: " + esc(d.source) + " (no se leen wallets reales)."}</p>
    <div class="list-rows">${d.callers.map((t) => `<div class="lrow lrow--trader"><button class="trader" data-e="${esc(t.id)}">${avatarImg(t)}<span><b>${esc(t.handle)}</b><small>${traderLine(t)}</small></span></button>${sw("tw_" + t.id, t.enabled, t.handle)}</div>`).join("")}</div>`,
    foot: primary("add", "Añadir wallet"),
    mount: (b) => {
      on(b, "add", () => F.traderEdit(null));
      $$("[data-e]", b).forEach((x) => x.onclick = () => F.traderEdit(x.dataset.e));
      $$("input[type=checkbox]", b).forEach((x) => x.onchange = async () => { const id = x.id.slice(3), want = x.checked, t = d.callers.find((c) => c.id === id);
        const rr = await post("/api/callers", { action: "toggle", id, enabled: want }); if (!rr.ok) { x.checked = !want; return toast(rr.error); }
        const r2 = await get("/api/callers"); if (r2.ok) { F._callers = r2.data.callers; const cnt = $("#cnt", sheet.box); if (cnt) cnt.textContent = `${r2.data.enabled} activos · sigues a ${r2.data.followed}.`;
          r2.data.callers.forEach((c) => { const row = $(`#tw_${CSS.escape(c.id)}`, sheet.box); if (row) { const sm = row.closest(".lrow").querySelector("small"); if (sm) sm.innerHTML = traderLine(c); } }); }
        toast(`${t ? t.handle : "Trader"} ${want ? "activado" : "desactivado"}${r2.ok ? ` · sigues a ${r2.data.followed}` : ""}`, 3600, { label: "Deshacer", fn: async () => { const u = await post("/api/callers", { action: "toggle", id, enabled: !want }); if (!u.ok) return toast(u.error); F.traders(true); } }); });
      if (top) b.querySelector(".sheet__body").scrollTop = top;
    } });
  if (top) $(".sheet__body", sheet.box).scrollTop = top;
};
F.traderEdit = (id) => {
  const t = (F._callers || []).find((c) => c.id === id);
  sheet.open({ title: t ? "Editar wallet" : "Añadir wallet", back: () => F.traders(), body: `
    ${t ? `<div class="coinrow">${avatarImg(t)}<div><b>${esc(t.handle)}</b><small>${esc(short(t.address))}</small></div></div>` : ""}
    ${t && t.why ? `<p class="hint hint--sm">${esc(t.why)}${t.source ? ` <a class="link" href="${esc(t.source)}" target="_blank" rel="noopener noreferrer">fuente</a>` : ""}</p>` : ""}
    <div class="field"><label class="field__label" for="th">Nombre o @usuario público</label><input class="input" id="th" value="${esc(t ? t.handle : "")}" maxlength="40" autocomplete="off"></div>
    <div class="field"><label class="field__label" for="ta">Dirección de la wallet (Solana)</label><input class="input" id="ta" value="${esc(t ? t.address : "")}" autocomplete="off" spellcheck="false"></div>
    <div class="field"><label class="field__label" for="tc">Por qué cuenta</label><input class="input" id="tc" value="${esc(t ? t.crit : "")}" maxlength="120" autocomplete="off"></div>${errBox()}
    <p class="hint hint--sm">Solo identificadores públicos: nunca nombres reales inferidos. Un trader pasado rentable no garantiza nada.</p>`,
    foot: `${primary("ok", t ? "Guardar" : "Añadir")}${t ? text("rm", "Quitar de la lista", "textbtn--down") : ""}`,
    mount: (b) => {
      on(b, "ok", async () => { const rr = await post("/api/callers", { action: "upsert", id: t ? t.id : undefined, handle: $("#th", b).value, address: $("#ta", b).value, crit: $("#tc", b).value || undefined }); if (!rr.ok) return showErr(b, rr.error); toast(t ? "Guardado" : "Wallet añadida"); F.traders(); });
      on(b, "rm", () => confirmRemove(t));
    } });
};
/* removing a trader (even a built-in one) asks first */
const confirmRemove = (t) => sheet.open({ title: "Quitar de la lista", back: () => F.traderEdit(t.id), body: `<div class="coinrow">${avatarImg(t)}<div><b>${esc(t.handle)}</b><small>${esc(short(t.address))}</small></div></div><p class="lead">¿Quitar a <b>${esc(t.handle)}</b> de tu lista? Dejarás de recibir sus avisos. Si solo quieres pausarlo, desactívalo con el interruptor.</p>${errBox()}`,
  foot: `${sell("go", "Quitar")}${text("no", "Mejor no")}`, mount: (b) => { on(b, "no", () => F.traderEdit(t.id));
    on(b, "go", async () => { const rr = await post("/api/callers", { action: "remove", id: t.id }); if (!rr.ok) return showErr(b, rr.error); toast(`${t.handle} quitado de la lista`); F.traders(); }); } });

/* ───────── Estrategia (plain first, technical names under "Avanzado") ───────── */
/* [group, key, label, unit, display multiplier, decimals, optional] */
const BASIC = [
  ["Cuándo vender", [["risk", "takeProfitPct", "Vender cuando gane un", "%", 100, 1], ["risk", "stopLossPct", "Vender si pierdo un (vacío = según tu riesgo)", "%", 100, 1, true], ["risk", "maxHoldSecs", "Vender si no avanza en", "min", 1 / 60, 0]]]];
const ADV = [
  ["Proteger ganancias (stop móvil)", [["risk", "trailingArmPct", "Empezar a proteger cuando suba un", "%", 100, 1], ["risk", "trailingPct", "Vender si baja desde lo más alto un", "%", 100, 1]]],
  ["Qué monedas compra", [["risk", "minLiquidityUsd", "Dinero mínimo en el fondo de la moneda (liquidez)", "$", 1, 0], ["risk", "minAgeSecs", "Edad mínima de la moneda", "s", 1, 0], ["callouts", "minBuyUsd", "Compra mínima del trader para contar", "$", 1, 0], ["callouts", "maxTokenAgeHours", "Edad máxima de la moneda", "h", 1, 1]]],
  ["Detector de estafas (rug pull)", [["rug", "dropPct", "Caída brusca del precio", "%", 100, 1], ["rug", "windowSecs", "…en menos de", "s", 1, 0], ["rug", "liquidityDropPct", "O pérdida del fondo de la moneda", "%", 100, 1], ["antirug", "maxTopHolderPct", "Un solo dueño no puede tener más de (top holder)", "%", 100, 1], ["antirug", "maxTop10Pct", "Los 10 mayores dueños, más de", "%", 100, 1]]],
  ["Evitar copiar a la multitud (diversidad)", [["diversity", "subsetPct", "Parte de los traders que sigues", "%", 100, 0], ["diversity", "minCallers", "Mínimo de traders", "", 1, 0], ["diversity", "entryDelayMaxSecs", "Retraso aleatorio máximo", "s", 1, 1], ["diversity", "sizeJitterPct", "Variación aleatoria del tamaño", "%", 100, 1]]]];
const BOOL_BASIC = [["antirug", "enabled", "Comprobar la moneda antes de comprar"], ["antirug", "requireNoMintAuthority", "Rechazar si el creador puede fabricar más monedas"], ["antirug", "requireNoFreezeAuthority", "Rechazar si el creador puede congelar tu saldo"]];
const BOOL_ADV = [["antirug", "blockRiskyExtensions", "Rechazar extensiones peligrosas (Token-2022)"], ["antirug", "failOpen", "Si no se puede comprobar, comprar igual (fail-open)"], ["diversity", "enabled", "Diversidad activada"]];
const STRAT_INT = ["maxHoldSecs", "minAgeSecs", "windowSecs", "minCallers"];
F.strategy = async () => {
  loading("Estrategia");
  const r = await get("/api/strategy"); if (!r.ok) return toast(r.error);
  const d = r.data;
  const rows = (list) => list.map(([t, rs]) => `<div class="sec-t">${t}</div><div class="list-rows">${rs.map(([g, k, label, unit, mult, dec, opt]) => { const v = d[g][k]; const shown = v == null || (opt && d.risk.stopLossIsDefault) ? "" : decComma(+(v * mult).toFixed(dec)); return `<div class="lrow"><label for="f_${g}_${k}">${label}</label><span class="numin"><input class="input input--s" id="f_${g}_${k}" data-g="${g}" data-k="${k}" data-m="${mult}" data-opt="${opt ? 1 : 0}" inputmode="decimal" value="${shown}" placeholder="${opt ? "auto" : ""}"><em>${unit}</em></span></div>`; }).join("")}</div>`).join("");
  const bools = (list) => `<div class="list-rows">${list.map(([g, k, label]) => `<div class="lrow"><span>${label}</span>${sw(`b_${g}_${k}`, d[g][k], label)}</div>`).join("")}</div>`;
  sheet.open({ title: "Cuándo vender y evitar estafas", back: F.adv, body: rows(BASIC) + `<div class="sec-t">Antes de comprar</div>${bools(BOOL_BASIC)}${errBox()}
    ${adv(rows(ADV) + `<div class="sec-t">Interruptores técnicos</div>${bools(BOOL_ADV)}`, "Avanzado")}
    <p class="hint hint--sm">Se guarda en profito.toml (con tus comentarios) y se aplica al momento. Los límites de dinero real no se cambian desde aquí.</p>`,
    foot: primary("ok", "Guardar"),
    mount: (b) => on(b, "ok", async () => {
      const body = {};
      for (const x of $$("input[data-k]", b)) { const raw = x.value.trim().replace(",", "."); const g = x.dataset.g; body[g] = body[g] || {};
        if (raw === "") { if (x.dataset.opt === "1") body[g][x.dataset.k] = null; continue; }
        const n = parseFloat(raw); if (!isFinite(n) || n < 0) { const dt = $("details", b); if (dt) dt.open = true; return showErr(b, "Revisa los números: " + (x.closest(".lrow").querySelector("label") || {}).textContent); }
        const v = n / +x.dataset.m; body[g][x.dataset.k] = STRAT_INT.includes(x.dataset.k) ? Math.round(v) : v; }
      for (const x of $$("input[id^=b_]", b)) { const [, g, k] = x.id.split("_"); (body[g] = body[g] || {})[k] = x.checked; }
      const rr = await post("/api/strategy", body); if (!rr.ok) return showErr(b, rr.error); toast("Guardado"); F.adv();
    }) });
};
F.strategy.sections = { BASIC, ADV };

/* ───────── AI: key (write-only) + model ───────── */
F.ai = async () => {
  loading("Inteligencia artificial");
  const r = await get("/api/ai"); if (!r.ok) return toast(r.error);
  const d = r.data, where = { env: "variable de entorno", keychain: "llavero del sistema", file: "archivo cifrado" }[d.keySource] || d.keySource;
  sheet.open({ title: "IA que decide (opcional)", back: F.adv, body: `
    <p class="lead">${d.hasKey ? `Clave guardada (${esc(where)}). Por seguridad no se vuelve a mostrar.` : "Sin clave: el Agente de compra usa una regla fija. Es gratis y funciona."}</p>
    <div class="field"><label class="field__label" for="k">${d.hasKey ? "Cambiar la clave de Typesafe" : "Pega tu clave de Typesafe"}</label><input class="input" id="k" type="password" autocomplete="off" spellcheck="false" placeholder="${d.hasKey ? "••••••••" : ""}"></div>
    <div class="field"><label class="field__label" for="m">Modelo</label><select class="input" id="m">${d.models.map((m) => `<option ${m === d.model ? "selected" : ""}>${esc(m)}</option>`).join("")}</select></div>${errBox()}
    <p class="hint hint--sm">La clave se guarda en el ${d.storage === "keychain" ? "llavero de tu sistema" : "archivo cifrado de este ordenador"}, nunca en profito.toml ni en el registro. También vale la variable ${esc(d.envVar)}.</p>`,
    foot: `${primary("ok", "Guardar")}${d.keySource && d.keySource !== "env" ? text("forget", "Olvidar la clave", "textbtn--down") : ""}`,
    mount: (b) => {
      on(b, "ok", async () => { const k = $("#k", b).value.trim(), m = $("#m", b).value;
        if (k) { const rr = await post("/api/ai/key", { key: k }); $("#k", b).value = ""; if (!rr.ok) return showErr(b, rr.error); if (rr.data.warning) toast(rr.data.warning); }
        if (m && m !== d.model) { const rr = await post("/api/ai/model", { model: m }); if (!rr.ok) return showErr(b, rr.error); }
        toast("Guardado"); F.adv(); });
      on(b, "forget", async () => { const rr = await post("/api/ai/key", { key: "" }); if (!rr.ok) return showErr(b, rr.error); toast("Clave olvidada"); F.adv(); });
    } });
};

/* ───────── Uso + monthly cap (opened from the avatar menu: no back arrow) ───────── */
F.usage = async () => {
  loading("Uso");
  const r = await get("/api/usage"); if (!r.ok) return toast(r.error);
  const u = r.data.usage, price = r.data.aiPricePerMillion;
  sheet.open({ title: "Uso de este mes", body: `
    <p class="lead">Profito: 0 $. IA: tu clave de Typesafe, normalmente < 1 $/mes, o gratis sin IA. Red Solana ~0,001 $ por operación + comisión del pool.</p>
    <div class="list-rows">${kv("IA (Typesafe)", `${usd(u.aiUsd, 4)} · ${u.aiCalls} llamadas · ${num(u.aiInputTokens, 0)} tokens`)}${u.rpcPaid ? kv("Servidor de Solana (de pago)", `${num(u.rpcCalls, 0)} llamadas${u.rpcPriced ? " · " + usd(u.rpcUsd, 4) : ""}`) : kv("Servidor de Solana", `${num(u.rpcCalls, 0)} llamadas (público, gratis)`)}${kv("Total", usd(u.totalUsd, 4))}</div>
    <p class="hint hint--sm">La IA se cuenta a ${num(price, 3)} $ por millón de tokens de entrada (estimación).</p>
    <div class="field"><label class="field__label" for="cap">Límite mensual de gasto en IA ($, vacío = sin límite)</label><input class="input" id="cap" inputmode="decimal" value="${u.capUsd ? decComma(u.capUsd) : ""}" autocomplete="off"></div>${errBox()}
    <p class="hint hint--sm">${u.blocked ? "<b>Límite alcanzado: la IA está en pausa y decide la regla fija.</b> " : ""}Al llegar al límite la IA se pausa y decide la regla fija. Se reactiva el mes siguiente o al subir el límite.</p>`,
    foot: primary("ok", "Guardar límite"),
    mount: (b) => on(b, "ok", async () => { const raw = $("#cap", b).value.trim().replace(",", "."); const cap = raw === "" ? null : parseFloat(raw);
      if (cap !== null && (!isFinite(cap) || cap < 0)) return showErr(b, "Escribe un número");
      const rr = await post("/api/usage/cap", { cap }); if (!rr.ok) return showErr(b, rr.error); toast("Límite guardado"); F.usage(); }) });
};
})();
