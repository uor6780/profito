/* M3 · sheets-m3.js — Ajustes avanzados fully wired: traders, strategy, AI key + model, RPC/WS, usage cap, logs, config folder.
 * Loaded after sheets-money.js: it replaces F.adv, F.rpc, F.logs, F.usage, F.traders, F.traderEdit and adds F.strategy, F.ai, F.cap.
 * The AI key is write-only: it is sent once and never read back. Nothing here stores secrets in the page. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, F, sheet, toast, kv } = PF;
const { primary, second, text, on, usd } = PF.ui;
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const num = (n, d = 2) => (+n || 0).toLocaleString("es-ES", { maximumFractionDigits: d });
const errBox = () => `<p class="err" id="err" hidden></p>`;
const showErr = (b, m) => { const e = $("#err", b); if (e) { e.textContent = m; e.hidden = !m; } };
const loading = (title) => sheet.open({ title, body: `<p class="hint">Un momento…</p>` });
const sw = (id, on_, label) => `<label class="sw"><input type="checkbox" id="${id}" ${on_ ? "checked" : ""} aria-label="${esc(label)}"></label>`;
const copy = (t) => { try { navigator.clipboard.writeText(t).then(() => toast("Copiado"), () => toast("No se pudo copiar")); } catch (_) { toast("No se pudo copiar"); } };
const short = (a) => (a ? a.slice(0, 4) + "…" + a.slice(-4) : "");
const get = (p) => E.api("GET", p), post = (p, b) => E.api("POST", p, b);

/* ───────── Ajustes avanzados (hub) ───────── */
F.adv = async () => {
  loading("Ajustes avanzados");
  const [r, c, ai, u, ap] = await Promise.all([get("/api/settings"), get("/api/callers"), get("/api/ai"), get("/api/usage"), get("/api/app")]);
  const app = ap.ok ? ap.data : { desktop: false };
  if (!r.ok) return toast(r.error);
  const s = r.data, L = s.limits, lv = s.mode === "live", rk = E.RISK[E.risk];
  const cd = c.ok ? c.data : null, a = ai.ok ? ai.data : null, us = u.ok ? u.data.usage : null;
  sheet.open({ title: "Ajustes avanzados", body: `
    <div class="sec-t">Dinero</div><div class="list-rows"><div class="lrow"><span>${lv ? "Dinero real" : "Modo papel"}<small>${lv ? "Los agentes operan con los USDC de tu wallet" : "Dinero simulado: no se envía nada a la blockchain"}</small></span>${lv ? `<button class="link" id="topaper">Volver a papel</button>` : `<button class="link" id="tolive">Activar dinero real…</button>`}</div></div>
    <div class="sec-t">A quién sigue</div><div class="list-rows"><button class="lrow lrow--chev" data-g="traders"><span>Wallets de traders<small>${cd ? `${cd.enabled} activas · sigues ${cd.followed}${cd.instant ? " · tiempo real" : ""}` : ""}</small></span><span></span></button></div>
    <div class="sec-t">Estrategia</div><div class="list-rows"><button class="lrow lrow--chev" data-g="strategy"><span>Salidas, anti-estafa y diversidad<small>Objetivo, parada, tiempo máximo, liquidez mínima…</small></span><span></span></button>${kv("Por compra", `${Math.round(rk.pct * 100)} % (se cambia en Control)`)}</div>
    <div class="sec-t">Inteligencia artificial</div><div class="list-rows"><button class="lrow lrow--chev" data-g="ai"><span>Typesafe<small>${a ? (a.hasKey ? `Clave guardada · ${esc(a.model)}` : "Sin clave: decide una regla fija") : ""}</small></span><span></span></button><button class="lrow lrow--chev" data-g="usage"><span>Uso este mes<small>${us ? `${usd(us.totalUsd, 2)}${us.capUsd ? ` de ${usd(us.capUsd, 0)}` : ""}${us.blocked ? " · IA en pausa" : ""}` : ""}</small></span><span></span></button></div>
    <div class="sec-t">Límites de dinero real (en profito.toml)</div><div class="list-rows">${kv("Máx. por compra", usd(L.maxUsdPerBuy, 0))}${kv("Máx. SOL por operación", num(L.maxSolPerTx, 4))}${kv("Deslizamiento compra / venta", `${num(L.buySlippageBps / 100)} % / ${num(L.sellSlippageBps / 100)} %`)}${kv("Impacto máx. en precio", `${Math.round(L.maxPriceImpact * 100)} %`)}${kv("SOL de reserva", num(L.minSolReserve, 4))}</div>
    <div class="sec-t">Conexión</div><div class="list-rows"><div class="lrow"><span>RPC / WebSocket<small>${s.rpcDefault ? "RPC público gratis (lento)" : "RPC propio"} · ${esc(s.rpcHost)}${s.wsHost ? " · WS " + esc(s.wsHost) : ""}</small></span><button class="link" id="rpc">Cambiar</button></div></div>
    ${app.desktop ? `<div class="sec-t">Aplicación</div><div class="list-rows"><div class="lrow"><span>Abrir al iniciar sesión<small>Profito sigue en segundo plano con el icono de la barra, aunque cierres la ventana</small></span>${sw("auto", app.autostart, "Abrir al iniciar sesión")}</div>${kv("Versión", esc(app.version))}</div>` : ""}
    <div class="sec-t">Archivos</div><div class="list-rows"><div class="lrow"><span>Carpeta de configuración<small>profito.toml y callers.toml; los cambios se aplican sin reiniciar</small></span><button class="link" id="open">Abrir carpeta</button></div><button class="lrow lrow--chev" data-g="logs"><span>Registro (logs)</span><span></span></button></div>`,
    mount: (b) => {
      const au = $("#auto", b); if (au) au.onchange = async () => { const r = await post("/api/app/autostart", { enabled: au.checked }); if (!r.ok) { au.checked = !au.checked; toast(r.error); } else toast(au.checked ? "Se abrirá al iniciar sesión" : "Ya no se abrirá al iniciar sesión"); };
      on(b, "rpc", F.rpc); on(b, "tolive", () => F.liveConfirm(s)); on(b, "topaper", () => F.paperConfirm());
      on(b, "open", async () => { const r = await post("/api/open_config", {}); toast(r.ok ? "Carpeta: " + r.data.path : r.error); });
      $$("[data-g]", b).forEach((x) => x.onclick = () => ({ traders: F.traders, strategy: F.strategy, ai: F.ai, usage: F.usage, logs: F.logs })[x.dataset.g]());
    } });
};

/* ───────── RPC + WS ───────── */
F.rpc = async () => {
  const r = await get("/api/settings"); const s = r.data || {};
  sheet.open({ title: "RPC y WebSocket", back: F.adv, body: `
    <div class="field"><label class="field__label" for="ep">RPC (https://…)</label><input class="input" id="ep" placeholder="${s.rpcDefault ? "Automático: " + esc(s.rpcHost || "") : esc(s.rpcHost || "")}" autocomplete="off" spellcheck="false"></div>
    <div class="field"><label class="field__label" for="ws">WebSocket (wss://…, opcional)</label><input class="input" id="ws" placeholder="${s.wsHost ? esc(s.wsHost) : "vacío: se deduce del RPC si es Helius"}" autocomplete="off" spellcheck="false"></div>${errBox()}
    <p class="hint hint--sm">Con el RPC público gratis los traders se miran por turnos (unos segundos de retraso). Con tu propio RPC o WebSocket (Helius, etc.) las compras llegan casi al instante. Muchas direcciones incluyen una clave privada: Profito no las muestra ni las guarda en logs.</p>`,
    foot: `${primary("ok", "Guardar")}${s.rpcDefault ? "" : text("def", "Usar el automático")}`,
    mount: (b) => {
      const save = async (body) => { const r = await post("/api/settings", body); if (!r.ok) return showErr(b, r.error); toast("Guardado"); F.adv(); };
      on(b, "ok", () => { const body = {}, e = $("#ep", b).value.trim(), w = $("#ws", b).value.trim(); if (e) body.rpcUrl = e; if (w) body.wsUrl = w; if (!e && !w) return showErr(b, "Escribe una dirección"); save(body); });
      on(b, "def", () => save({ rpcUrl: "", wsUrl: "" }));
    } });
};

/* ───────── Logs ───────── */
F.logs = async () => {
  loading("Registro");
  const r = await get("/api/logs?n=200"); const lines = r.ok ? r.data.lines : [];
  sheet.open({ title: "Registro (logs)", back: F.adv, body: lines.length ? `<ul class="logs">${lines.map((l) => `<li><span>${esc(l)}</span></li>`).join("")}</ul>` : `<p class="hint">${r.ok ? "Aún no hay registros." : esc(r.error)}</p>`,
    foot: second("cp", "Copiar"), mount: (b) => on(b, "cp", () => copy(lines.join("\n"))) });
};

/* ───────── Traders ───────── */
F.traders = async () => {
  loading("Wallets de traders");
  const r = await get("/api/callers"); if (!r.ok) return toast(r.error);
  const d = r.data; F._callers = d.callers;
  sheet.open({ title: "Wallets de traders", back: F.adv, body: `
    <p class="hint hint--sm">Lista editable (callers.toml). Con diversidad activa, cada instalación sigue solo un subconjunto (${d.followed} de ${d.enabled}) para que miles de usuarios no compren a la vez lo mismo. ${d.source === "wallets" ? "" : "Fuente actual: " + esc(d.source) + " (no se leen wallets reales)."}</p>
    <div class="list-rows">${d.callers.map((t) => `<div class="lrow lrow--trader"><button class="trader" data-e="${esc(t.id)}">${avatar(t)}<span><b>${esc(t.handle)}</b><small>${t.placeholder ? "ficticio · " : ""}${esc(short(t.address))} · ${esc(t.crit)}${t.followed ? " · sigues" : ""}</small></span></button>${sw("tw_" + t.id, t.enabled, t.handle)}</div>`).join("")}</div>`,
    foot: primary("add", "Añadir wallet"),
    mount: (b) => {
      on(b, "add", () => F.traderEdit(null));
      $$("[data-e]", b).forEach((x) => x.onclick = () => F.traderEdit(x.dataset.e));
      $$("input[type=checkbox]", b).forEach((x) => x.onchange = async () => { const rr = await post("/api/callers", { action: "toggle", id: x.id.slice(3), enabled: x.checked }); if (!rr.ok) { x.checked = !x.checked; toast(rr.error); } });
    } });
};
F.traderEdit = (id) => {
  const t = (F._callers || []).find((c) => c.id === id);
  sheet.open({ title: t ? "Editar wallet" : "Añadir wallet", back: F.traders, body: `
    ${t && t.why ? `<p class="hint hint--sm">${esc(t.why)}${t.source ? ` <a class="link" href="${esc(t.source)}" target="_blank" rel="noopener noreferrer">fuente</a>` : ""}</p>` : ""}
    <div class="field"><label class="field__label" for="th">Nombre o @usuario público</label><input class="input" id="th" value="${esc(t ? t.handle : "")}" maxlength="40" autocomplete="off"></div>
    <div class="field"><label class="field__label" for="ta">Dirección de la wallet (Solana)</label><input class="input" id="ta" value="${esc(t ? t.address : "")}" autocomplete="off" spellcheck="false"></div>
    <div class="field"><label class="field__label" for="tc">Por qué cuenta</label><input class="input" id="tc" value="${esc(t ? t.crit : "")}" maxlength="120" autocomplete="off"></div>${errBox()}
    <p class="hint hint--sm">Solo identificadores públicos: nunca nombres reales inferidos. Un trader pasado rentable no garantiza nada.</p>`,
    foot: `${primary("ok", t ? "Guardar" : "Añadir")}${t ? text("rm", "Quitar de la lista", "textbtn--down") : ""}`,
    mount: (b) => {
      on(b, "ok", async () => { const rr = await post("/api/callers", { action: "upsert", id: t ? t.id : undefined, handle: $("#th", b).value, address: $("#ta", b).value, crit: $("#tc", b).value || undefined }); if (!rr.ok) return showErr(b, rr.error); toast(t ? "Guardado" : "Wallet añadida"); F.traders(); });
      on(b, "rm", async () => { const rr = await post("/api/callers", { action: "remove", id: t.id }); if (!rr.ok) return showErr(b, rr.error); toast("Wallet quitada"); F.traders(); });
    } });
};
// identicon fallback: real traders have no bundled avatar
const hue = (s) => { let h = 0; for (const ch of String(s)) h = (h * 31 + ch.charCodeAt(0)) % 360; return h; };
const avatar = (t) => `<span class="avatar" style="display:inline-grid;place-items:center;width:20px;height:20px;border-radius:50%;background:hsl(${hue(t.id)} 45% 42%);color:#fff;font:600 10px/1 system-ui">${esc((t.handle || "?").replace(/^@/, "").slice(0, 1).toUpperCase())}</span>`;

/* ───────── Strategy ───────── */
const FIELDS = [
  ["Salidas", [["risk", "takeProfitPct", "Vender con ganancia de", "%", 100, 1], ["risk", "stopLossPct", "Vender con pérdida de (vacío = según riesgo)", "%", 100, 1, true], ["risk", "trailingArmPct", "Activar stop móvil tras", "%", 100, 1], ["risk", "trailingPct", "Stop móvil: caída desde el máximo", "%", 100, 1], ["risk", "maxHoldSecs", "Tiempo máximo en una moneda", "s", 1, 0]]],
  ["Entrada", [["risk", "minLiquidityUsd", "Liquidez mínima", "$", 1, 0], ["risk", "minAgeSecs", "Edad mínima de la moneda", "s", 1, 0], ["callouts", "minBuyUsd", "Compra mínima del trader para contar", "$", 1, 0], ["callouts", "maxTokenAgeHours", "Edad máxima de la moneda", "h", 1, 1]]],
  ["Detector de estafas (rug)", [["rug", "dropPct", "Caída brusca", "%", 100, 1], ["rug", "windowSecs", "En menos de", "s", 1, 0], ["rug", "liquidityDropPct", "Pérdida de liquidez", "%", 100, 1], ["antirug", "maxTopHolderPct", "Máx. del mayor holder", "%", 100, 1], ["antirug", "maxTop10Pct", "Máx. de los 10 mayores", "%", 100, 1]]],
  ["Diversidad (anti-manada)", [["diversity", "subsetPct", "Parte de los traders que sigues", "%", 100, 0], ["diversity", "minCallers", "Mínimo de traders", "", 1, 0], ["diversity", "entryDelayMaxSecs", "Retraso aleatorio máx.", "s", 1, 1], ["diversity", "sizeJitterPct", "Variación aleatoria del tamaño", "%", 100, 1]]],
];
const BOOLS = [["antirug", "enabled", "Comprobar la moneda antes de comprar"], ["antirug", "requireNoMintAuthority", "Rechazar si se pueden crear más monedas"], ["antirug", "requireNoFreezeAuthority", "Rechazar si pueden congelar tu saldo"], ["antirug", "blockRiskyExtensions", "Rechazar extensiones peligrosas (Token-2022)"], ["antirug", "failOpen", "Si no se puede comprobar, comprar igual"], ["diversity", "enabled", "Diversidad activada"]];
F.strategy = async () => {
  loading("Estrategia");
  const r = await get("/api/strategy"); if (!r.ok) return toast(r.error);
  const d = r.data;
  sheet.open({ title: "Estrategia", back: F.adv, body: FIELDS.map(([t, rows]) => `<div class="sec-t">${t}</div><div class="list-rows">${rows.map(([g, k, label, unit, mult, dec, opt]) => { const v = d[g][k]; const shown = v == null || (opt && d.risk.stopLossIsDefault) ? "" : +(v * mult).toFixed(dec); return `<div class="lrow"><label for="f_${g}_${k}">${label}</label><span><input class="input input--sm" id="f_${g}_${k}" data-g="${g}" data-k="${k}" data-m="${mult}" data-opt="${opt ? 1 : 0}" inputmode="decimal" size="6" value="${shown}" placeholder="${opt ? "auto" : ""}" style="text-align:right;width:80px"> ${unit}</span></div>`; }).join("")}</div>`).join("") +
    `<div class="sec-t">Interruptores</div><div class="list-rows">${BOOLS.map(([g, k, label]) => `<div class="lrow"><span>${label}</span>${sw(`b_${g}_${k}`, d[g][k], label)}</div>`).join("")}</div>${errBox()}
    <p class="hint hint--sm">Se guarda en profito.toml (con tus comentarios) y se aplica al momento. Los límites de dinero real no se cambian desde aquí.</p>`,
    foot: primary("ok", "Guardar"),
    mount: (b) => on(b, "ok", async () => {
      const body = {};
      for (const x of $$("input[data-k]", b)) { const raw = x.value.trim().replace(",", "."); const g = x.dataset.g; body[g] = body[g] || {};
        if (raw === "") { if (x.dataset.opt === "1") body[g][x.dataset.k] = null; continue; }
        const n = parseFloat(raw); if (!isFinite(n) || n < 0) return showErr(b, "Revisa los números: " + x.dataset.k);
        const v = n / +x.dataset.m; body[g][x.dataset.k] = ["maxHoldSecs", "minAgeSecs", "windowSecs", "minCallers"].includes(x.dataset.k) ? Math.round(v) : v; }
      for (const x of $$("input[id^=b_]", b)) { const [, g, k] = x.id.split("_"); (body[g] = body[g] || {})[k] = x.checked; }
      const rr = await post("/api/strategy", body); if (!rr.ok) return showErr(b, rr.error); toast("Estrategia guardada"); F.adv();
    }) });
};

/* ───────── AI: key (write-only) + model ───────── */
F.ai = async () => {
  loading("Inteligencia artificial");
  const r = await get("/api/ai"); if (!r.ok) return toast(r.error);
  const d = r.data, where = { env: "variable de entorno", keychain: "llavero del sistema", file: "archivo cifrado" }[d.keySource] || d.keySource;
  sheet.open({ title: "Typesafe (IA opcional)", back: F.adv, body: `
    <p class="lead">${d.hasKey ? `Clave guardada (${esc(where)}). Por seguridad no se vuelve a mostrar.` : "Sin clave: el agente de compra usa una regla fija. Es gratis y funciona."}</p>
    <div class="field"><label class="field__label" for="k">${d.hasKey ? "Cambiar la clave" : "Pega tu clave de Typesafe"}</label><input class="input" id="k" type="password" autocomplete="off" spellcheck="false" placeholder="${d.hasKey ? "••••••••" : ""}"></div>
    <div class="field"><label class="field__label" for="m">Modelo</label><select class="input" id="m">${d.models.map((m) => `<option ${m === d.model ? "selected" : ""}>${esc(m)}</option>`).join("")}</select></div>${errBox()}
    <p class="hint hint--sm">La clave se guarda en el ${d.storage === "keychain" ? "llavero de tu sistema" : "archivo cifrado de este ordenador"}, nunca en profito.toml ni en logs. También vale la variable ${esc(d.envVar)}.</p>`,
    foot: `${primary("ok", "Guardar")}${d.keySource && d.keySource !== "env" ? text("forget", "Olvidar la clave", "textbtn--down") : ""}`,
    mount: (b) => {
      on(b, "ok", async () => { const k = $("#k", b).value.trim(), m = $("#m", b).value;
        if (k) { const rr = await post("/api/ai/key", { key: k }); $("#k", b).value = ""; if (!rr.ok) return showErr(b, rr.error); if (rr.data.warning) toast(rr.data.warning); }
        if (m && m !== d.model) { const rr = await post("/api/ai/model", { model: m }); if (!rr.ok) return showErr(b, rr.error); }
        toast("Guardado"); F.adv(); });
      on(b, "forget", async () => { const rr = await post("/api/ai/key", { key: "" }); if (!rr.ok) return showErr(b, rr.error); toast("Clave olvidada"); F.adv(); });
    } });
};

/* ───────── Usage + monthly cap ───────── */
F.usage = async () => {
  loading("Uso");
  const r = await get("/api/usage"); if (!r.ok) return toast(r.error);
  const u = r.data.usage, price = r.data.aiPricePerMillion;
  sheet.open({ title: "Uso de este mes", back: F.adv, body: `
    <p class="lead">Profito es gratis. Solo pagas lo que consumas de servicios externos con tus propias claves.</p>
    <div class="list-rows">${kv("IA (Typesafe)", `${usd(u.aiUsd, 4)} · ${u.aiCalls} llamadas · ${num(u.aiInputTokens, 0)} tokens`)}${u.rpcPaid ? kv("RPC de pago", `${num(u.rpcCalls, 0)} llamadas${u.rpcPriced ? " · " + usd(u.rpcUsd, 4) : ""}`) : kv("RPC", `${num(u.rpcCalls, 0)} llamadas (público, gratis)`)}${kv("Total", usd(u.totalUsd, 4))}</div>
    <p class="hint hint--sm">La IA se cuenta a ${price} $ por millón de tokens de entrada (estimación).</p>
    <div class="field"><label class="field__label" for="cap">Límite mensual de gasto en IA ($, vacío = sin límite)</label><input class="input" id="cap" inputmode="decimal" value="${u.capUsd || ""}" autocomplete="off"></div>${errBox()}
    <p class="hint hint--sm">${u.blocked ? "<b>Límite alcanzado: la IA está en pausa y decide la regla fija.</b> " : ""}Al llegar al límite la IA se pausa y decide la regla fija. Se reactiva el mes siguiente o al subir el límite.</p>`,
    foot: primary("ok", "Guardar límite"),
    mount: (b) => on(b, "ok", async () => { const raw = $("#cap", b).value.trim().replace(",", "."); const cap = raw === "" ? null : parseFloat(raw);
      if (cap !== null && (!isFinite(cap) || cap < 0)) return showErr(b, "Escribe un número");
      const rr = await post("/api/usage/cap", { cap }); if (!rr.ok) return showErr(b, rr.error); toast("Límite guardado"); F.usage(); }) });
};
})();
