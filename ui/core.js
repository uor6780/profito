/* v3.3 · core.js — shared state, helpers, and the two base components every flow uses: Sheet and Toast.
 * Leptos port: `state.rs` (signals) + `ui/sheet.rs` + `ui/toast.rs`. Other files read window.PF. */
(() => {
"use strict";
const A = window.PFA, { NB } = A;
const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
const store = { get(k) { try { return localStorage.getItem(k); } catch { return null; } }, set(k, v) { try { localStorage.setItem(k, v); } catch {} } };

/* ───────── session. Demo = only with #demo (shows the ribbon). ?s= picks a demo-like state for review. ───────── */
const qs = new URLSearchParams(location.search), isDemo = location.hash === "#demo";
const mode = qs.get("s") || "live";            /* live (daemon) | new (empty first-run look) | remote (the phone remote, also the Android app) */
const LIVE = mode !== "new";
const REMOTE = !!window.PROFITO_REMOTE || mode === "remote";   /* phone layout: same page, controlling the computer (the phone listener sets PROFITO_REMOTE) */
if (mode === "remote") window.PROFITO_REMOTE = true;
if (REMOTE) document.body.dataset.remote = ""; else document.body.dataset.chrome = "";

const E = window.PFE();
const S = { running: false, tab: "closed", chart: null, pending: [], away: mode === "away", cap: 5, phone: null };   /* desktop: the paired phones, polled from /api/remote (sheets-remote.js) */
const DAY = 864e5, nextTs = 0;
let rid = 20930;
const newId = () => "PF-" + ++rid;
/* movements the account already has (demo / returning user). Trades are added live from E.closed. */
S.moves = [];   /* M1: no real money movements; app.js adds the paper starting balance */

/* ───────── small view helpers ───────── */
const delta = (n, text) => `<span class="delta" data-s="${A.dir(n)}">${A.dir(n) === "flat" ? "" : '<i class="tri"></i>'}${text}</span>`;
const nameOf = (k, full) => { const a = A.AGENTS[k]; return k === "m1" && E.m2 ? (full ? tr("Seller agent 1") : tr("Sell 1")) : full ? a.name : a.short; };
const chip = (k, full) => `<span class="chip chip--${k}">${full ? `<span class="n-long">${nameOf(k, true)}</span><span class="n-short">${nameOf(k)}</span>` : nameOf(k)}</span>`;
const FALLBACK_LOGO = "vendor/logos/coin.svg";
const coinImg = (c, cls = "") => `<img class="coin ${cls}" src="${c.logo}" alt="${c.t}" width="36" height="36" referrerpolicy="no-referrer" onerror="this.onerror=null;this.src='${FALLBACK_LOGO}'">`;
/* generated avatars (never letter initials): a symmetric 5x5 pattern, colour from a hash of the trader id */
const hash32 = (str) => { let h = 2166136261; for (const ch of String(str)) { h ^= ch.charCodeAt(0); h = Math.imul(h, 16777619); } return h >>> 0; };
const identicon = (seed) => { let h = hash32(seed), hue = h % 360; const rnd = () => { h ^= h << 13; h >>>= 0; h ^= h >>> 17; h ^= h << 5; h >>>= 0; return h / 4294967296; };
  let cells = ""; for (let y = 0; y < 5; y++) for (let x = 0; x < 3; x++) if (rnd() > 0.45) { cells += `<rect x="${2.5 + x * 3}" y="${2.5 + y * 3}" width="3" height="3"/>`; if (x < 2) cells += `<rect x="${2.5 + (4 - x) * 3}" y="${2.5 + y * 3}" width="3" height="3"/>`; }
  return `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="20" height="20" rx="10" fill="hsl(${hue},45%,24%)"/><g fill="hsl(${hue},75%,70%)">${cells}</g></svg>`)}`; };
const BUNDLED = new Set(A.TRADERS.map((x) => x.avatar));          /* only the demo characters ship an avatar file; every real trader gets a generated one */
const avatarImg = (t) => { const fb = identicon(t.id || t.handle || "?");
  return `<img class="avatar" src="${t.avatar && BUNDLED.has(t.avatar) ? t.avatar : fb}" alt="${String(t.handle || "").replace(/[<>&"']/g, "")}" width="20" height="20" onerror="this.onerror=null;this.src='${fb}'">`; };
const ts = (t) => `<time data-ts="${t}">${A.ago(t)}</time>`;
const kv = (a, b, cls = "") => `<div class="kv ${cls}"><span>${a}</span><b>${b}</b></div>`;
const eur = (n) => A.usd(n, 2);
const parseAmt = (v) => Math.max(0, parseFloat(String(v).replace(",", ".")) || 0);

/* ───────── Toast ───────── */
let toastT;
function toast(msg, ms = 3600, act) { const t = $("#toast"); t.textContent = msg;
  if (act) { const b = document.createElement("button"); b.className = "toast__act"; b.textContent = act.label; b.onclick = () => { t.hidden = true; clearTimeout(toastT); act.fn(); }; t.append(" ", b); ms = Math.max(ms, 7000); }
  t.hidden = false; clearTimeout(toastT); toastT = setTimeout(() => (t.hidden = true), ms); }

/* ───────── Sheet: one component; flows swap its content. `back` shows ‹, `later()` timers die with the sheet. ───────── */
const sheet = (() => {
  const root = document.createElement("div"); root.className = "sheet-root"; root.innerHTML = `<div class="sheet-backdrop"></div><section class="sheet" role="dialog" aria-modal="true"></section>`; document.body.append(root);
  const box = $(".sheet", root); let timers = [], tag = "", onclose = null;
  const clear = () => { timers.forEach(clearTimeout); timers = []; };
  const close = () => { const was = root.dataset.open === "true", f = onclose; root.dataset.open = "false"; clear(); tag = ""; onclose = null; if (was && f) f(); };
  $(".sheet-backdrop", root).onclick = close; document.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); });
  function open({ title, step, body, foot, mount, back, tag: tg, onclose: oc }) {
    clear(); tag = tg || ""; onclose = oc || null;
    box.innerHTML = `<header class="sheet__head">${back ? '<button class="sheet__back" aria-label="${tr("Back")}">‹</button>' : ""}<h2 class="sheet__title">${title}</h2><span class="sheet__step">${step || ""}</span><button class="sheet__close" aria-label="${tr("Close")}">×</button></header><div class="sheet__body">${body}</div><footer class="sheet__foot"${foot ? "" : " hidden"}>${foot || ""}</footer>`;
    $(".sheet__close", box).onclick = close; if (back) $(".sheet__back", box).onclick = back;
    root.dataset.open = "true"; mount && mount(box);
  }
  return { open, close, box, tag: () => tag, isOpen: () => root.dataset.open === "true", later(fn, ms) { const t = setTimeout(fn, ms); timers.push(t); return t; } };
})();

window.PF = { A, NB, $, $$, store, mode, isDemo, LIVE, REMOTE, E, S, DAY, nextTs, newId, delta, nameOf, chip, coinImg, avatarImg, identicon, ts, kv, eur, parseAmt, toast, sheet, V: {}, F: {} };
})();
