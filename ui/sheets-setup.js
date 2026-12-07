/* v4.0 · sheets-setup.js — first-run setup + add money. Welcome → wallet (create/import, backup phrase confirmed, OS keychain) → AI & data (optional Typesafe key; no card) → add money → agents start.
 * Leptos port: `ui/setup/*.rs` (one component per step) sharing a `SetupStep` signal. Everything is local; nothing talks to a Profito server. */
(() => {
const PF = window.PF; if (!PF) return;
const { A, $, $$, E, S, F, V, sheet, toast, kv, parseAmt } = PF;
const { primary, second, text, on, done, steps, usd } = PF.ui;
const TOTAL = "4";

/* ───────── shared bits ───────── */
const WORDS = ["orbit", "lemon", "canyon", "drift", "pixel", "marble", "thunder", "velvet", "anchor", "maple", "ripple", "falcon"];
const ADDR = "7xK2mQf8VdT3pYc1nB6sRz4LwHj5aUe9fQ2";
const qr = (seed = 7) => { let s = seed, r = () => (s = (s * 9301 + 49297) % 233280) / 233280, cells = "", n = 21; const fin = (x, y) => (x < 7 && y < 7) || (x > 13 && y < 7) || (x < 7 && y > 13);
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) { let on = r() > 0.52; if (fin(x, y)) { const ex = x > 13 ? x - 14 : x, ey = y > 13 ? y - 14 : y; on = ex === 0 || ex === 6 || ey === 0 || ey === 6 || (ex >= 2 && ex <= 4 && ey >= 2 && ey <= 4); } if (on) cells += `<rect x="${x}" y="${y}" width="1.02" height="1.02"/>`; }
  return `<svg class="qr" viewBox="0 0 21 21" fill="#000" shape-rendering="crispEdges" role="img" aria-label="Código QR">${cells}</svg>`; };
const wordGrid = (hide) => `<ol class="words${hide ? " is-hidden" : ""}">${WORDS.map((w, i) => `<li><i>${i + 1}</i><b>${w}</b></li>`).join("")}</ol>`;
const keychain = `<div class="wallet"><span>Se guarda en el llavero del sistema</span><b>Solo en este ordenador</b></div>`;
PF.ui.qr = qr; PF.ui.wordGrid = wordGrid; PF.ui.WORDS = WORDS; PF.ui.ADDR = ADDR;

/* ───────── SetupStep 1 · Welcome ───────── */
F.setup = (step = 1, o = {}) => {
  if (step === 1) return sheet.open({ title: "Bienvenido", step: `1 de ${TOTAL}`,
    body: `<div class="big big--hero"><img class="hero-logo" src="brand/tree-white.svg" alt=""><h3>Profito</h3><p>Gratis y de código abierto. Tu wallet, tu dinero, tu ordenador.</p></div>`,
    foot: `${primary("new", "Crear wallet")}${second("imp", "Importar wallet")}`, mount: (b) => { on(b, "new", () => F.setup("backup")); on(b, "imp", () => F.setup("import")); } });
  if (step === "import") return sheet.open({ title: "Importar wallet", step: `2 de ${TOTAL}`, back: () => F.setup(1),
    body: `<div class="field"><label class="field__label" for="ph">Frase de respaldo</label><textarea class="input input--area" id="ph" placeholder="12 palabras, separadas por espacios" autocomplete="off" spellcheck="false">${o.filled ? WORDS.join(" ") : ""}</textarea></div>${keychain}`,
    foot: primary("go", "Importar", o.filled ? "" : "disabled"), mount: (b) => { const ph = $("#ph", b), go = $("#go", b); const chk = () => { go.disabled = ph.value.trim().split(/\s+/).filter(Boolean).length < 12; }; ph.oninput = chk; on(b, "go", () => F.setup("ai")); } });
  if (step === "backup") return sheet.open({ title: "Tu frase de respaldo", step: `2 de ${TOTAL}`, back: () => F.setup(1),
    body: `${wordGrid()}<p class="hint">Anótala en papel. Quien la tenga, tiene tu dinero. Profito no puede recuperarla.</p>${keychain}`,
    foot: primary("go", "Ya la he guardado"), mount: (b) => on(b, "go", () => F.setup("confirm")) });
  if (step === "confirm") {
    const Q = [[2, ["meteor", "canyon", "cobalt"]], [6, ["velvet", "thunder", "violet"]], [10, ["ripple", "rocket", "river"]]]; const pick = o.pick || {};
    return sheet.open({ title: "Confírmala", step: `2 de ${TOTAL}`, back: () => F.setup("backup"),
      body: Q.map(([i, opts]) => `<div class="ask"><span>Palabra ${i + 1}</span><div class="chips" data-q="${i}">${opts.map((w) => `<button class="fchip" data-w="${w}" aria-pressed="${pick[i] === w}">${w}</button>`).join("")}</div></div>`).join(""),
      foot: primary("go", "Continuar", "disabled"), mount: (b) => {
        const ok = () => Q.every(([i]) => pick[i] === WORDS[i]); const upd = () => { $("#go", b).disabled = !ok(); };
        $$("[data-q]", b).forEach((g) => $$(".fchip", g).forEach((x) => x.onclick = () => { pick[g.dataset.q] = x.dataset.w; $$(".fchip", g).forEach((y) => y.setAttribute("aria-pressed", y === x)); upd(); }));
        upd(); on(b, "go", () => F.setup("ai")); } });
  }
  if (step === "ai") return sheet.open({ title: "Activar IA y datos", step: `3 de ${TOTAL}`, back: () => F.setup("backup"),
    body: `<div class="costs">${kv("Profito", "0 $")}${kv("IA", "tu clave de Typesafe, normalmente < 1 $/mes, o gratis sin IA")}${kv("Datos de Solana", "gratis (RPC público + DexScreener)")}</div>
      <div class="field"><label class="field__label" for="tk">Clave de Typesafe (opcional)</label><input class="input" id="tk" type="password" autocomplete="off" spellcheck="false" placeholder="Pégala aquí" value="${o.filled ? "••••••••••" : ""}"></div>
      <p class="hint hint--sm">Consíguela en <a href="https://console.typesafe.ai/keys" target="_blank" rel="noopener">console.typesafe.ai/keys</a>. Sin clave, el Agente de compra usa una regla fija.</p>`,
    foot: `${primary("go", "Continuar")}<p class="sheet__note">Profito no te pide tarjeta. Si usas IA, la cobra Typesafe directamente.</p>`, mount: (b) => on(b, "go", () => F.setup("cfg")) });
  if (step === "cfg") {
    const tag = "cfg", chips = (n) => `<div class="cfg">${["IA", "Datos", "Wallet"].map((t, i) => `<span class="cfg__i" data-s="${i < n ? "done" : i === n ? "active" : ""}"><i></i>${t}</span>`).join("")}</div>`;
    const fin = o.state === "done";
    const show = (n) => sheet.open({ tag, title: "Configurando…", step: `3 de ${TOTAL}`, body: `<div class="big"><div class="ring" data-s="${n > 2 ? "done" : "wait"}">${n > 2 ? "✓" : ""}</div><h3>${n > 2 ? "Todo listo" : "Configurando…"}</h3>${chips(n)}</div>`, foot: n > 2 ? primary("go", "Añadir dinero") : null, mount: (b) => n > 2 && on(b, "go", () => F.add(true)) });
    if (fin) return show(3);
    if (o.state !== undefined) return show(o.state);
    show(0); sheet.later(() => sheet.tag() === tag && show(1), 900); sheet.later(() => sheet.tag() === tag && show(2), 1800); sheet.later(() => sheet.tag() === tag && show(3), 2700); return;
  }
};

/* ───────── Add money: Comprar (Apple Pay / transferencia) · Enviar (USDC / SOL) → your own wallet ───────── */
const D = { amt: 50, m: "apple", tab: "send", coin: "usdc", first: false };
const fee = (v, m) => (m === "bank" ? Math.max(0.25, v * 0.004) : v * 0.015);
const eta = (m) => (m === "bank" ? "1-2 h" : "Al momento");
F.add = (first, tab) => {
  D.first = !!first; if (tab) D.tab = tab;
  sheet.open({ title: "Añadir dinero", step: first ? `4 de ${TOTAL}` : "",
    body: `<div class="seg" id="dt"><button data-t="send">Enviar desde un exchange (gratis)</button><button data-t="buy">Comprar con tarjeta (externo)</button></div><div class="col" id="dpane"></div>`,
    foot: `${primary("go", "")}${first ? text("later", "Más tarde") : ""}`,
    mount: (b) => {
      const pane = $("#dpane", b), go = $("#go", b);
      const paint = () => {
        $$("#dt button", b).forEach((x) => x.setAttribute("aria-pressed", x.dataset.t === D.tab));
        if (D.tab === "buy") {
          const v = D.amt, f = fee(v, D.m), msg = v < 10 ? "Mínimo 10 $. Para menos, envía USDC." : "";
          pane.innerHTML = `<div class="field"><label class="sr" for="amt">Importe</label><div class="amount"><input class="input" id="amt" inputmode="decimal" value="${v}" autocomplete="off"></div><p class="err" id="err" ${msg ? "" : "hidden"}>${msg}</p></div>
            <div class="quick">${[20, 50, 100, 250].map((x) => `<button class="btn btn--secondary btn--sm" data-v="${x}" aria-pressed="${x === v}">${x} $</button>`).join("")}</div>
            <div class="methods">${[["apple", "Apple Pay", "Al momento", "1,5 %"], ["bank", "Transferencia", "1-2 h", "0,4 %"]].map(([k, t, s, c]) => `<button class="method" data-p="${k}" aria-pressed="${D.m === k}"><span><b>${t}</b><small>${s}</small></span><em>${c}</em></button>`).join("")}</div>
            <div class="costs">${kv("Profito", "0 $")}${kv("Proveedor de pago · a coste", usd(f))}${kv("Llegan a tu wallet", usd(Math.max(0, v - f)))}</div>`;
          $$(".method", pane).forEach((x) => x.onclick = () => { D.m = x.dataset.p; paint(); });
          $$(".quick .btn", pane).forEach((x) => x.onclick = () => { D.amt = +x.dataset.v; paint(); });
          $("#amt", pane).oninput = (e) => { D.amt = parseAmt(e.target.value); $("#err", pane).hidden = D.amt >= 10; $("#err", pane).textContent = "Mínimo 10 $. Para menos, envía USDC."; go.disabled = D.amt < 10; };
          go.textContent = D.m === "apple" ? "Pagar con Apple Pay" : "Continuar"; go.disabled = !!msg;
        } else {
          pane.innerHTML = `<div class="chips">${[["usdc", "USDC"], ["sol", "SOL"]].map(([k, t]) => `<button class="fchip fchip--coin" data-c="${k}" aria-pressed="${D.coin === k}"><img class="coin coin--xs" src="vendor/logos/${k}.svg" alt="${t}">${t}</button>`).join("")}</div>
            ${qr(D.coin === "usdc" ? 7 : 11)}<div class="addr"><span>${ADDR.slice(0, 18)}<br>${ADDR.slice(18)}</span><button class="btn btn--secondary btn--sm" id="cp">Copiar</button></div>
            <p class="err">Solo red Solana. Otras redes se pierden.</p><div class="costs">${kv("Profito", "0 $")}${kv("Red Solana", "~0,001 $ por operación + comisión del pool")}${kv("Mínimo", "2 $")}</div>`;
          $$(".fchip", pane).forEach((x) => x.onclick = () => { D.coin = x.dataset.c; paint(); }); $("#cp", pane).onclick = () => toast("Dirección copiada");
          go.textContent = "Copiar dirección"; go.disabled = false;
        }
      };
      $$("#dt button", b).forEach((x) => x.onclick = () => { D.tab = x.dataset.t; paint(); });
      go.onclick = () => (D.tab === "send" ? toast("Dirección copiada") : F.addStatus()); on(b, "later", sheet.close); paint();
    } });
};
F.addStatus = () => {
  const v = D.amt, f = fee(v, D.m), first = D.first, id = PF.newId(), net = v - f, tag = "dep-" + id;
  const entry = { id, k: "dep", title: "Depósito", sub: D.m === "bank" ? "Transferencia" : "Apple Pay", amt: net, fee: f, ts: Date.now(), st: "pending" };
  S.moves.unshift(entry); S.pending.push(entry);
  const show = (st) => sheet.open({ tag, title: "Depósito", body: steps([[st > 0 ? "done" : "active", D.m === "apple" ? "Pagado con Apple Pay" : "Transferencia enviada"], [st > 0 ? "active" : "", `En camino · ${eta(D.m)}`], ["", "En tu wallet"]]) + `<p class="hint">Puedes cerrar esto. ${first ? "Los agentes arrancan en cuanto entre el dinero." : ""}</p>`, foot: second("cl", "Cerrar"), mount: (b) => on(b, "cl", sheet.close) });
  show(0); sheet.later(() => sheet.tag() === tag && show(1), 1000);
  setTimeout(() => {
    entry.st = "ok"; S.pending = S.pending.filter((x) => x !== entry);
    if (first) PF.startAgents(net); else { E.deposit(net); V.balance(); }
    if (sheet.tag() === tag) sheet.open({ tag: "", title: first ? "Todo listo" : "Depósito", body: done(first ? "Agentes en marcha" : "Depósito recibido", first ? "La primera compra llega cuando aparece un aviso. Puede tardar de minutos a horas." : `+${usd(net)} en tu efectivo.`), foot: primary("ok", "Listo"), mount: (b) => on(b, "ok", sheet.close) });
    else toast(`Depósito recibido · +${usd(net)}`);
  }, 3200);
};
F.addFail = () => sheet.open({ title: "Depósito", body: done("No se pudo cobrar", "Tu banco rechazó el pago. No hemos movido tu dinero.", "fail", "!"), foot: primary("again", "Probar otro método"), mount: (b) => on(b, "again", () => F.add()) });
F.started = () => sheet.open({ title: "Todo listo", body: done("Agentes en marcha", "La primera compra llega cuando aparece un aviso. Puede tardar de minutos a horas."), foot: primary("ok", "Listo"), mount: (b) => on(b, "ok", sheet.close) });
})();
