/* v3.0 · data.js — invented demo data + number formatting. Everything here is fictional.
 * Leptos port: `models.rs` (Coin, Trader) + `fmt.rs`. */
(function () {
"use strict";
const NB = " ";

/* ───────── formatting: follows the language file (_locale, _decimal, _group, _currency_after, _percent_space) ───────── */
const F = window.PFI18N.fmt, sp = () => (F.pctSpace ? NB : "");
const group = (n) => String(Math.round(Math.abs(n))).replace(/\B(?=(\d{3})+(?!\d))/g, F.grp);
const num = (n, d = 2) => { const f = Math.abs(n).toFixed(d), [i, dec] = f.split("."); return group(+i).replace(/^$/, "0") + (dec ? F.dec + dec : ""); };
const cur = (s) => (F.curAfter ? `${s}${NB}$` : `$${s}`);
const usd = (n, d = 2) => `${n < 0 ? "−" : ""}${cur(num(n, d))}`;
const sgn = (n) => (n < 0 ? "−" : "+");
const susd = (n, d = 2) => `${sgn(n)}${cur(num(n, d))}`;
const pct = (n, d = 1) => `${sgn(n)}${num(n * 100, d)}${sp()}%`;
const pw = (n, d = 0) => `${num(n * 100, d)}${sp()}%`;   /* unsigned percent of a fraction: pw(0.2) = "20 %" / "20%" */
const mc = (v) => v >= 1e6 ? (F.curAfter ? `${num(v / 1e6, 1)}${NB}M${NB}$` : `$${num(v / 1e6, 1)}M`) : (F.curAfter ? `${Math.round(v / 1e3)}${NB}k${NB}$` : `$${Math.round(v / 1e3)}k`);
const dshort = (ts) => new Date(ts).toLocaleDateString(F.locale, { day: "numeric", month: "short" }).replace(".", "");
const dlong = (ts) => dshort(ts) + " · " + new Date(ts).toLocaleTimeString(F.locale, { hour: "2-digit", minute: "2-digit" });
const dir = (n) => (Math.abs(n) < 0.005 ? "flat" : n > 0 ? "up" : "down");
const ago = (ts, now = Date.now()) => {
  const s = Math.max(0, Math.round((now - ts) / 1000));
  if (s < 4) return tr("now");
  if (s < 60) return tr("{n} s", { n: s });
  if (s < 3600) return tr("{n} min", { n: Math.floor(s / 60) });
  if (s < 86400) return tr("{n} h", { n: Math.floor(s / 3600) });
  return tr("{n} d", { n: Math.floor(s / 86400) });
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
  { id: "kofi-mensah", handle: "@kofi_mensah", crit: tr("{n} followers", { n: "482 k" }) },
  { id: "valeria-cruz", handle: "@valecruz", crit: tr("{n} in portfolio", { n: mc(1.2e6) }) },
  { id: "bastian-keller", handle: "@bastikeller", crit: tr("{n} followers", { n: "215 k" }) },
  { id: "nadia-belkacem", handle: "@nadia_bk", crit: tr("{n} in portfolio", { n: mc(640e3) }) },
  { id: "ibai-etxeberria", handle: "@ibai_eh", crit: tr("{n} followers", { n: "318 k" }) },
  { id: "freya-holm", handle: "@freyaholm", crit: tr("{n} in portfolio", { n: mc(2.4e6) }) },
  { id: "dario-esposito", handle: "@darioesp", crit: tr("{n} followers", { n: "151 k" }) },
  { id: "mina-park", handle: "@mina_park", crit: tr("{n} in portfolio", { n: mc(890e3) }) },
].map((t) => ({ ...t, avatar: `vendor/avatars/${t.id}.svg` }));

const AGENTS = {
  buyer: { key: "buyer", name: tr("Buyer agent"), short: tr("Buy") },
  m1: { key: "m1", name: tr("Seller agent"), short: tr("Sell") },
  m2: { key: "m2", name: tr("Seller agent 2"), short: tr("Sell 2") },
};

window.PFA = { dshort, dlong, NB, group, num, usd, susd, pct, pw, mc, dir, ago, rnd, pick, gauss, COINS, TRADERS, AGENTS, sgn };
})();
