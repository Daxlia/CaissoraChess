import { api, type DnaProfile, type DnaScores } from "../api";
import { h } from "../dom";
import { t } from "../i18n";

const DIMS = ["aggression", "tactics", "defence", "strategy", "endgames"] as const;
type Dim = (typeof DIMS)[number];
const SIZE = 280, C = SIZE / 2, R = 100;

const pt = (i: number, v: number): [number, number] => {
  const a = -Math.PI / 2 + (i * 2 * Math.PI) / DIMS.length;
  return [C + Math.cos(a) * R * (v / 100), C + Math.sin(a) * R * (v / 100)];
};

function radar(s: DnaScores): SVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", `-34 0 ${SIZE + 68} ${SIZE}`); svg.setAttribute("class", "dna-radar"); svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", DIMS.map((d) => `${t(`dna.dim.${d}`)}: ${s[d] === null ? t("dna.noData") : Math.round(s[d]!)}`).join(", "));
  const add = (tag: string, attrs: Record<string, string>, text?: string) => { const e = document.createElementNS(ns, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); if (text) e.textContent = text; svg.append(e); return e; };
  for (const ring of [25, 50, 75, 100]) add("polygon", { points: DIMS.map((_, i) => pt(i, ring).join(",")).join(" "), fill: "none", stroke: "currentColor", "stroke-opacity": "0.18" });
  DIMS.forEach((d, i) => {
    const [x, y] = pt(i, 100); add("line", { x1: String(C), y1: String(C), x2: String(x), y2: String(y), stroke: "currentColor", "stroke-opacity": "0.18" });
    const [lx, ly] = pt(i, 122); add("text", { x: String(lx), y: String(ly), "text-anchor": "middle", "dominant-baseline": "middle", "font-size": "12", fill: "currentColor" }, t(`dna.dim.${d}`));
  });
  // Dimensioni senza dati: nessun valore inventato, il vertice resta al centro e il poligono è tratteggiato.
  add("polygon", { points: DIMS.map((d, i) => pt(i, s[d] ?? 0).join(",")).join(" "), fill: "var(--accent)", "fill-opacity": "0.28", stroke: "var(--accent)", "stroke-width": "2", "stroke-linejoin": "round" });
  DIMS.forEach((d, i) => { if (s[d] !== null) { const [x, y] = pt(i, s[d]!); add("circle", { cx: String(x), cy: String(y), r: "3.5", fill: "var(--accent)" }); } });
  return svg;
}

function evolution(p: DnaProfile): HTMLElement {
  const box = h("div", { class: "card col" }, h("h3", {}, t("dna.evolution.title")));
  if (p.evolution.length < 2) { box.append(h("p", { class: "dim" }, t("dna.evolution.need"))); return box; }
  const ns = "http://www.w3.org/2000/svg"; const W = 520, H = 160, pad = 8;
  const svg = document.createElementNS(ns, "svg"); svg.setAttribute("viewBox", `0 0 ${W} ${H}`); svg.setAttribute("preserveAspectRatio", "none"); svg.setAttribute("class", "dna-evo"); svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", t("dna.evolution.title"));
  const x = (i: number) => pad + (i * (W - 2 * pad)) / (p.evolution.length - 1);
  const y = (v: number) => H - pad - (v / 100) * (H - 2 * pad);
  const lines: { d: Dim; dash: string }[] = [{ d: "aggression", dash: "" }, { d: "strategy", dash: "6 4" }, { d: "defence", dash: "2 4" }, { d: "endgames", dash: "10 3 2 3" }];
  const legend = h("div", { class: "row" });
  for (const { d, dash } of lines) {
    const pts = p.evolution.map((w, i) => (w.scores[d] === null ? null : `${x(i)},${y(w.scores[d]!)}`)).filter(Boolean);
    if (pts.length < 2) continue;
    const pl = document.createElementNS(ns, "polyline");
    pl.setAttribute("points", pts.join(" ")); pl.setAttribute("fill", "none"); pl.setAttribute("stroke", "var(--accent)"); pl.setAttribute("stroke-width", "2"); pl.setAttribute("vector-effect", "non-scaling-stroke"); pl.setAttribute("stroke-opacity", d === "aggression" ? "1" : "0.6");
    if (dash) pl.setAttribute("stroke-dasharray", dash);
    svg.append(pl);
    legend.append(h("span", { class: "dim" }, `${dash ? "┄" : "━"} ${t(`dna.dim.${d}`)}`));
  }
  box.append(svg, legend, h("p", { class: "dim" }, t("dna.evolution.hint", { n: p.evolution[0]!.games })));
  return box;
}

export async function dnaTab(root: HTMLElement): Promise<void> {
  const p = await api.dnaProfile();
  if (p.games === 0) { root.append(h("div", { class: "card col" }, h("div", { class: "empty" }, t("dna.empty")))); return; }
  const detail = h("div", { class: "col" });
  detail.append(h("p", {}, t(`dna.label.${p.label}`)), h("p", { class: "dim" }, t("dna.record", { w: p.wins, d: p.draws, l: p.losses, n: p.games, plies: Math.round(p.avg_plies / 2) })));
  for (const d of DIMS) {
    const v = p.scores[d];
    detail.append(h("div", { class: "row between" }, h("span", {}, t(`dna.dim.${d}`)), h("span", { class: v === null ? "dim" : "" }, v === null ? t("dna.needMore", { n: p.samples[d] ?? 0 }) : `${Math.round(v)} / 100`)));
  }
  const habits = h("div", { class: "col" }, h("h3", {}, t("dna.habits.title")));
  if (p.first_move_white) habits.append(h("p", {}, t("dna.habits.first", { mv: p.first_move_white.mv, n: p.first_move_white.count, of: p.first_move_white.of })));
  if (p.reply_to_e4) habits.append(h("p", {}, t("dna.habits.e4", { mv: p.reply_to_e4.mv, n: p.reply_to_e4.count, of: p.reply_to_e4.of })));
  habits.append(h("p", {}, t("dna.habits.early", { n: p.early_losses })));
  root.append(
    h("div", { class: "card dna-top" }, h("div", {}, radar(p.scores)), h("div", { class: "col" }, h("h3", {}, t("dna.title")), detail)),
    evolution(p), h("div", { class: "card col" }, habits, h("p", { class: "dim" }, t("dna.method"))));
}
