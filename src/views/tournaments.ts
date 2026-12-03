import { api, errText, type Tournament } from "../api";
import { Board } from "../board/Board";
import { bindAppearance, turnOf } from "../board/appearance";
import { clear, h, modal, toast, type Modal } from "../dom";
import { t } from "../i18n";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
type Outcome = "win" | "draw" | "loss";
const fmtPoints = (p: number) => (Number.isInteger(p) ? String(p) : p.toFixed(1));
const outcomeMark = (o: Outcome | null) => (o === "win" ? "1" : o === "draw" ? "½" : o === "loss" ? "0" : "–");

function askPromotion(): Promise<"q" | "r" | "b" | "n" | null> {
  return new Promise((resolve) => {
    let m: Modal | null = null;
    const pick = (p: "q" | "r" | "b" | "n" | null) => { m?.close(); resolve(p); };
    const names = { q: t("piece.queen"), r: t("piece.rook"), b: t("piece.bishop"), n: t("piece.knight") } as const;
    const grid = h("div", { class: "row" }, ...(["q", "r", "b", "n"] as const).map((p) => h("button", { class: "btn", type: "button", onClick: () => pick(p) }, names[p])));
    m = modal(t("play.promoteTitle"), grid, [{ label: t("common.cancel"), onClick: () => pick(null) }], false);
  });
}

/** Una partita del torneo contro un bot: nessun orologio; si può abbandonare. */
function playRound(root: HTMLElement, tour: Tournament, round: number, onFinish: (outcome: Outcome | null) => void): () => void {
  clear(root);
  const opp = tour.opponents[round]!; const userWhite = tour.colors[round] === "white";
  let fen = START; const moves: string[] = []; let over = false; let token = 0; let ready = false;
  const host = h("div", { class: "board-host" });
  const msg = h("p", { role: "status", "aria-live": "polite" }, t("tournament.starting"));
  const resign = h("button", { class: "btn", type: "button", disabled: true, onClick: () => void end("loss", "0-1") }, t("tournament.resign"));
  const leave = h("button", { class: "btn", type: "button", onClick: () => { dispose(); onFinish(null); } }, t("tournament.leave"));
  const cont = h("button", { class: "btn primary", type: "button", hidden: true }, t("tournament.continue"));
  root.append(h("div", { class: "scenario-play" }, host, h("div", { class: "card col" },
    h("h3", {}, t("tournament.roundTitle", { n: round + 1, total: tour.opponents.length })),
    h("p", {}, h("strong", {}, opp.name), ` · ${t("play.strengthElo", { elo: opp.elo })} · ${t(`play.personality.${opp.style}`)}`),
    h("p", { class: "dim" }, t(userWhite ? "tournament.youWhite" : "tournament.youBlack")), msg, h("div", { class: "row" }, resign, cont, leave))));
  const board = new Board(host, { legalMoves: () => api.legalMoves(fen), askPromotion: () => askPromotion(), onMove: (uci) => void userMove(uci) });
  const unbind = bindAppearance(board);
  board.setFlipped(!userWhite); board.setPosition(fen, turnOf(fen));
  const dispose = () => { token++; unbind(); board.destroy(); void api.engineStop().catch(() => {}); };

  async function end(outcome: Outcome, result: "1-0" | "0-1" | "1/2-1/2", why?: string) {
    if (over) return;
    over = true; token++; board.setInteractive(false); resign.disabled = true; leave.hidden = true;
    msg.textContent = `${t(`tournament.result.${outcome}`)}${why ? ` — ${t(`tournament.why.${why}`)}` : ""}`;
    msg.className = outcome === "win" ? "ok-text" : outcome === "loss" ? "error-text" : "";
    try { await api.gamesSave({ opponent: `${opp.name} (${opp.elo})`, engineElo: opp.elo, timeControl: "tournament", userIsWhite: userWhite, result, movesUci: moves.join(" ") }); }
    catch (e) { toast(errText(e), "error"); }
    cont.hidden = false; cont.onclick = () => { dispose(); onFinish(outcome); };
  }

  async function apply(uci: string) {
    const r = await api.play(fen, uci);
    await board.animateMove(uci, r.fen, turnOf(r.fen));
    board.setLastMove(uci); board.setCheck(r.check_square);
    fen = r.fen; moves.push(uci);
    const mover = moves.length % 2 === 1 ? "white" : "black"; const userMoved = (mover === "white") === userWhite;
    if (r.status === "checkmate") { await end(userMoved ? "win" : "loss", mover === "white" ? "1-0" : "0-1", "checkmate"); return true; }
    if (r.status === "stalemate" || r.status === "insufficient_material") { await end("draw", "1/2-1/2", r.status); return true; }
    const d = await api.drawStatus(moves);
    if (d) { await end("draw", "1/2-1/2", d); return true; }
    return false;
  }

  async function engineTurn() {
    const my = ++token; board.setInteractive(false); msg.textContent = t("scenario.thinking");
    try {
      const r = await api.engineGo(null, moves, 600, opp.style, Date.now() % 2147483647);
      if (my !== token || over || !r.best) return;
      if (await apply(r.best)) return;
      msg.textContent = t("scenario.yourTurn"); board.setInteractive(true); await board.reloadLegal();
    } catch (e) { msg.textContent = errText(e); }
  }

  async function userMove(uci: string) {
    if (over || !ready) return;
    board.setInteractive(false);
    try { if (await apply(uci)) return; await engineTurn(); } catch (e) { msg.textContent = errText(e); board.setInteractive(true); }
  }

  void (async () => {
    try {
      const info = await api.engineStart();
      const elo = info.elo_min === null ? null : Math.min(info.elo_max!, Math.max(info.elo_min, opp.elo));
      if (elo !== opp.elo) msg.textContent = t("tournament.eloClamped", { elo: elo ?? 0 });
      await api.engineSetStrength(elo); await api.engineNewGame();
    } catch (e) { msg.textContent = t("scenario.engineError", { error: errText(e) }); return; }
    ready = true; resign.disabled = false;
    if (userWhite) { msg.textContent = t("scenario.yourTurn"); board.setInteractive(true); await board.reloadLegal(); } else await engineTurn();
  })();
  return dispose;
}

export async function tournamentsTab(root: HTMLElement): Promise<() => void> {
  let stop: () => void = () => {};

  async function home() {
    stop(); stop = () => {}; clear(root);
    const list = await api.tournamentList();
    const info = await api.engineStart().catch(() => null);
    const lo = info?.elo_min ?? 500, hi = info?.elo_max ?? 3600;
    const name = h("input", { type: "text", maxLength: 80, value: t("tournament.defaultName"), "aria-label": t("scenario.name") }) as HTMLInputElement;
    const num = h("input", { type: "number", min: 2, max: 15, value: 5 }) as HTMLInputElement;
    const start = h("input", { type: "number", min: lo, max: hi, step: 50, value: Math.min(hi, Math.max(lo, 1500)) }) as HTMLInputElement;
    const step = h("input", { type: "number", min: 0, max: 400, step: 25, value: 100 }) as HTMLInputElement;
    const white = h("select", {}, h("option", { value: "1" }, t("play.white")), h("option", { value: "0" }, t("play.black"))) as HTMLSelectElement;
    const field = (label: string, c: Node) => h("label", { class: "field" }, h("span", {}, label), c);
    const create = h("button", { class: "btn primary", type: "button", onClick: async () => {
      try {
        const tr = await api.tournamentCreate(name.value, Number(num.value), Number(start.value), Number(step.value), white.value === "1");
        await detail(tr.id);
      } catch (e) { toast(errText(e), "error"); }
    } }, t("tournament.create"));
    root.append(h("div", { class: "card col" }, h("h3", {}, t("tournament.title")), h("p", { class: "dim" }, t("tournament.intro")),
      field(t("scenario.name"), name), field(t("tournament.opponents"), num), field(t("tournament.eloStart"), start), field(t("tournament.eloStep"), step), field(t("tournament.firstColor"), white),
      info?.elo_min != null ? h("p", { class: "dim small" }, t("tournament.engineRange", { lo, hi })) : "", h("div", { class: "row" }, create)));
    if (!list.length) { root.append(h("div", { class: "empty" }, t("tournament.none"))); return; }
    for (const tr of list) {
      const s = tr.standings;
      root.append(h("div", { class: "card row between" }, h("div", { class: "col" }, h("strong", {}, tr.name),
        h("span", { class: "dim small" }, `${t("tournament.progress", { done: s.played, total: s.total })} · ${fmtPoints(s.points)}/${s.played}${s.complete ? ` · ${t("tournament.finished")}` : ""}`)),
        h("div", { class: "row" }, h("button", { class: "btn small primary", type: "button", onClick: () => void detail(tr.id) }, s.complete ? t("tournament.view") : t("tournament.resume")),
          h("button", { class: "btn small", type: "button", "aria-label": t("tournament.delete"), onClick: async () => { await api.tournamentRemove(tr.id); await home(); } }, "✕"))));
    }
  }

  async function detail(id: string) {
    stop(); stop = () => {}; clear(root);
    const tr = (await api.tournamentList()).find((x) => x.id === id);
    if (!tr) { await home(); return; }
    const s = tr.standings; const next = tr.results.findIndex((r) => r === null);
    const rows = tr.opponents.map((o, i) => h("tr", { class: i === next ? "current" : "" },
      h("td", {}, String(i + 1)), h("td", {}, o.name), h("td", { class: "mono" }, String(o.elo)), h("td", {}, t(`play.personality.${o.style}`)),
      h("td", {}, t(tr.colors[i] === "white" ? "play.white" : "play.black")), h("td", { class: "mono" }, outcomeMark(tr.results[i] as Outcome | null))));
    const table = h("table", { class: "table" }, h("thead", {}, h("tr", {}, ...["#", t("tournament.col.opponent"), "Elo", t("tournament.col.style"), t("tournament.col.color"), t("tournament.col.result")].map((c) => h("th", {}, c)))), h("tbody", {}, ...rows));
    root.append(h("div", { class: "row" }, h("button", { class: "btn small", type: "button", onClick: () => void home() }, t("tournament.all"))),
      h("div", { class: "card col" }, h("h3", {}, tr.name),
        h("p", {}, h("strong", {}, `${fmtPoints(s.points)} / ${s.total}`), ` · ${t("tournament.record", { w: s.wins, d: s.draws, l: s.losses })}`),
        s.performance !== null ? h("p", {}, t("tournament.performance", { elo: s.performance })) : "",
        s.complete ? h("p", { class: "ok-text" }, t("tournament.complete")) : h("div", { class: "row" }, h("button", { class: "btn primary", type: "button", onClick: () => {
          stop = playRound(root, tr, next, async (o) => {
            try { if (o) await api.tournamentRecord(id, next, o); } catch (e) { toast(errText(e), "error"); }
            await detail(id);
          });
        } }, t("tournament.playRound", { n: next + 1 })))),
      h("div", { class: "card" }, table));
  }

  try { await home(); } catch (e) { toast(errText(e), "error"); }
  return () => stop();
}
