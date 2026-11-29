import { api, errText, type MemoryCard, type MemoryQuestion, type Opening } from "../api";
import { Board } from "../board/Board";
import { bindAppearance, turnOf } from "../board/appearance";
import { clear, h, toast } from "../dom";
import { t } from "../i18n";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
type Colour = "w" | "b";

/** Memoria delle aperture: ripasso a ripetizione spaziata, repertorio, riconoscimento. */
export class MemoryTab {
  private cleanup: (() => void)[] = [];
  private board: Board | null = null;
  private timer = 0;
  private searchText = "";

  constructor(private root: HTMLElement) {}
  destroy(): void { this.board?.destroy(); this.cleanup.forEach((f) => f()); clearTimeout(this.timer); }

  async init(): Promise<void> {
    this.root.classList.add("col");
    clear(this.root);
    this.root.append(h("div", { class: "card row" }, h("div", { class: "spinner" }), h("p", { class: "dim" }, t("openings.preparing"))));
    try { await api.openingsEnsure(); await this.home(); }
    catch (e) {
      clear(this.root);
      this.root.append(h("div", { class: "card col" }, h("div", { class: "error-box" }, t("openings.failed", { error: errText(e) })), h("button", { class: "btn primary", type: "button", onClick: () => void this.init() }, t("common.retry"))));
    }
  }

  private freeBoard(): void { this.board?.destroy(); this.board = null; }

  private async home(): Promise<void> {
    this.freeBoard(); clear(this.root);
    const [sum, rep, weak] = await Promise.all([api.memorySummary(), api.memoryRepertoire(), api.memoryLeastKnown(6)]);
    const stat = (n: number | string, label: string) => h("div", { class: "stat-tile card" }, h("strong", {}, String(n)), h("span", { class: "dim" }, label));
    const rec = sum.recognition_seen ? `${Math.round((sum.recognition_correct / sum.recognition_seen) * 100)}%` : "–";

    const review = h("button", { class: "btn primary", type: "button", disabled: sum.due === 0, onClick: () => void this.review() }, t("memory.startReview", { n: sum.due }));
    const quiz = h("button", { class: "btn", type: "button", onClick: () => void this.recognition(rep.length > 0) }, t("memory.recognition.start"));
    this.root.append(
      h("div", { class: "card col" },
        h("h3", {}, t("memory.title")), h("p", { class: "dim" }, t("memory.intro")),
        h("div", { class: "stat-grid" }, stat(sum.total, t("memory.stat.total")), stat(sum.due, t("memory.stat.due")), stat(sum.learned, t("memory.stat.learned")), stat(rec, t("memory.stat.recognition"))),
        h("div", { class: "row" }, review, quiz),
        sum.total === 0 ? h("p", { class: "dim" }, t("memory.emptyHint")) : sum.due === 0 ? h("p", { class: "dim" }, t("memory.nothingDue")) : ""),
      this.weakCard(weak), this.repertoireCard(rep), this.addCard());
  }

  private weakCard(weak: MemoryCard[]): HTMLElement {
    const box = h("div", { class: "card col" }, h("h3", {}, t("memory.weak.title")), h("p", { class: "dim" }, t("memory.weak.hint")));
    if (!weak.length) { box.append(h("div", { class: "empty" }, t("memory.weak.none"))); return box; }
    for (const c of weak) box.append(h("div", { class: "row between" },
      h("span", {}, `${c.opening.name} `, h("span", { class: "badge" }, c.opening.eco), " ", h("span", { class: "dim" }, t(c.colour === "w" ? "memory.white" : "memory.black"))),
      h("span", { class: "dim" }, t("memory.lapses", { n: c.lapses, a: c.attempts }))));
    return box;
  }

  private repertoireCard(rep: MemoryCard[]): HTMLElement {
    const box = h("div", { class: "card col" }, h("h3", {}, t("memory.repertoire.title")));
    if (!rep.length) { box.append(h("div", { class: "empty" }, t("memory.repertoire.none"))); return box; }
    const day = 86400;
    for (const c of rep) {
      const due = c.due_at * 1000 <= Date.now() ? t("memory.dueNow") : t("memory.dueIn", { d: Math.max(1, Math.ceil((c.due_at - Date.now() / 1000) / day)) });
      box.append(h("div", { class: "row between" },
        h("span", {}, `${c.opening.name} `, h("span", { class: "badge" }, c.opening.eco), " ", h("span", { class: "dim" }, t(c.colour === "w" ? "memory.white" : "memory.black"))),
        h("span", { class: "row" }, h("span", { class: "dim" }, due),
          h("button", { class: "btn small", type: "button", "aria-label": t("memory.remove"), onClick: async () => { await api.memoryRemove(c.opening.id, c.colour); await this.home(); } }, "✕"))));
    }
    return box;
  }

  private addCard(): HTMLElement {
    const results = h("div", { class: "list" });
    const run = async () => {
      clear(results);
      if (!this.searchText.trim()) return;
      const rows: Opening[] = await api.openingsSearch(this.searchText, 12);
      if (!rows.length) { results.append(h("div", { class: "empty" }, t("openings.noResults"))); return; }
      for (const o of rows) {
        const add = (c: Colour) => async () => { await api.memoryAdd(o.id, c); toast(t("memory.added", { name: o.name }), "info"); await this.home(); };
        results.append(h("div", { class: "row between" }, h("span", {}, `${o.name} `, h("span", { class: "badge" }, o.eco)),
          h("span", { class: "row" }, h("button", { class: "btn small", type: "button", onClick: add("w") }, t("memory.addWhite")), h("button", { class: "btn small", type: "button", onClick: add("b") }, t("memory.addBlack")))));
      }
    };
    const input = h("input", { type: "search", value: this.searchText, placeholder: t("openings.searchPlaceholder"), "aria-label": t("openings.searchPlaceholder"),
      onInput: (e: Event) => { this.searchText = (e.target as HTMLInputElement).value; clearTimeout(this.timer); this.timer = window.setTimeout(() => void run().catch((x) => toast(errText(x), "error")), 180); } });
    void run();
    return h("div", { class: "card col" }, h("h3", {}, t("memory.add.title")), h("p", { class: "dim" }, t("memory.add.hint")), input, results);
  }

  // ------------------------------------------------------------ ripasso

  private async review(): Promise<void> {
    const queue = await api.memoryDue(20);
    let i = 0;
    const next = async (): Promise<void> => {
      if (i >= queue.length) { toast(t("memory.review.done"), "info"); await this.home(); return; }
      const card = queue[i]; if (!card) return;
      await this.reviewCard(card, i + 1, queue.length, () => { i++; void next(); });
    };
    await next();
  }

  private async reviewCard(card: MemoryCard, n: number, total: number, onNext: () => void): Promise<void> {
    this.freeBoard(); clear(this.root);
    const white = card.colour === "w";
    const host = h("div", { class: "board-host compact" });
    const msg = h("p", { role: "status", "aria-live": "polite" }, t("memory.review.go"));
    const nextBtn = h("button", { class: "btn primary", type: "button", hidden: true, onClick: onNext }, t("memory.review.next"));
    const hintBtn = h("button", { class: "btn small", type: "button" }, t("openings.practice.hint"));
    const result = h("p", { class: "dim" });
    this.root.append(h("div", { class: "card col" },
      h("div", { class: "row between" }, h("h3", {}, `${card.opening.name} `, h("span", { class: "badge" }, card.opening.eco)), h("span", { class: "dim" }, t("memory.review.progress", { n, total }))),
      h("p", { class: "dim" }, t("memory.review.as", { colour: t(white ? "memory.white" : "memory.black") })),
      host, h("div", { class: "row" }, msg, hintBtn), result, h("div", { class: "row" }, nextBtn, h("button", { class: "btn", type: "button", onClick: () => void this.home() }, t("memory.review.stop")))));
    let fen = START; let finished = false; let hinted = false; let failed = false;
    const board = new Board(host, { legalMoves: () => api.legalMoves(fen), onMove: (uci) => void move(uci), askPromotion: async () => "q" });
    this.board = board; this.cleanup.push(bindAppearance(board)); board.setFlipped(!white);
    const sync = async () => { board.setPosition(fen, turnOf(fen)); board.setInteractive(!finished && !failed); await board.reloadLegal(); };
    const finish = async (outcome: "clean" | "hinted" | "failed") => {
      const g = await api.memoryGrade(card.opening.id, card.colour, outcome);
      result.textContent = t(`memory.result.${outcome}`, { d: Math.max(1, Math.round(g.interval_days)) });
      nextBtn.hidden = false; nextBtn.focus(); hintBtn.hidden = true;
    };
    const s = await api.practiceStart(card.opening.id, white, "recall");
    fen = s.fen; finished = s.finished; await sync();
    if (finished) await finish("clean");
    hintBtn.onclick = async () => { hinted = true; board.setHint(await api.practiceHint()); };
    const move = async (uci: string) => {
      board.setInteractive(false);
      try {
        const r = await api.practiceMove(uci);
        if (r.verdict === "illegal") msg.textContent = t("openings.practice.illegal");
        else if (r.verdict === "deviation") {
          failed = true; msg.textContent = t("openings.practice.deviation", { move: r.expected ?? "" });
          await finish("failed");
        } else {
          const mine = await api.play(fen, uci);
          board.setHint(null);
          await board.animateMove(uci, mine.fen, turnOf(mine.fen));
          if (r.opponent_reply) await board.animateMove(r.opponent_reply, r.fen, turnOf(r.fen));
          fen = r.fen; finished = r.finished;
          msg.textContent = finished ? t("openings.practice.complete") : t("openings.practice.correct");
          if (finished) await finish(hinted ? "hinted" : "clean");
        }
      } catch (e) { msg.textContent = errText(e); }
      await sync();
    };
  }

  // ------------------------------------------------------------ riconoscimento

  private async recognition(fromRepertoire: boolean): Promise<void> {
    this.freeBoard(); clear(this.root);
    let q: MemoryQuestion;
    try { q = await api.memoryQuestion(fromRepertoire); } catch (e) { toast(errText(e), "error"); await this.home(); return; }
    const host = h("div", { class: "board-host compact" });
    const feedback = h("p", { role: "status", "aria-live": "polite" });
    const nextBtn = h("button", { class: "btn primary", type: "button", hidden: true, onClick: () => void this.recognition(fromRepertoire) }, t("memory.review.next"));
    const answers = h("div", { class: "col" });
    this.root.append(h("div", { class: "card col" }, h("h3", {}, t("memory.recognition.title")), h("p", { class: "dim" }, t("memory.recognition.hint")),
      host, h("p", { class: "mono" }, sanLine(q.moves_san)), answers, feedback, h("div", { class: "row" }, nextBtn, h("button", { class: "btn", type: "button", onClick: () => void this.home() }, t("memory.review.stop")))));
    const board = new Board(host, { legalMoves: async () => [], onMove: () => {}, askPromotion: async () => "q" });
    this.board = board; this.cleanup.push(bindAppearance(board));
    board.setPosition(q.fen, turnOf(q.fen)); board.setInteractive(false);
    const buttons: HTMLButtonElement[] = [];
    for (const c of q.choices) {
      const b = h("button", { class: "btn", type: "button", onClick: async () => {
        const ok = c.id === q.answer;
        buttons.forEach((x) => { x.disabled = true; });
        b.classList.add(ok ? "primary" : "danger");
        if (!ok) buttons[q.choices.findIndex((x) => x.id === q.answer)]?.classList.add("primary");
        const right = q.choices.find((x) => x.id === q.answer)!;
        feedback.textContent = ok ? t("memory.recognition.right") : t("memory.recognition.wrong", { name: right.name, eco: right.eco });
        nextBtn.hidden = false; nextBtn.focus();
        try { await api.memoryAnswer(q.answer, ok); } catch (e) { toast(errText(e), "error"); }
      } }, c.name);
      buttons.push(b); answers.append(b);
    }
  }
}

function sanLine(m: string[]): string {
  return m.map((x, i) => (i % 2 === 0 ? `${i / 2 + 1}. ${x}` : x)).join(" ");
}
