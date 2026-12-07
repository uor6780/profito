/* i18n.js — the whole translation layer (no dependencies). Loaded first, before every other script.
 *
 *   tr("Add money")                     English text IS the key; English is the built-in language, nothing to load.
 *   tr("{n} coins open", { n: 3 })      {name} placeholders. Values are inserted as given (they may contain HTML).
 *   trs(text)                           translates TEXT THE DAEMON SENT (feed rows, errors, notes). It matches exact keys and
 *                                       also keys with {placeholders} against the rendered sentence ("Already 4 coins open").
 *
 * Languages are plain files: ui/i18n/<code>.json = { "_name": "Español", "_locale": "es-ES", ...number format..., "English text": "Texto" }.
 * Adding a language = adding one such file (copy en.json, translate the values). The daemon lists the folder (GET /api/lang).
 * The chosen language lives in profito.toml ([ui] language) and is cached in localStorage so the first paint is already right.
 * Changing it reloads the page (every sheet and row is rebuilt in the new language). English is the default whatever the system language is. */
(() => {
"use strict";
const LS = "profito.lang";
const I = { lang: "en", dict: {}, pats: [], fmt: { locale: "en-US", dec: ".", grp: ",", curAfter: false, pctSpace: false } };
const get = (k) => { try { return localStorage.getItem(k); } catch { return null; } };
const put = (k, v) => { try { localStorage.setItem(k, v); } catch {} };
const valid = (c) => /^[a-z]{2,3}(-[A-Za-z0-9]{2,8})?$/.test(c || "");

const fmt = (s, v) => (v ? s.replace(/\{(\w+)\}/g, (m, k) => (k in v ? v[k] : m)) : s);
const tr = (key, vars) => fmt(Object.prototype.hasOwnProperty.call(I.dict, key) ? I.dict[key] : key, vars);
const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const compile = () => {
  I.pats = Object.keys(I.dict).filter((k) => /\{\w+\}/.test(k) && I.dict[k] !== k).map((k) => {
    const names = []; const src = k.split(/(\{\w+\})/).map((p) => { const m = /^\{(\w+)\}$/.exec(p); if (m) { names.push(m[1]); return "(.+?)"; } return esc(p); }).join("");
    return { re: new RegExp("^" + src + "$", "s"), names, to: I.dict[k] };
  }).sort((a, b) => b.re.source.length - a.re.source.length);
};
const trs = (s) => {
  if (s == null || I.lang === "en") return s;
  s = String(s);
  if (Object.prototype.hasOwnProperty.call(I.dict, s)) return I.dict[s];
  for (const p of I.pats) { const m = p.re.exec(s); if (m) { const v = {}; p.names.forEach((n, i) => (v[n] = trs(m[i + 1]))); return fmt(p.to, v); } }
  if (s.includes(" · ")) { const t = s.split(" · ").map(trs); if (t.some((x, i) => x !== s.split(" · ")[i])) return t.join(" · "); }   /* "@trader · reason": translate each part */
  return s;
};

/* dictionary: a synchronous read of a tiny local file, so the very first render is already translated */
const load = (code) => {
  if (!valid(code) || code === "en") return null;
  try { const x = new XMLHttpRequest(); x.open("GET", "i18n/" + code + ".json", false); x.send(); if (x.status === 200) return JSON.parse(x.responseText); } catch {}
  return null;
};
const apply = (d, code) => {
  I.lang = code; I.dict = d || {}; compile();
  const f = I.fmt, L = (k, def) => (typeof I.dict[k] === "string" ? I.dict[k] : def);
  f.locale = L("_locale", "en-US"); f.dec = L("_decimal", "."); f.grp = L("_group", ","); f.curAfter = L("_currency_after", "false") === "true"; f.pctSpace = L("_percent_space", "false") === "true";
  document.documentElement.lang = code;
};
let want = get(LS); if (!valid(want)) want = "en";
let d = load(want); if (!d) want = "en";
apply(d, want);

/* static HTML: elements carry their English text; data-i18n translates the text, data-i18n-attr="aria-label,title,placeholder" the attributes */
const walk = (root) => {
  if (I.lang === "en") return;
  root.querySelectorAll("[data-i18n]").forEach((el) => { el.textContent = tr(el.getAttribute("data-i18n") || el.textContent.trim()); });
  root.querySelectorAll("[data-i18n-attr]").forEach((el) => el.getAttribute("data-i18n-attr").split(",").forEach((a) => { const v = el.getAttribute(a.trim()); if (v) el.setAttribute(a.trim(), tr(v)); }));
};
if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", () => walk(document)); else walk(document);

/* the daemon is the source of truth ([ui] language in profito.toml): follow it once, then it is cached */
let langs = null;
const sync = async (api) => {
  const r = await api("GET", "/api/lang"); if (!r.ok) return null;
  langs = r.data.available || []; const cfg = r.data.language;
  if (get(LS + ".local") === "1") return r.data;               /* this device chose its own language (phone: cannot change the daemon's) */
  if (valid(cfg) && cfg !== I.lang && langs.some((l) => l.code === cfg)) { put(LS, cfg); location.reload(); }
  else if (valid(cfg) && cfg === I.lang) put(LS, cfg);
  return r.data;
};
const set = async (api, code) => {
  if (!valid(code)) return { ok: false, error: "Invalid language" };
  const r = await api("POST", "/api/lang", { language: code });
  if (r.ok) { put(LS, code); put(LS + ".local", "0"); location.reload(); }
  else if (r.status === 403 || r.status === 405 || r.status === 401) { put(LS, code); put(LS + ".local", "1"); location.reload(); return { ok: true }; }
  return r;
};

window.tr = tr; window.trs = trs;
window.PFI18N = { get lang() { return I.lang; }, fmt: I.fmt, tr, trs, sync, set, languages: () => langs, walk };
})();
