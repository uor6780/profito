// A phone simulated with Node, talking to a running daemon over its LAN address: pair with the one-time token, then use the
// signed API, check that money endpoints are refused, replays fail, revoking works, and the WebSocket needs a valid signature.
// Usage: node scripts/smoke-phone.js <phone-url-with-#p=token> <desktop-port>   (see scripts/smoke-phone.sh)
const assert = require("assert");
const mem = {}; globalThis.localStorage = { getItem: (k) => (k in mem ? mem[k] : null), setItem: (k, v) => { mem[k] = String(v); }, removeItem: (k) => { delete mem[k]; } };
const R = require("../ui/remote.js");
const [link, desktopPort] = [process.argv[2], process.argv[3] || "8787"];
const j = async (r) => { try { return await r.json(); } catch { return {}; } };
const desktop = (m, p, b) => fetch(`http://127.0.0.1:${desktopPort}${p}`, { method: m, headers: { "X-Profito": "1", "Content-Type": "application/json" }, body: b ? JSON.stringify(b) : undefined }).then(j);
(async () => {
  const u = new URL(link), origin = u.origin;
  console.log("phone -> ", origin, "(LAN address, token only in the fragment)");
  // 1. nothing works without pairing
  let r = await fetch(origin + "/api/state"); assert.strictEqual(r.status, 401, "unsigned /api/state must be refused");
  r = await fetch(origin + "/api/withdraw/confirm", { method: "POST", headers: { "X-Profito": "1" } }); assert.strictEqual(r.status, 401, "X-Profito alone is worth nothing on the LAN");
  // 2. a wrong token does not pair
  const bad = await R.pairFromLink(origin + "/#p=" + R.b64u(new Uint8Array(16))); assert.strictEqual(bad.ok, false); console.log("wrong token refused:", bad.error);
  // 3. the real token
  const p = await R.pairFromLink(link); assert.ok(p.ok, JSON.stringify(p)); console.log("paired with:", p.computer);
  const again = await R.pairFromLink(link); assert.strictEqual(again.ok, false, "the token is single use"); console.log("second use refused:", again.error);
  // 4. signed API
  r = await R.signedFetch("GET", "/api/state"); assert.strictEqual(r.status, 200); const st = await j(r); assert.ok(st.status && st.meta, "state"); console.log("state ok, mode =", st.meta.mode, "cash =", Math.round(st.status.cash));
  r = await R.signedFetch("POST", "/api/pause"); assert.strictEqual(r.status, 200);
  r = await R.signedFetch("POST", "/api/resume"); assert.strictEqual(r.status, 200);
  r = await R.signedFetch("POST", "/api/risk", { level: "suave" }); assert.strictEqual(r.status, 200);
  r = await R.signedFetch("POST", "/api/risk", { level: "medio" }); assert.strictEqual(r.status, 200);
  console.log("pause / resume / risk ok");
  // 5. sensitive things are blocked even with a valid signature
  for (const [m, path, body] of [["POST", "/api/mode", { mode: "live" }], ["POST", "/api/wallet/reveal", {}], ["POST", "/api/withdraw/prepare", {}], ["GET", "/api/wallet"], ["POST", "/api/remote/pair"]]) {
    r = await R.signedFetch(m, path, body); const d = await j(r); assert.strictEqual(r.status, 403, path); assert.strictEqual(d.code, "desktop_only", path);
  }
  console.log("withdraw / live mode / phrase / wallet: blocked (403 desktop_only)");
  // 6. replay and tampering, with raw requests built from the phone's stored credentials
  const c = JSON.parse(mem["profito.remote"]), K = R.unb64u(c.k), ts = Date.now(), nonce = R.hex(crypto.getRandomValues(new Uint8Array(12)));
  const raw = (path, body, n = nonce, t = ts) => fetch(origin + path, { method: "POST", headers: { "Content-Type": "application/json", "X-P-Device": c.id, "X-P-Ts": String(t), "X-P-Nonce": n, "X-P-Sig": R.b64u(R.proof(K, R.canonical("POST", "/api/risk", t, n, JSON.stringify({ level: "suave" })))) }, body });
  assert.strictEqual((await raw("/api/risk", JSON.stringify({ level: "suave" }))).status, 200);
  assert.strictEqual((await raw("/api/risk", JSON.stringify({ level: "suave" }))).status, 401, "the same signed request twice = replay");
  assert.strictEqual((await raw("/api/risk", JSON.stringify({ level: "fuerte" }), R.hex(crypto.getRandomValues(new Uint8Array(12))))).status, 401, "body changed after signing");
  assert.strictEqual((await raw("/api/risk", JSON.stringify({ level: "suave" }), R.hex(crypto.getRandomValues(new Uint8Array(12))), ts - 5 * 60 * 1000)).status, 401, "5 minutes old");
  console.log("replay, tampered body and stale timestamp refused");
  // 7. a clock 5 minutes off is corrected by the server time header
  const skewed = await fetch(origin + "/r/ping"); const srv = +skewed.headers.get("x-p-time"); assert.ok(Math.abs(srv - Date.now()) < 5000, "x-p-time");
  // 8. WebSocket: unsigned refused, signed gets the snapshot
  const unsigned = await new Promise((res) => { const w = new WebSocket(origin.replace("http", "ws") + "/ws"); w.onopen = () => res("open"); w.onerror = () => res("refused"); w.onclose = () => res("refused"); });
  assert.strictEqual(unsigned, "refused", "unsigned websocket"); 
  const first = await new Promise((res, rej) => { const w = new WebSocket(R.wsUrl()); w.onmessage = (e) => { res(JSON.parse(e.data)); w.close(); }; w.onerror = () => rej(new Error("ws error")); setTimeout(() => rej(new Error("ws timeout")), 5000); });
  assert.strictEqual(first.t, "snapshot"); console.log("websocket: unsigned refused, signed gets the snapshot");
  // 9. the desktop lists the phone and revokes it; the phone is out at once
  let d = await desktop("GET", "/api/remote"); assert.strictEqual(d.devices.length, 1); console.log("desktop sees:", d.devices[0].name);
  d = await desktop("POST", "/api/remote/revoke", { id: d.devices[0].id }); assert.strictEqual(d.devices.length, 0);
  r = await R.signedFetch("GET", "/api/state"); assert.strictEqual(r.status, 401); console.log("revoked phone refused");
  console.log("SMOKE OK");
})().catch((e) => { console.error("SMOKE FAILED:", e); process.exit(1); });
