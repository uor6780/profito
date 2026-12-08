/* M5 · remote.js — the phone's side of the Profito remote: pairing and signed requests.
 * Same protocol as crates/profito-api/src/remote.rs (read its header comment; SECURITY.md has the threat model):
 *   pairing  QR = http://LAN-IP:port/#p=TOKEN. The phone makes its own random device key K and sends only SK = SHA-256(K) plus
 *            HMAC(TOKEN, "pair1\nNAME\nSK"); the computer answers with HMAC(TOKEN, "ok1\nID\nCOMPUTER") so the phone knows it is
 *            talking to the computer that showed the QR. K never leaves this phone (localStorage).
 *   requests proof = K xor HMAC-SHA256(SK, "PROFITO1\nMETHOD\nTARGET\nTS\nNONCE\nSHA256(BODY)"), sent as X-P-* headers
 *            (WebSocket: ?d=&t=&n=&p= in the URL). Timestamp must be within 60 s of the computer's clock, the nonce is single use.
 * Pure JavaScript SHA-256/HMAC on purpose: crypto.subtle only exists on HTTPS, and a home network is plain HTTP.
 * Works in a browser and in Node (tests). */
(function (root) {
"use strict";
const enc = new TextEncoder();
/* Translation: the page loads i18n.js first (window.tr); in Node (tests, smoke script) or if it is missing, English text = key. */
const tr = (key, vars) => (typeof root.tr === "function" ? root.tr(key, vars) : vars ? String(key).replace(/\{(\w+)\}/g, (m, k) => (k in vars ? vars[k] : m)) : key);
const K256 = new Uint32Array([0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2]);

function sha256(msg) {                                   /* Uint8Array -> Uint8Array(32) */
  const h = new Uint32Array([0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19]);
  const n = msg.length, padded = new Uint8Array(((n + 9 + 63) >> 6) << 6);
  padded.set(msg); padded[n] = 0x80;
  const dv = new DataView(padded.buffer), bits = n * 8;
  dv.setUint32(padded.length - 8, Math.floor(bits / 0x100000000)); dv.setUint32(padded.length - 4, bits >>> 0);
  const w = new Uint32Array(64);
  for (let off = 0; off < padded.length; off += 64) {
    for (let i = 0; i < 16; i++) w[i] = dv.getUint32(off + i * 4);
    for (let i = 16; i < 64; i++) {
      const a = w[i - 15], b = w[i - 2];
      const s0 = ((a >>> 7) | (a << 25)) ^ ((a >>> 18) | (a << 14)) ^ (a >>> 3), s1 = ((b >>> 17) | (b << 15)) ^ ((b >>> 19) | (b << 13)) ^ (b >>> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) >>> 0;
    }
    let [a, b, c, d, e, f, g, hh] = h;
    for (let i = 0; i < 64; i++) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7)), ch = (e & f) ^ (~e & g);
      const t1 = (hh + S1 + ch + K256[i] + w[i]) >>> 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10)), mj = (a & b) ^ (a & c) ^ (b & c);
      const t2 = (S0 + mj) >>> 0;
      hh = g; g = f; f = e; e = (d + t1) >>> 0; d = c; c = b; b = a; a = (t1 + t2) >>> 0;
    }
    h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
  }
  const out = new Uint8Array(32), o = new DataView(out.buffer); for (let i = 0; i < 8; i++) o.setUint32(i * 4, h[i]);
  return out;
}
function hmac(key, msg) {
  if (key.length > 64) key = sha256(key);
  const k = new Uint8Array(64); k.set(key);
  const ip = new Uint8Array(64 + msg.length), op = new Uint8Array(96);
  for (let i = 0; i < 64; i++) { ip[i] = k[i] ^ 0x36; op[i] = k[i] ^ 0x5c; }
  ip.set(msg, 64); op.set(sha256(ip), 64);
  return sha256(op);
}
const hex = (b) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
const b64u = (b) => { let s = ""; for (const x of b) s += String.fromCharCode(x); return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""); };
const unb64u = (s) => { s = s.replace(/-/g, "+").replace(/_/g, "/"); while (s.length % 4) s += "="; const r = atob(s); return Uint8Array.from(r, (c) => c.charCodeAt(0)); };
const rand = (n) => { const b = new Uint8Array(n); (root.crypto || globalThis.crypto).getRandomValues(b); return b; };
const text = (s) => enc.encode(s);
/* same cleaning as clean_text() in remote.rs */
const cleanName = (s) => Array.from(String(s).replace(/[\u0000-\u001f\u007f-\u009f<>&"'`]/g, "").trim()).slice(0, 40).join("") || tr("Phone");

const canonical = (method, target, ts, nonce, body) => ["PROFITO1", method, target, String(ts), nonce, hex(sha256(text(body || "")))].join("\n");
const proof = (K, message) => { const mask = hmac(sha256(K), text(message)), out = new Uint8Array(32); for (let i = 0; i < 32; i++) out[i] = K[i] ^ mask[i]; return out; };

/* ───────── state of this phone ───────── */
const KEY = "profito.remote";
let skew = 0;                                              /* computer clock minus phone clock, ms */
const load = () => { try { return JSON.parse(localStorage.getItem(KEY) || "null"); } catch { return null; } };
const save = (v) => { try { v ? localStorage.setItem(KEY, JSON.stringify(v)) : localStorage.removeItem(KEY); } catch {} };
let creds = typeof localStorage === "undefined" ? null : load();
const base = () => (creds && creds.base) || "";            /* "" = same origin (the PWA opened from the computer's address) */
const handlers = { revoked: [] };

function deviceName() {
  const ua = (typeof navigator !== "undefined" && navigator.userAgent) || "";
  if (/iPhone/.test(ua)) return "iPhone"; if (/iPad/.test(ua)) return "iPad";
  const m = /Android[^;)]*;\s*([^;)]+?)(\sBuild|\))/.exec(ua); if (/Android/.test(ua)) return m && m[1] ? "Android " + m[1].trim() : "Android";
  return tr("Phone");
}
const noteTime = (r) => { const t = r && r.headers && +r.headers.get("x-p-time"); if (t) skew = t - Date.now(); };

async function signedFetch(method, path, body, retried) {
  if (!creds) return new Response(JSON.stringify({ ok: false, code: "unauthorized", error: tr("No computer is connected") }), { status: 401 });
  const bodyStr = body === undefined ? "" : JSON.stringify(body), ts = Date.now() + skew, nonce = hex(rand(12));
  const p = b64u(proof(unb64u(creds.k), canonical(method, path, ts, nonce, bodyStr)));
  let r;
  try {
    r = await fetch(base() + path, { method, headers: { "Content-Type": "application/json", "X-P-Device": creds.id, "X-P-Ts": String(ts), "X-P-Nonce": nonce, "X-P-Sig": p }, body: bodyStr || undefined });
  } catch (e) { throw e; }
  noteTime(r);
  if (r.status === 401) {
    let d = {}; try { d = await r.clone().json(); } catch {}
    if (d.code === "stale" && !retried) { if (d.serverTime) skew = d.serverTime - Date.now(); return signedFetch(method, path, body, true); }
    if (d.code === "unauthorized") { handlers.revoked.forEach((f) => f()); }
  }
  return r;
}
function wsUrl() {
  const ts = Date.now() + skew, nonce = hex(rand(12)), p = b64u(proof(unb64u(creds.k), canonical("GET", "/ws", ts, nonce, "")));
  const origin = base() || location.origin, u = origin.replace(/^http/, "ws");
  return `${u}/ws?d=${creds.id}&t=${ts}&n=${nonce}&p=${p}`;
}

async function pair(origin, token, name) {
  name = cleanName(name || deviceName());
  const K = rand(32), SK = b64u(sha256(K)), T = unb64u(token);
  const mac = b64u(hmac(T, text(`pair1\n${name}\n${SK}`)));
  let r, d;
  try { r = await fetch(origin + "/r/pair", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ name, sk: SK, mac }) }); d = await r.json(); }
  catch (e) { return { ok: false, error: tr("Cannot find your computer. Check that it is on and on the same Wi-Fi network.") }; }
  noteTime(r);
  if (!r.ok) return { ok: false, error: d.error || tr("Could not connect"), code: d.code };
  const want = b64u(hmac(T, text(`ok1\n${d.deviceId}\n${d.computer}`)));
  if (want !== d.mac) return { ok: false, error: tr("That server does not know the QR code. Not connected.") };
  creds = { base: origin, id: d.deviceId, k: b64u(K), computer: d.computer, name };
  save(creds);
  return { ok: true, computer: d.computer };
}

/* Called once at page start. Reads a pairing link from the URL fragment (#p=TOKEN), pairs, and cleans the address bar. */
async function boot() {
  const m = /[#&]p=([A-Za-z0-9_-]+)/.exec(location.hash || "");
  if (m) {
    try { history.replaceState(null, "", location.pathname + location.search); } catch {}
    const origin = /^https?:/.test(location.protocol) && !(creds && creds.base && location.origin !== creds.base) ? location.origin : "";
    if (origin) { const r = await pair(origin, m[1]); if (!r.ok) return { ok: false, error: r.error }; }
  }
  return { ok: !!creds };
}
/* Android app: the page is bundled, the computer's address comes from a pasted link such as http://192.168.1.5:8788/#p=TOKEN */
async function pairFromLink(link) {
  let u; try { u = new URL(String(link).trim()); } catch { return { ok: false, error: tr("That link is not valid") }; }
  const m = /[#&]p=([A-Za-z0-9_-]+)/.exec(u.hash || "");
  if (!/^https?:$/.test(u.protocol) || !m) return { ok: false, error: tr("The QR code is missing from the link") };
  return pair(u.origin, m[1]);
}
const forget = () => { creds = null; save(null); };
const api = {
  sha256, hmac, hex, b64u, unb64u, canonical, proof, cleanName, pair, pairFromLink, boot, signedFetch, wsUrl, forget, deviceName,
  active: () => !!root.PROFITO_REMOTE,
  paired: () => !!creds, computer: () => (creds ? creds.computer : ""), name: () => (creds ? creds.name : ""),
  onRevoked: (f) => handlers.revoked.push(f),
};
root.PFRemote = api;
if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
