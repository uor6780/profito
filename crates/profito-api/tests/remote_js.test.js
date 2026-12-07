// Cross-checks ui/remote.js (the phone) against Node's crypto and the shared vectors the Rust tests also assert.
// Run: node crates/profito-api/tests/remote_js.test.js   (add --write to regenerate the vectors; the Rust test then must agree)
const assert = require("assert"), crypto = require("crypto"), fs = require("fs"), path = require("path");
const R = require("../../../ui/remote.js");
const T = (s) => new TextEncoder().encode(s);
for (const n of [0, 1, 55, 56, 63, 64, 65, 119, 1000]) {
  const m = crypto.randomBytes(n);
  assert.strictEqual(R.hex(R.sha256(m)), crypto.createHash("sha256").update(m).digest("hex"), "sha256 len " + n);
}
for (const kl of [1, 32, 64, 100]) {
  const k = crypto.randomBytes(kl), m = crypto.randomBytes(77);
  assert.strictEqual(R.hex(R.hmac(k, m)), crypto.createHmac("sha256", k).update(m).digest("hex"), "hmac key " + kl);
}
const K = Uint8Array.from({ length: 32 }, (_, i) => i);
const msg = R.canonical("POST", "/api/risk", 1700000000000, "abcdef0123456789", '{"level":"suave"}');
const token = Uint8Array.from({ length: 16 }, (_, i) => 100 + i);
const v = {
  k_b64: R.b64u(K), sk_b64: R.b64u(R.sha256(K)), canonical: msg, proof_b64: R.b64u(R.proof(K, msg)),
  token_b64: R.b64u(token), name: "iPhone", pair_mac_b64: R.b64u(R.hmac(token, T(`pair1\niPhone\n${R.b64u(R.sha256(K))}`))),
  reply_mac_b64: R.b64u(R.hmac(token, T("ok1\n0011223344556677\nMacBook de casa"))),
};
const file = path.join(__dirname, "remote-vectors.json");
if (process.argv.includes("--write")) fs.writeFileSync(file, JSON.stringify(v, null, 2) + "\n");
assert.deepStrictEqual(JSON.parse(fs.readFileSync(file, "utf8")), v, "vectors differ from remote-vectors.json");
assert.strictEqual(R.cleanName("  <b>Pa'o\u0007lo</b>  "), "bPaolo/b");
console.log("remote.js: ok");
