/* v3.0 · data.js — invented demo data + number formatting. Everything here is fictional.
 * Leptos port: `models.rs` (Coin, Trader) + `fmt.rs`. */
(function () {
"use strict";
const NB = " ";

/* ───────── formatting (es-ES, tabular) ───────── */
const group = (n) => String(Math.round(Math.abs(n))).replace(/\B(?=(\d{3})+(?!\d))/g, ".");
const num = (n, d = 2) => { const f = Math.abs(n).toFixed(d), [i, dec] = f.split("."); return group(+i) .replace(/^$/, "0") + (dec ? "," + dec : ""); };
const usd = (n, d = 2) => `${n < 0 ? "−" : ""}${num(n, d)}${NB}$`;
const sgn = (n) => (n < 0 ? "−" : "+");
const susd = (n, d = 2) => `${sgn(n)}${num(n, d)}${NB}$`;
const pct = (n, d = 1) => `${sgn(n)}${num(n * 100, d)}${NB}%`;
const mc = (v) => v >= 1e6 ? `${num(v / 1e6, 1)}${NB}M${NB}$` : `${Math.round(v / 1e3)}${NB}k${NB}$`;
const dshort = (ts) => new Date(ts).toLocaleDateString("es-ES", { day: "numeric", month: "short" }).replace(".", "");
const dlong = (ts) => dshort(ts) + " · " + new Date(ts).toLocaleTimeString("es-ES", { hour: "2-digit", minute: "2-digit" });
const dir = (n) => (Math.abs(n) < 0.005 ? "flat" : n > 0 ? "up" : "down");
const ago = (ts, now = Date.now()) => {
  const s = Math.max(0, Math.round((now - ts) / 1000));
  if (s < 4) return "ahora";
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} d`;
};

/* ───────── random helpers ───────── */
const rnd = (a, b) => a + Math.random() * (b - a);
const pick = (a) => a[Math.floor(Math.random() * a.length)];
const gauss = () => { let u = 0, v = 0; while (!u) u = Math.random(); while (!v) v = Math.random(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(2 * Math.PI * v); };

/* ───────── invented memecoins (logos in vendor/logos/) ───────── */
const COINS = ["MOCHI", "GLORP", "ZAPO", "KIWI", "NIMBO", "TACO", "BLORT", "YETI", "RAMEN", "HOPPY"]
  .map((t) => ({ t, logo: `vendor/logos/${t.toLowerCase()}.svg` }));

/* ───────── invented big traders (avatars in vendor/avatars/) ───────── */
const TRADERS = [
  { id: "kofi-mensah", handle: "@kofi_mensah", crit: "482 k seguidores" },
  { id: "valeria-cruz", handle: "@valecruz", crit: "1,2 M $ en cartera" },
  { id: "bastian-keller", handle: "@bastikeller", crit: "215 k seguidores" },
  { id: "nadia-belkacem", handle: "@nadia_bk", crit: "640 k $ en cartera" },
  { id: "ibai-etxeberria", handle: "@ibai_eh", crit: "318 k seguidores" },
  { id: "freya-holm", handle: "@freyaholm", crit: "2,4 M $ en cartera" },
  { id: "dario-esposito", handle: "@darioesp", crit: "151 k seguidores" },
  { id: "mina-park", handle: "@mina_park", crit: "890 k $ en cartera" },
].map((t) => ({ ...t, avatar: `vendor/avatars/${t.id}.svg` }));

const AGENTS = {
  buyer: { key: "buyer", name: "Agente de compra", short: "Compra" },
  m1: { key: "m1", name: "Agente de venta", short: "Venta" },
  m2: { key: "m2", name: "Agente de venta 2", short: "Venta 2" },
};

window.PFA = { dshort, dlong, NB, group, num, usd, susd, pct, mc, dir, ago, rnd, pick, gauss, COINS, TRADERS, AGENTS, sgn };
})();
