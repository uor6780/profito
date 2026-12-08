#!/usr/bin/env node
// Translation helper (no dependencies):  node scripts/i18n.mjs [--write] [--merge]
//   (no flag)  checks that every language file in ui/i18n has every text used by the UI, and that no Spanish is left in the UI code.
//   --write    regenerates ui/i18n/en.json (the complete list of English texts = the template for a new language).
//   --merge    merges ui/i18n/_parts/*.json into the language named by the part (x.es.json -> es.json).
// Adding a language: copy en.json to <code>.json (e.g. fr.json), set "_name" and translate the values. Nothing else.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const ui = path.join(root, "ui"), dir = path.join(ui, "i18n");
const args = new Set(process.argv.slice(2));
const read = (p) => fs.readFileSync(p, "utf8");

if (args.has("--merge")) {
  const parts = path.join(dir, "_parts");
  for (const f of fs.existsSync(parts) ? fs.readdirSync(parts) : []) {
    const m = /\.([a-z]{2,3})\.json$/.exec(f); if (!m) continue;
    const target = path.join(dir, m[1] + ".json");
    const cur = fs.existsSync(target) ? JSON.parse(read(target)) : {};
    Object.assign(cur, JSON.parse(read(path.join(parts, f))));
    fs.writeFileSync(target, JSON.stringify(cur, null, 2) + "\n");
    console.log("merged", f, "->", path.basename(target));
  }
}

const files = fs.readdirSync(ui).filter((f) => /\.(js|html)$/.test(f) && f !== "i18n.js" && f !== "sw.js");
const keys = new Map();   // key -> first file
const lit = /\btrs?\(\s*("(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`(?:[^`\\$]|\\.)*`)/g;
for (const f of files) {
  const src = read(path.join(ui, f));
  for (const m of src.matchAll(lit)) {
    let s = m[1]; const q = s[0]; s = s.slice(1, -1);
    s = q === '"' ? JSON.parse('"' + s + '"') : s.replace(/\\(.)/g, (_, c) => ({ n: "\n", t: "\t" }[c] || c));
    if (!keys.has(s)) keys.set(s, f);
  }
  if (f.endsWith(".html")) {
    for (const m of src.matchAll(/<[^>]*\bdata-i18n(?:="[^"]*")?[^>]*>([^<]*)</g)) { const k = m[1].trim(); if (k && !keys.has(k)) keys.set(k, f); }
    for (const m of src.matchAll(/<[^>]*\bdata-i18n-attr="([^"]*)"[^>]*>/g)) for (const a of m[1].split(",")) { const v = new RegExp("\\b" + a.trim() + '="([^"]*)"').exec(m[0]); if (v && !keys.has(v[1])) keys.set(v[1], f); }
  }
}

const langs = fs.readdirSync(dir).filter((f) => /^[a-z]{2,3}(-[A-Za-z0-9]+)?\.json$/.test(f));
const dicts = Object.fromEntries(langs.map((f) => [f.replace(".json", ""), JSON.parse(read(path.join(dir, f)))]));
let bad = 0;

if (args.has("--missing")) {   // prints the texts a language still lacks, as JSON { "English": "" }: fill in the values and merge them
  const code = process.argv.slice(2).find((a) => /^[a-z]{2,3}$/.test(a)) || "es";
  const d = dicts[code] || {}; const out = {};
  for (const k of keys.keys()) if (!(k in d)) out[k] = "";
  console.log(JSON.stringify(out, null, 2)); process.exit(0);
}

if (args.has("--write")) {
  // en.json = every English text of the UI + every text the daemon sends (they are the keys of the other languages)
  const all = new Set(keys.keys());
  for (const [c, d] of Object.entries(dicts)) if (c !== "en") for (const k of Object.keys(d)) if (!k.startsWith("_")) all.add(k);
  const out = { _name: "English" };
  for (const k of [...all].sort((a, b) => a.localeCompare(b))) out[k] = k;
  fs.writeFileSync(path.join(dir, "en.json"), JSON.stringify(out, null, 2) + "\n");
  console.log("en.json:", all.size, "texts");
}

for (const [c, d] of Object.entries(dicts)) {
  if (c === "en") continue;
  if (!d._name) { console.log(`${c}.json: missing "_name"`); bad++; }
  const miss = [...keys.keys()].filter((k) => !(k in d));
  if (miss.length) { bad += miss.length; console.log(`${c}.json: ${miss.length} missing\n  ` + miss.slice(0, 40).map((k) => JSON.stringify(k) + "  (" + keys.get(k) + ")").join("\n  ")); }
  for (const [k, v] of Object.entries(d)) {   // placeholders must survive translation
    if (k.startsWith("_")) continue;
    const a = (k.match(/\{\w+\}/g) || []).sort().join(), b = (String(v).match(/\{\w+\}/g) || []).sort().join();
    if (a !== b) { bad++; console.log(`${c}.json: placeholders differ: ${JSON.stringify(k)}`); }
  }
}

// no Spanish left in the UI code (it belongs in es.json)
const es = /[\u00e1\u00e9\u00ed\u00f3\u00fa\u00f1\u00bf\u00a1]|\b(el|la|los|las|tu|tus|de|del|para|con|una?|que|por|hacer|vender|comprar|dinero|monedas|agentes|cuenta|retirar|cerrar|guardar|ayuda|ordenador|conectar|ahora|hoy|hace)\b(?=\s+[a-z\u00e1\u00e9\u00ed\u00f3\u00fa\u00f1]{3,})/i;
const skip = /^\s*(\/\/|\/\*|\*)/;
for (const f of files) {
  read(path.join(ui, f)).split("\n").forEach((line, i) => {
    if (skip.test(line)) return;
    const strs = line.match(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`(?:[^`\\]|\\.)*`|>[^<>{}]+</g) || [];
    for (const s of strs) if (/[\u00e1\u00e9\u00ed\u00f3\u00fa\u00f1\u00bf\u00a1]/.test(s) || (/\s/.test(s) && /\b(el|la|los|las|tu|tus|del|para|una|que|dinero|monedas|agentes|retirar|ayuda|ordenador|conectar|hoy|hace|sin)\b/i.test(s))) { console.log(`${f}:${i + 1}: Spanish? ${s.slice(0, 80)}`); bad++; break; }
  });
}
console.log(bad ? `\n${bad} problem(s)` : `ok: ${keys.size} texts, languages: ${Object.keys(dicts).join(", ")}`);
process.exit(bad ? 1 : 0);
