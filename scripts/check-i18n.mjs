#!/usr/bin/env node
// Verifica la localizzazione: ogni chiave usata nel codice esiste in locales/en.json, nessuna
// chiave è inutilizzata, e locales/template.json è identico a en.json (template per i traduttori).
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const en = JSON.parse(readFileSync(join(root, "locales/en.json"), "utf8"));
const template = readFileSync(join(root, "locales/template.json"), "utf8");

const flat = (o, p = "") => Object.entries(o).flatMap(([k, v]) => (typeof v === "object" ? flat(v, `${p}${k}.`) : [`${p}${k}`]));
const defined = new Set(flat(en));

const files = [];
(function walk(d) { for (const f of readdirSync(d)) { const p = join(d, f); statSync(p).isDirectory() ? walk(p) : /\.ts$/.test(p) && !/\.test\.ts$/.test(p) && files.push(p); } })(join(root, "src"));

const used = new Set();
const usedLiteral = new Set();
const dynamicPrefixes = new Set();
for (const f of files) {
  const src = readFileSync(f, "utf8");
  for (const m of src.matchAll(/\bt\(\s*["'`]([\w.]+)["'`]/g)) used.add(m[1]);
  for (const m of src.matchAll(/\b(?:t|say)\(\s*`([\w.]+\.)\$\{/g)) dynamicPrefixes.add(m[1]); // t(`play.preset.${x}`)
  for (const m of src.matchAll(/`(campaigns\.)\$\{/g)) dynamicPrefixes.add(m[1]); // campaign texts built by ck()
  for (const m of src.matchAll(/data-i18n="([\w.]+)"/g)) used.add(m[1]);
  // una chiave passata come stringa a un helper (field("settings.x", ...)) conta come usata
  for (const k of defined) if (src.includes(`"${k}"`) || src.includes(`'${k}'`) || src.includes(`\`${k}\``)) usedLiteral.add(k);
}

let bad = 0;
for (const k of used) if (!defined.has(k)) { console.error(`missing in en.json: ${k}`); bad++; }
// `meta.name` è il nome della lingua mostrato nel selettore (letto dal codice Rust/TS dei file lingua)
for (const k of defined) if (k !== "meta.name" && !used.has(k) && !usedLiteral.has(k) && ![...dynamicPrefixes].some((p) => k.startsWith(p))) { console.error(`unused key: ${k}`); bad++; }
if (template !== readFileSync(join(root, "locales/en.json"), "utf8")) { console.error("locales/template.json differs from en.json (run: cp locales/en.json locales/template.json)"); bad++; }
// Ogni lingua inclusa (locales/XX.json) deve avere esattamente le chiavi di en.json e gli stessi segnaposto.
const ph = (str) => [...String(str).matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(",");
const enFlat = Object.fromEntries(flat(en).map((k) => [k, k.split(".").reduce((o, p) => o[p], en)]));
for (const f of readdirSync(join(root, "locales")).filter((n) => /^[A-Z]{2}(-[A-Z]{2})?\.json$/.test(n))) {
  const d = JSON.parse(readFileSync(join(root, "locales", f), "utf8"));
  const lf = Object.fromEntries(flat(d).map((k) => [k, k.split(".").reduce((o, p) => o[p], d)]));
  let n = 0;
  for (const k of Object.keys(enFlat)) {
    if (!(k in lf) || !String(lf[k]).trim()) { console.error(`${f}: missing ${k}`); n++; }
    else if (ph(lf[k]) !== ph(enFlat[k])) { console.error(`${f}: placeholders differ in ${k}: ${enFlat[k]} -> ${lf[k]}`); n++; }
  }
  for (const k of Object.keys(lf)) if (!(k in enFlat)) { console.error(`${f}: unknown key ${k}`); n++; }
  console.log(`${f}: ${n ? n + " problem(s)" : "complete"} (${d.meta?.name ?? "?"})`);
  bad += n;
}
console.log(`${defined.size} keys, ${used.size} used statically, ${dynamicPrefixes.size} dynamic prefixes; ${bad} problem(s)`);
process.exit(bad ? 1 : 0);
