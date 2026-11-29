// Studio di una partita: ripetizione, analisi del motore, momenti decisivi, esercizi dagli errori,
// "E se…" (cambia una mossa e continua contro il motore) e "Gioca da qui" come Bianco o Nero.
import { api, errText, type AnalysisReport, type BoardAfter, type EngineInfo, type MoveReport } from "../api";
import { Board } from "../board/Board";
import { bindAppearance, turnOf } from "../board/appearance";
import { clear, h, toast } from "../dom";
import { ICONS } from "../icons";
import { t } from "../i18n";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const SYMBOL: Record<string, string> = { best: "", good: "", inaccuracy: "?!", mistake: "?", blunder: "??" };
const pawns = (cp: number, mate: number | null): string => (mate !== null ? `M${Math.abs(mate)}` : `${cp >= 0 ? "+" : "−"}${(Math.abs(cp) / 100).toFixed(1)}`);

export interface StudyInput { moves: string[]; flipped?: boolean; header: Node }
export interface Study { el: HTMLElement; destroy: () => void }

interface Line { fens: string[]; sans: string[]; checks: (string | null)[]; moves: string[] }

export async function createStudy(input: StudyInput): Promise<Study> {
  const main: Line = { fens: [START], sans: [], checks: [null], moves: [] };
  let line: Line = main;
  let branchAt: number | null = null;       // indice da cui la linea corrente diverge dalla partita
  let i = 0;                                // posizione nella linea corrente
  let report: AnalysisReport | null = null;
  let engineOn = true; let level: number | null = null; let busy = false; let over: string | null = null;
  let exercise: { ply: number; best: string } | null = null;
  let info: EngineInfo | null = null; let alive = true;

  const host = h("div", { class: "board-host" });
  const status = h("p", { class: "puzzle-status", role: "status", "aria-live": "polite" });
  const board = new Board(host, { legalMoves: () => api.legalMoves(line.fens[i]!), onMove: (uci) => void userMove(uci), askPromotion: async () => "q" });
  board.setFlipped(!!input.flipped);
  const unbind = bindAppearance(board);

  // ---------------------------------------------------------------- linea
  const extend = async (l: Line, uci: string): Promise<BoardAfter> => {
    const r = await api.play(l.fens[l.fens.length - 1]!, uci);
    l.moves.push(uci); l.fens.push(r.fen); l.sans.push(r.san); l.checks.push(r.check_square);
    return r;
  };
  try { for (const m of input.moves) await extend(main, m); } catch (e) { status.textContent = errText(e); }

  const truncate = (l: Line, n: number) => { l.moves.length = n; l.fens.length = n + 1; l.sans.length = n; l.checks.length = n + 1; };
  const cloneLine = (l: Line, n: number): Line => ({ fens: l.fens.slice(0, n + 1), sans: l.sans.slice(0, n), checks: l.checks.slice(0, n + 1), moves: l.moves.slice(0, n) });

  const show = (n: number, animate = false) => {
    const prev = i; i = Math.max(0, Math.min(line.fens.length - 1, n));
    const fen = line.fens[i]!;
    const apply = () => { board.setLastMove(i > 0 ? line.moves[i - 1]! : null); board.setCheck(line.checks[i] ?? null); void board.reloadLegal(); };
    board.setHint(null);
    if (animate && i === prev + 1) void board.animateMove(line.moves[i - 1]!, fen, turnOf(fen)).then(apply); else { board.setPosition(fen, turnOf(fen)); apply(); }
    board.setInteractive(!busy && !over);
    drawList(); drawNav();
  };

  // ---------------------------------------------------------------- motore
  const ensureEngine = async () => {
    if (!info) info = await api.engineStart();
    await api.engineSetStrength(level);
  };
  const engineReply = async () => {
    if (!engineOn || over || !alive) return;
    busy = true; board.setInteractive(false); status.textContent = t("study.thinking");
    try {
      await ensureEngine();
      const fen = line.fens[line.fens.length - 1]!;
      const r = await api.engineGo(fen, [], 700);
      if (!alive || !r.best) return;
      const my = line; const after = await extend(my, r.best);
      if (my !== line) return;
      i = line.fens.length - 1; board.setLastMove(r.best); await board.animateMove(r.best, after.fen, turnOf(after.fen)); board.setCheck(after.check_square);
      await finishCheck(after);
    } catch (e) { status.textContent = errText(e); }
    finally { busy = false; if (alive) { board.setInteractive(!over); void board.reloadLegal(); drawList(); drawNav(); } }
  };
  const finishCheck = async (after: BoardAfter) => {
    over = after.status === "ongoing" ? null : after.status === "checkmate" ? t(after.winner === "white" ? "study.mateWhite" : "study.mateBlack") : t("study.drawn");
    status.textContent = over ?? (branchAt !== null ? t("study.yourMove") : "");
  };

  // ---------------------------------------------------------------- mosse dell'utente
  const userMove = async (uci: string) => {
    if (busy || over) return;
    if (exercise) return void tryExercise(uci);
    try {
      if (line.moves[i] === uci) { show(i + 1, true); return; }                // è la mossa della linea: si avanza
      if (branchAt === null || i < branchAt) branchAt = i;
      if (line === main) line = cloneLine(main, i); else truncate(line, i);
      const after = await extend(line, uci);
      i = line.fens.length - 1;
      board.setLastMove(uci); await board.animateMove(uci, after.fen, turnOf(after.fen)); board.setCheck(after.check_square);
      comparison.textContent = ""; await finishCheck(after); drawList(); drawNav();
      if (!over) await engineReply();
    } catch (e) { toast(errText(e), "error"); show(i); }
  };

  // ---------------------------------------------------------------- esercizi dagli errori
  const startExercise = (m: MoveReport) => {
    backToGame(false); exercise = { ply: m.ply, best: m.best_uci ?? "" }; show(m.ply);
    status.textContent = t("study.exercise", { side: t(m.white ? "study.white" : "study.black") });
  };
  const tryExercise = async (uci: string) => {
    if (!exercise) return;
    if (uci === exercise.best) {
      const ex = exercise; exercise = null; status.textContent = t("study.exerciseOk"); board.setInteractive(false);
      try { const after = await api.play(line.fens[ex.ply]!, uci); board.setLastMove(uci); await board.animateMove(uci, after.fen, turnOf(after.fen)); board.setCheck(after.check_square); } catch (e) { status.textContent = errText(e); }
    } else { status.textContent = t("study.exerciseNo"); show(exercise.ply); }
  };

  // ---------------------------------------------------------------- confronto "E se…"
  const comparison = h("p", { class: "study-compare" });
  const compare = async () => {
    if (branchAt === null) return;
    comparison.textContent = t("study.thinking");
    try {
      await ensureEngine();
      const n = Math.min(line.fens.length, main.fens.length) - 1;
      if (n <= branchAt) { comparison.textContent = t("study.compareNone"); return; }
      const [a, b] = await Promise.all([api.engineEval(main.fens[n]!, 500), api.engineEval(line.fens[n]!, 500)]);
      const mover = main.fens[branchAt]!.split(" ")[1] === "w" ? 1 : -1;
      const diff = (b.cp - a.cp) * mover;
      comparison.textContent = t(diff > 50 ? "study.compareBetter" : diff < -50 ? "study.compareWorse" : "study.compareEqual", { move: Math.ceil(n / 2), orig: pawns(a.cp, a.mate), mine: pawns(b.cp, b.mate) });
    } catch (e) { comparison.textContent = errText(e); }
  };

  const backToGame = (redraw = true) => {
    const at = branchAt ?? i; line = main; branchAt = null; over = null; exercise = null; comparison.textContent = ""; status.textContent = "";
    if (redraw) show(Math.min(at, main.moves.length));
  };

  const playFrom = async (white: boolean) => {
    backToGame(false); branchAt = i; line = cloneLine(main, i); over = null; engineOn = true; engineChk.checked = true;
    board.setFlipped(!white);
    const turnWhite = line.fens[i]!.split(" ")[1] === "w";
    status.textContent = t("study.yourMove"); show(i); drawNav();
    if (turnWhite !== white) await engineReply();
  };

  // ---------------------------------------------------------------- analisi
  const reportBox = h("div", { class: "col" });
  const analyse = async (ms: number) => {
    if (!main.moves.length) return;
    reportBox.replaceChildren(h("p", { class: "dim" }, t("study.analysing")), h("div", { class: "progress" }, h("i", { style: "width:0%" })));
    const bar = reportBox.querySelector<HTMLElement>(".progress i")!;
    const un = await api.onAnalysisProgress((p) => { bar.style.width = `${(p.done / p.total) * 100}%`; });
    try { await ensureEngine(); report = await api.analysisRun(null, main.moves, ms); drawReport(); drawList(); }
    catch (e) { reportBox.replaceChildren(h("p", { class: "dim" }, errText(e))); } finally { un(); }
  };

  const comment = (m: MoveReport): string => {
    const prev = report!.curve[m.ply] ?? 0; const delta = Math.abs(((report!.curve[m.ply + 1] ?? 0) - prev) / 100);
    const p = { side: t(m.white ? "study.white" : "study.black"), san: m.san, pawns: delta.toFixed(1), best: m.best_san ?? "—", mate: Math.abs(m.mate_after ?? 0) };
    if (m.mate_after !== null) return t((m.mate_after > 0) === m.white ? "study.comment.mateAhead" : "study.comment.allowsMate", p);
    return t(`study.comment.${m.class}`, p);
  };

  const drawReport = () => {
    if (!report) return;
    const r = report;
    const W = 300, H = 70;
    const x = (k: number) => (r.curve.length > 1 ? (k / (r.curve.length - 1)) * W : 0);
    const y = (cp: number) => H / 2 - (cp / 1000) * (H / 2 - 3);
    const pts = r.curve.map((c, k) => `${x(k).toFixed(1)},${y(c).toFixed(1)}`).join(" ");
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", `0 0 ${W} ${H}`); svg.setAttribute("class", "eval-graph"); svg.setAttribute("role", "img"); svg.setAttribute("aria-label", t("study.graph"));
    const mk = (tag: string, a: Record<string, string>) => { const e = document.createElementNS("http://www.w3.org/2000/svg", tag); for (const [k, v] of Object.entries(a)) e.setAttribute(k, v); return e; };
    svg.append(mk("line", { x1: "0", x2: String(W), y1: String(H / 2), y2: String(H / 2), class: "eg-mid" }),
      mk("polygon", { points: `0,${H / 2} ${pts} ${W},${H / 2}`, class: "eg-fill" }), mk("polyline", { points: pts, class: "eg-line", fill: "none" }));
    for (const d of r.decisive) svg.append(mk("circle", { cx: String(x(d + 1)), cy: String(y(r.curve[d + 1] ?? 0)), r: "3.2", class: "eg-dot" }));
    svg.addEventListener("click", (e) => { const rect = svg.getBoundingClientRect(); backToGame(false); show(Math.round(((e.clientX - rect.left) / rect.width) * (r.curve.length - 1))); });
    const cnt = (c: number[]) => `${c[4]} ?? · ${c[3]} ? · ${c[2]} ?!`;
    const moments = r.decisive.map((d) => r.moves[d]!).map((m) => h("div", { class: `moment ${m.class}` },
      h("div", { class: "row spread" }, h("strong", {}, `${Math.floor(m.ply / 2) + 1}${m.white ? "." : "…"} ${m.san}${SYMBOL[m.class]}`), h("span", { class: "badge ghost" }, t(`study.class.${m.class}`))),
      h("p", { class: "small" }, comment(m)),
      h("div", { class: "row" }, h("button", { class: "btn small", type: "button", onClick: () => { backToGame(false); show(m.ply); if (m.best_uci) board.setHint([m.best_uci.slice(0, 2), m.best_uci.slice(2, 4)]); } }, t("study.showBest")),
        m.best_uci ? h("button", { class: "btn small primary", type: "button", onClick: () => startExercise(m) }, t("study.tryIt")) : null)));
    reportBox.replaceChildren(
      h("div", { class: "row spread" }, h("span", {}, `${t("study.white")}: ${r.accuracy_white.toFixed(0)}%`), h("span", {}, `${t("study.black")}: ${r.accuracy_black.toFixed(0)}%`)),
      h("p", { class: "dim small" }, `${t("study.accuracy")} · ${t("study.white")} ${cnt(r.counts_white)} · ${t("study.black")} ${cnt(r.counts_black)}`),
      svg, h("h3", {}, t("study.decisive")), ...(moments.length ? moments : [h("p", { class: "dim" }, t("study.noDecisive"))]));
  };

  // ---------------------------------------------------------------- interfaccia
  const list = h("div", { class: "move-list", role: "list" });
  const drawList = () => {
    clear(list);
    for (let k = 0; k < line.sans.length; k++) {
      if (k % 2 === 0) list.append(h("span", { class: "mv-no" }, `${k / 2 + 1}.`));
      const rep = line === main || (branchAt !== null && k < branchAt) ? report?.moves[k] : undefined;
      const inBranch = branchAt !== null && k >= branchAt;
      list.append(h("button", { class: `mv ${rep?.class ?? ""} ${inBranch ? "var" : ""}`, type: "button", "aria-current": String(k + 1 === i), onClick: () => { exercise = null; show(k + 1); } }, `${line.sans[k]}${rep ? SYMBOL[rep.class] : ""}`));
    }
    list.querySelector('[aria-current="true"]')?.scrollIntoView({ block: "nearest" });
  };
  const btn = (icon: string, key: string, fn: () => void) => { const b = h("button", { class: "btn icon", type: "button", "aria-label": t(key), title: t(key), onClick: fn }); b.innerHTML = icon; return b; };
  const label = h("span", { class: "dim", style: "min-width:110px;text-align:center" });
  const first = btn(ICONS.first, "replay.first", () => { exercise = null; show(0); });
  const prevB = btn(ICONS.prev, "replay.prev", () => { exercise = null; show(i - 1); });
  const nextB = btn(ICONS.next, "replay.next", () => { exercise = null; show(i + 1, true); });
  const lastB = btn(ICONS.last, "replay.last", () => { exercise = null; show(line.fens.length - 1); });
  const flip = btn(ICONS.flip, "board.flip", () => board.setFlipped(!board.isFlipped));
  const branchBar = h("div", { class: "card col study-branch", hidden: true });
  const engineChk = h("input", { type: "checkbox", checked: true, onChange: (e: Event) => { engineOn = (e.target as HTMLInputElement).checked; } });
  const levelSel = h("select", { "aria-label": t("study.level"), onChange: (e: Event) => { const v = (e.target as HTMLSelectElement).value; level = v === "max" ? null : Number(v); } });
  const drawNav = () => {
    label.textContent = i === 0 ? t("replay.start") : `${Math.ceil(i / 2)}${i % 2 ? "." : "…"} ${line.sans[i - 1] ?? ""}`;
    for (const [b, dis] of [[first, i === 0], [prevB, i === 0], [nextB, i >= line.fens.length - 1], [lastB, i >= line.fens.length - 1]] as const) b.disabled = dis;
    branchBar.hidden = branchAt === null;
    if (branchAt !== null) { clear(branchBar); branchBar.append(h("strong", {}, t("study.variation", { move: Math.floor(branchAt / 2) + 1 })), h("label", { class: "row" }, engineChk, h("span", {}, t("study.engineReplies"))), h("label", { class: "field" }, h("span", {}, t("study.level")), levelSel),
      h("div", { class: "row" }, h("button", { class: "btn small primary", type: "button", onClick: () => void compare() }, t("study.compare")), h("button", { class: "btn small", type: "button", onClick: () => backToGame() }, t("study.backToGame"))), comparison); }
  };
  void api.engineStart().then((inf) => {
    info = inf; levelSel.append(h("option", { value: "max" }, t("study.levelMax")));
    for (const e of [1200, 1600, 2000, 2400]) if (inf.elo_min !== null && inf.elo_max !== null && e >= inf.elo_min && e <= inf.elo_max) levelSel.append(h("option", { value: String(e) }, `Elo ${e}`));
  }).catch(() => { /* senza motore restano ripetizione e varianti manuali */ });

  const anaMs = h("select", { "aria-label": t("study.depth") }, h("option", { value: "100" }, t("study.fast")), h("option", { value: "300", selected: true }, t("study.normal")), h("option", { value: "1000" }, t("study.deep")));
  const keys = (e: KeyboardEvent) => { if ((e.target as HTMLElement).tagName === "SELECT") return; if (e.key === "ArrowLeft") { exercise = null; show(i - 1); } else if (e.key === "ArrowRight") { exercise = null; show(i + 1, true); } };
  const side = h("div", { class: "col study-side" }, input.header,
    h("div", { class: "card col" }, h("div", { class: "row" }, h("button", { class: "btn small", type: "button", onClick: () => void playFrom(true) }, t("study.playWhite")), h("button", { class: "btn small", type: "button", onClick: () => void playFrom(false) }, t("study.playBlack"))), h("p", { class: "dim small" }, t("study.hint"))),
    branchBar, h("div", { class: "card col" }, list),
    h("div", { class: "card col" }, h("div", { class: "row" }, h("button", { class: "btn primary", type: "button", onClick: () => void analyse(Number(anaMs.value)) }, t("study.analyse")), anaMs, h("button", { class: "btn small", type: "button", onClick: () => void api.analysisCancel() }, t("study.cancel"))), reportBox));
  const el = h("div", { class: "split study", tabindex: 0, onKeydown: keys }, h("div", { class: "col" }, host, h("div", { class: "row", style: "justify-content:center" }, first, prevB, label, nextB, lastB, flip), status), side);
  show(0); drawList();
  return { el, destroy: () => { alive = false; unbind(); board.destroy(); void api.analysisCancel().catch(() => {}); } };
}
