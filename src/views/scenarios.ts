import { api, errText, type SavedScenario, type Scenario, type ScenarioGoal } from "../api";
import { Board } from "../board/Board";
import { bindAppearance, turnOf } from "../board/appearance";
import { clear, h, toast } from "../dom";
import { t } from "../i18n";

const STYLES = ["neutral", "aggressive", "defensive", "positional", "tactical", "unpredictable"] as const;
const EMPTY_FEN = "4k3/8/8/8/8/8/8/4K3 w - - 0 1";

// ------------------------------------------------------------------ partita con obiettivo

export interface PlayOptions { chapterId?: string; onClose: () => void; onDone?: (success: boolean) => void }

const goalText = (g: ScenarioGoal): string => g.kind === "win" ? (g.within ? t("scenario.goal.winWithin", { n: g.within }) : t("scenario.goal.win")) : t("scenario.goal.survive", { n: g.moves });
const fmtClock = (s: number) => `${Math.floor(s / 60)}:${String(Math.max(0, Math.floor(s % 60))).padStart(2, "0")}`;

export function playScenario(root: HTMLElement, sc: Scenario, opts: PlayOptions): () => void {
  clear(root);
  const userWhite = sc.color === "white";
  let fen = sc.fen; const moves: string[] = []; let userMoves = 0; let over = false; let token = 0;
  let left = sc.seconds ?? 0; let timer = 0;
  const host = h("div", { class: "board-host" });
  const msg = h("p", { role: "status", "aria-live": "polite" }, t("scenario.go"));
  const clock = h("span", { class: "badge mono", hidden: sc.seconds === null }, sc.seconds === null ? "" : fmtClock(left));
  const counter = h("span", { class: "dim" });
  const oppo = h("p", { class: "dim small" });
  const again = h("button", { class: "btn primary", type: "button", hidden: true, onClick: () => { dispose(); playScenario(root, sc, opts); } }, t("scenario.retry"));
  const back = h("button", { class: "btn", type: "button", onClick: () => { dispose(); opts.onClose(); } }, t("scenario.back"));
  root.append(h("div", { class: "scenario-play" }, host, h("div", { class: "card col" },
    h("h3", {}, sc.name), h("p", {}, h("strong", {}, t("scenario.goalLabel")), " ", goalText(sc.goal)), sc.note ? h("p", { class: "dim" }, sc.note) : "",
    oppo, h("div", { class: "row between" }, counter, clock), msg, h("div", { class: "row" }, again, back))));
  const board = new Board(host, { legalMoves: () => api.legalMoves(fen), askPromotion: async () => "q", onMove: (uci) => void userMove(uci) });
  const unbind = bindAppearance(board);
  board.setFlipped(!userWhite); board.setPosition(fen, turnOf(fen));
  const dispose = () => { token++; clearInterval(timer); unbind(); board.destroy(); void api.engineStop().catch(() => {}); };
  const updateCounter = () => { counter.textContent = t("scenario.moves", { n: userMoves }); };

  async function finish(verdict: Awaited<ReturnType<typeof api.scenarioEvaluate>>): Promise<boolean> {
    if (verdict.state === "continue") return false;
    over = true; clearInterval(timer); board.setInteractive(false); again.hidden = false;
    const ok = verdict.state === "success";
    msg.textContent = ok ? t("scenario.success") : t(`scenario.fail.${verdict.reason ?? "lost"}`);
    msg.className = ok ? "ok-text" : "error-text";
    try { if (opts.chapterId) await api.scenarioRecord(opts.chapterId, ok); } catch (e) { toast(errText(e), "error"); }
    opts.onDone?.(ok);
    return true;
  }

  async function check(timedOut = false): Promise<boolean> {
    const st = await api.scenarioStatus(sc.fen, moves);
    const user = userWhite ? "white" : "black";
    const end = st === "ongoing" ? "ongoing" : st === "draw" ? "drawn" : st === user ? "won" : "lost";
    return finish(await api.scenarioEvaluate(sc.goal, end, userMoves, timedOut));
  }

  async function apply(uci: string, byUser: boolean): Promise<void> {
    const r = await api.play(fen, uci);
    await board.animateMove(uci, r.fen, turnOf(r.fen));
    board.setLastMove(uci); board.setCheck(r.check_square);
    fen = r.fen; moves.push(uci); if (byUser) userMoves++;
    updateCounter();
  }

  async function engineTurn(): Promise<void> {
    const my = ++token;
    board.setInteractive(false); msg.textContent = t("scenario.thinking");
    try {
      const r = await api.engineGo(sc.fen, moves, 500, sc.style, Date.now() % 2147483647);
      if (my !== token || over || !r.best) return;
      await apply(r.best, false);
      if (await check()) return;
      msg.textContent = t("scenario.yourTurn"); board.setInteractive(true); await board.reloadLegal();
    } catch (e) { msg.textContent = errText(e); }
  }

  async function userMove(uci: string): Promise<void> {
    if (over) return;
    board.setInteractive(false);
    try { await apply(uci, true); if (await check()) return; await engineTurn(); } catch (e) { msg.textContent = errText(e); board.setInteractive(true); }
  }

  void (async () => {
    updateCounter();
    try {
      const info = await api.engineStart();
      // La forza è limitata dal motore: si usa l'intervallo UCI_Elo letto dal motore stesso.
      const elo = sc.elo === null || info.elo_min === null ? null : Math.min(info.elo_max!, Math.max(info.elo_min, sc.elo));
      oppo.textContent = elo === null ? t("play.fullStrength") : t("play.strengthElo", { elo });
      await api.engineSetStrength(elo); await api.engineNewGame();
    } catch (e) { msg.textContent = t("scenario.engineError", { error: errText(e) }); return; }
    if (sc.seconds !== null) {
      let last = Date.now();
      timer = window.setInterval(async () => {
        const now = Date.now(); const dt = (now - last) / 1000; last = now;
        if (over || turnOf(fen) !== (userWhite ? "w" : "b")) return;
        left -= dt; clock.textContent = fmtClock(left);
        if (left <= 0) { await check(true); }
      }, 250);
    }
    if (turnOf(fen) === (userWhite ? "w" : "b")) { msg.textContent = t("scenario.yourTurn"); board.setInteractive(true); await board.reloadLegal(); } else await engineTurn();
  })();
  return dispose;
}

// ------------------------------------------------------------------ editor di posizione

const GLYPH: Record<string, string> = { K: "♚", Q: "♛", R: "♜", B: "♝", N: "♞", P: "♟", k: "♚", q: "♛", r: "♜", b: "♝", n: "♞", p: "♟" };
const glyph = (p: string) => h("span", { class: p === p.toUpperCase() ? "pw" : "pb", "aria-hidden": "true" }, GLYPH[p]!);

function gridFromFen(fen: string): string[] | null {
  const rows = fen.split(" ")[0]?.split("/");
  if (!rows || rows.length !== 8) return null;
  const out: string[] = [];
  for (const r of rows) {
    let line = "";
    for (const c of r) { if (/\d/.test(c)) line += ".".repeat(Number(c)); else if (GLYPH[c]) line += c; else return null; }
    if (line.length !== 8) return null;
    out.push(line);
  }
  return out;
}

function fenFromGrid(g: string[], turn: "w" | "b"): string {
  const board = g.map((r) => r.replace(/\.+/g, (m) => String(m.length))).join("/");
  const at = (r: number, f: number) => g[r]?.[f];
  const c = (at(7, 4) === "K" ? (at(7, 7) === "R" ? "K" : "") + (at(7, 0) === "R" ? "Q" : "") : "") + (at(0, 4) === "k" ? (at(0, 7) === "r" ? "k" : "") + (at(0, 0) === "r" ? "q" : "") : "");
  return `${board} ${turn} ${c || "-"} - 0 1`;
}

export function scenarioEditor(root: HTMLElement, initial: Scenario | null, onClose: () => void): () => void {
  clear(root);
  const sc: Scenario = initial ?? { name: "", fen: EMPTY_FEN, color: "white", elo: 1500, style: "neutral", seconds: null, goal: { kind: "win", within: null }, note: "" };
  let grid = gridFromFen(sc.fen) ?? gridFromFen(EMPTY_FEN)!;
  let turn: "w" | "b" = sc.fen.split(" ")[1] === "b" ? "b" : "w";
  let brush = "P";
  const sq = h("div", { class: "editor-board", role: "grid", "aria-label": t("scenario.editor.board") });
  const palette = h("div", { class: "palette", role: "group", "aria-label": t("scenario.editor.palette") });
  const status = h("p", { role: "status", "aria-live": "polite", class: "dim" });
  const fenInput = h("input", { type: "text", class: "mono", spellcheck: false, "aria-label": "FEN" }) as HTMLInputElement;
  const codeBox = h("textarea", { rows: 3, readOnly: true, class: "mono small", "aria-label": t("scenario.code") }) as HTMLTextAreaElement;

  const current = (): Scenario => ({ ...sc, fen: fenFromGrid(grid, turn) });
  let vt = 0;
  const validate = () => {
    clearTimeout(vt);
    vt = window.setTimeout(async () => {
      fenInput.value = current().fen;
      try { await api.scenarioValidate(current()); status.textContent = t("scenario.editor.valid"); status.className = "ok-text"; }
      catch (e) { status.textContent = errText(e); status.className = "error-text"; }
    }, 200);
  };
  const drawBoard = () => {
    clear(sq);
    for (let r = 0; r < 8; r++) for (let f = 0; f < 8; f++) {
      const p = grid[r]![f]!;
      const b = h("button", { type: "button", class: `ed-sq ${(r + f) % 2 ? "dark" : "light"}`, "aria-label": `${"abcdefgh"[f]}${8 - r}${p === "." ? "" : ` ${p}`}`,
        onClick: () => { const row = grid[r]!.split(""); row[f] = brush === "." || row[f] === brush ? "." : brush; grid[r] = row.join(""); drawBoard(); validate(); } }, p === "." ? h("span", { "aria-hidden": "true" }) : glyph(p));
      sq.append(b);
    }
  };
  const drawPalette = () => {
    clear(palette);
    for (const p of ["K", "Q", "R", "B", "N", "P", "k", "q", "r", "b", "n", "p", "."]) palette.append(h("button", { type: "button", class: `btn small${brush === p ? " primary" : ""}`, "aria-pressed": String(brush === p), "aria-label": p === "." ? t("scenario.editor.erase") : p, onClick: () => { brush = p; drawPalette(); } }, p === "." ? "✕" : glyph(p)));
  };
  fenInput.onchange = () => { const g = gridFromFen(fenInput.value.trim()); if (!g) { status.textContent = t("scenario.editor.badFen"); status.className = "error-text"; return; } grid = g; turn = fenInput.value.split(" ")[1] === "b" ? "b" : "w"; turnSel.value = turn; drawBoard(); validate(); };

  const name = h("input", { type: "text", maxLength: 80, value: sc.name, onInput: (e: Event) => { sc.name = (e.target as HTMLInputElement).value; validate(); } }) as HTMLInputElement;
  const turnSel = h("select", { onChange: (e: Event) => { turn = (e.target as HTMLSelectElement).value as "w" | "b"; validate(); } }, h("option", { value: "w" }, t("scenario.editor.whiteToMove")), h("option", { value: "b" }, t("scenario.editor.blackToMove"))) as HTMLSelectElement; turnSel.value = turn;
  const color = h("select", { onChange: (e: Event) => { sc.color = (e.target as HTMLSelectElement).value as "white" | "black"; } }, h("option", { value: "white" }, t("play.white")), h("option", { value: "black" }, t("play.black"))) as HTMLSelectElement; color.value = sc.color;
  const full = h("input", { type: "checkbox", checked: sc.elo === null, onChange: () => { sc.elo = (full as HTMLInputElement).checked ? null : Number(elo.value); elo.disabled = (full as HTMLInputElement).checked; validate(); } }) as HTMLInputElement;
  const elo = h("input", { type: "number", min: 500, max: 3600, step: 50, value: sc.elo ?? 1500, disabled: sc.elo === null, onChange: () => { sc.elo = Number(elo.value); validate(); } }) as HTMLInputElement;
  const style = h("select", { onChange: (e: Event) => { sc.style = (e.target as HTMLSelectElement).value; } }, ...STYLES.map((s) => h("option", { value: s }, t(`play.personality.${s}`)))) as HTMLSelectElement; style.value = sc.style;
  const time = h("select", { onChange: (e: Event) => { const v = (e.target as HTMLSelectElement).value; sc.seconds = v ? Number(v) : null; validate(); } }, h("option", { value: "" }, t("scenario.editor.noClock")), ...[60, 180, 300, 600].map((s) => h("option", { value: String(s) }, t("scenario.editor.minutes", { n: s / 60 })))) as HTMLSelectElement; time.value = sc.seconds === null ? "" : String(sc.seconds);
  const goalN = h("input", { type: "number", min: 1, max: 200, value: sc.goal.kind === "win" ? (sc.goal.within ?? 10) : sc.goal.moves, onChange: () => setGoal() }) as HTMLInputElement;
  const goalKind = h("select", { onChange: () => setGoal() }, h("option", { value: "win" }, t("scenario.goal.kindWin")), h("option", { value: "winWithin" }, t("scenario.goal.kindWinWithin")), h("option", { value: "survive" }, t("scenario.goal.kindSurvive"))) as HTMLSelectElement;
  goalKind.value = sc.goal.kind === "survive" ? "survive" : sc.goal.within ? "winWithin" : "win";
  function setGoal() {
    const n = Number(goalN.value);
    sc.goal = goalKind.value === "survive" ? { kind: "survive", moves: n } : goalKind.value === "winWithin" ? { kind: "win", within: n } : { kind: "win", within: null };
    goalN.disabled = goalKind.value === "win"; validate();
  }
  goalN.disabled = goalKind.value === "win";
  const note = h("textarea", { rows: 2, maxLength: 500, onInput: (e: Event) => { sc.note = (e.target as HTMLTextAreaElement).value; } }, sc.note) as HTMLTextAreaElement;

  const field = (label: string, ...c: Node[]) => h("label", { class: "field" }, h("span", {}, label), ...c);
  const withScenario = async (fn: (s: Scenario) => Promise<void>) => { try { await fn(current()); } catch (e) { toast(errText(e), "error"); } };
  let stop: (() => void) | null = null;
  const test = h("button", { class: "btn", type: "button", onClick: () => void withScenario(async (s) => { await api.scenarioValidate(s); stop = playScenario(root, s, { onClose: () => { stop?.(); stop = scenarioEditor(root, s, onClose); } }); }) }, t("scenario.editor.test"));
  const save = h("button", { class: "btn primary", type: "button", onClick: () => void withScenario(async (s) => { await api.scenarioSave(s); toast(t("scenario.saved"), "info"); onClose(); }) }, t("scenario.editor.save"));
  const share = h("button", { class: "btn", type: "button", onClick: () => void withScenario(async (s) => {
    codeBox.value = await api.scenarioEncode(s); codeBox.hidden = false; codeBox.select();
    try { await navigator.clipboard.writeText(codeBox.value); toast(t("scenario.copied"), "info"); } catch { toast(t("scenario.copyManually"), "info"); }
  }) }, t("scenario.editor.share"));
  codeBox.hidden = true;

  root.append(h("div", { class: "scenario-editor" },
    h("div", { class: "col" }, sq, palette, field("FEN", fenInput), h("div", { class: "row" }, h("button", { class: "btn small", type: "button", onClick: () => { grid = gridFromFen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")!.slice(); drawBoard(); validate(); } }, t("scenario.editor.start")), h("button", { class: "btn small", type: "button", onClick: () => { grid = gridFromFen(EMPTY_FEN)!.slice(); drawBoard(); validate(); } }, t("scenario.editor.kingsOnly")))),
    h("div", { class: "card col" }, h("h3", {}, t("scenario.editor.title")), field(t("scenario.name"), name), field(t("scenario.editor.toMove"), turnSel), field(t("scenario.yourColor"), color),
      field(t("scenario.opponent"), h("div", { class: "row" }, h("label", { class: "row" }, full, t("scenario.editor.fullStrength")), elo), style),
      field(t("scenario.editor.clock"), time), field(t("scenario.goalLabel"), h("div", { class: "row" }, goalKind, goalN)), field(t("scenario.noteLabel"), note),
      status, h("div", { class: "row" }, test, save, share, h("button", { class: "btn", type: "button", onClick: onClose }, t("scenario.back"))), codeBox)));
  drawBoard(); drawPalette(); validate();
  return () => { stop?.(); clearTimeout(vt); };
}

// ------------------------------------------------------------------ elenco, importazione

export async function scenariosTab(root: HTMLElement): Promise<() => void> {
  let stop: () => void = () => {};
  const home = async () => {
    stop(); stop = () => {}; clear(root);
    const list = await api.scenarioList();
    const importBox = h("textarea", { rows: 2, placeholder: "CS1:…", class: "mono small", "aria-label": t("scenario.code") }) as HTMLTextAreaElement;
    const importBtn = h("button", { class: "btn", type: "button", onClick: async () => {
      try { const s = await api.scenarioDecode(importBox.value); await api.scenarioSave(s); toast(t("scenario.imported", { name: s.name }), "info"); await home(); } catch (e) { toast(errText(e), "error"); }
    } }, t("scenario.import"));
    root.append(h("div", { class: "card col" }, h("h3", {}, t("scenario.title")), h("p", { class: "dim" }, t("scenario.intro")),
      h("div", { class: "row" }, h("button", { class: "btn primary", type: "button", onClick: () => { stop = scenarioEditor(root, null, () => void home()); } }, t("scenario.new"))),
      h("div", { class: "col" }, importBox, h("div", { class: "row" }, importBtn))));
    if (!list.length) { root.append(h("div", { class: "empty" }, t("scenario.none"))); return; }
    for (const s of list as SavedScenario[]) {
      const sc: Scenario = { name: s.name, fen: s.fen, color: s.color, elo: s.elo, style: s.style, seconds: s.seconds, goal: s.goal, note: s.note };
      root.append(h("div", { class: "card row between" }, h("div", { class: "col" }, h("strong", {}, s.name), h("span", { class: "dim small" }, `${goalText(s.goal)} · ${s.elo ?? t("scenario.full")}`)),
        h("div", { class: "row" },
          h("button", { class: "btn small primary", type: "button", onClick: () => { stop = playScenario(root, sc, { onClose: () => void home() }); } }, t("scenario.play")),
          h("button", { class: "btn small", type: "button", onClick: () => { stop = scenarioEditor(root, sc, () => void home()); } }, t("scenario.edit")),
          h("button", { class: "btn small", type: "button", "aria-label": t("scenario.delete"), onClick: async () => { await api.scenarioRemove(s.id); await home(); } }, "✕"))));
    }
  };
  await home();
  return () => stop();
}
