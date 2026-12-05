import { api, errText, type MemoryCard, type MemoryQuestion, type Opening, type StressFinding } from "../api";
import { Board } from "../board/Board";
import { bindAppearance, turnOf } from "../board/appearance";
import { banner, clear, h, toast } from "../dom";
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
      this.weakCard(weak), this.stressCard(rep.length), this.repertoireCard(rep), this.addCard());
  }

  private weakCard(weak: MemoryCard[]): HTMLElement {
    const box = h("div", { class: "card col" }, h("h3", {}, t("memory.weak.title")), h("p", { class: "dim" }, t("memory.weak.hint")));
    if (!weak.length) { box.append(h("div", { class: "empty" }, t("memory.weak.none"))); return box; }
    for (const c of weak) box.append(h("div", { class: "row between" },
      h("span", {}, `${c.opening.name} `, h("span", { class: "badge" }, c.opening.eco), " ", h("span", { class: "dim" }, t(c.colour === "w" ? "memory.white" : "memory.black"))),
      h("span", { class: "dim" }, c.attempts === 0 ? t("memory.notReviewed") : t("memory.lapses", { n: c.lapses, a: c.attempts }))));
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

  // ------------------------------------------------------------ stress test

  private stressCard(repLen: number): HTMLElement {
    const out = h("div", { class: "col" });
    const bar = h("div", { class: "progress", hidden: true }, h("i", { style: "width:0%" }));
    const run = h("button", { class: "btn primary", type: "button", disabled: repLen === 0 }, t("memory.stress.run"));
    const cancel = h("button", { class: "btn", type: "button", hidden: true, onClick: () => void api.analysisCancel() }, t("common.cancel"));
    run.onclick = async () => {
      clear(out); run.disabled = true; cancel.hidden = false; bar.hidden = false; (bar.firstElementChild as HTMLElement).style.width = "0%";
      out.append(h("p", { class: "dim" }, t("memory.stress.running")));
      const un = await api.onStressProgress((p) => { (bar.firstElementChild as HTMLElement).style.width = `${(p.done / p.total) * 100}%`; });
      try {
        await api.engineStart();
        const f = await api.stressRun(300, 30);
        clear(out); this.stressResults(out, f);
      } catch (e) { clear(out); out.append(h("div", { class: "error-box" }, errText(e))); }
      finally { un(); run.disabled = false; cancel.hidden = true; bar.hidden = true; }
    };
    return h("div", { class: "card col" }, h("h3", {}, t("memory.stress.title")), h("p", { class: "dim" }, t("memory.stress.intro")),
      repLen === 0 ? h("p", { class: "dim" }, t("memory.stress.needRepertoire")) : "", h("div", { class: "row" }, run, cancel), bar, out);
  }

  private stressResults(out: HTMLElement, found: StressFinding[]): void {
    if (!found.length) { out.append(h("p", {}, t("memory.stress.none"))); return; }
    const danger = found.filter((f) => f.severity === "danger").length;
    out.append(h("p", {}, t("memory.stress.summary", { n: found.length, danger })));
    for (const f of found.slice(0, 12)) {
      const ev = `${f.user_cp > 0 ? "+" : ""}${(f.user_cp / 100).toFixed(1)}`;
      const train = h("button", { class: "btn small", type: "button", onClick: () => {
        const card = { opening: { id: f.opening_id, eco: f.eco, name: f.name, pgn: "", uci: "" }, colour: f.user_white ? "w" : "b" } as MemoryCard;
        void this.reviewCard(card, 1, 1, () => void this.home(), trainingLine(f));
      } }, t("memory.stress.train"));
      out.append(h("div", { class: "card col stress-item" },
        h("div", { class: "row between" }, h("strong", {}, `${f.name} `, h("span", { class: "badge" }, f.eco)), h("span", { class: f.severity === "danger" ? "badge danger" : "badge" }, t(`memory.stress.${f.severity}`))),
        h("p", { class: "mono" }, `${f.path_san || "—"} … ${f.mv_san}`),
        h("p", { class: "dim" }, t("memory.stress.detail", { eval: ev, styles: f.styles.length ? f.styles.map((x) => t(`play.personality.${x}`)).join(", ") : t("memory.stress.noStyle") })),
        h("div", { class: "row" }, train)));
    }
    if (found.length > 12) out.append(h("p", { class: "dim" }, t("memory.stress.more", { n: found.length - 12 })));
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

  private async reviewCard(card: MemoryCard, n: number, total: number, onNext: () => void, line?: string[]): Promise<void> {
    this.freeBoard(); clear(this.root);
    const white = card.colour === "w";
    const host = h("div", { class: "board-host compact" });
    const msg = h("p", { role: "status", "aria-live": "polite" }, t("memory.review.go"));
    const nextBtn = h("button", { class: "btn primary", type: "button", hidden: true, onClick: onNext }, t("memory.review.next"));
    const hintBtn = h("button", { class: "btn small", type: "button" }, t("openings.practice.hint"));
    const result = h("div", { class: "col" });
    this.root.append(h("div", { class: "card col" },
      h("div", { class: "row between" }, h("h3", {}, `${card.opening.name} `, h("span", { class: "badge" }, card.opening.eco)), h("span", { class: "dim" }, line ? "" : t("memory.review.progress", { n, total }))),
      h("p", { class: "dim" }, t(line ? "memory.stress.trainAs" : "memory.review.as", { colour: t(white ? "memory.white" : "memory.black") })),
      host, h("div", { class: "row" }, msg, hintBtn), result, h("div", { class: "row" }, nextBtn, h("button", { class: "btn", type: "button", onClick: () => void this.home() }, t("memory.review.stop")))));
    let fen = START; let finished = false; let hinted = false; let failed = false;
    const board = new Board(host, { legalMoves: () => api.legalMoves(fen), onMove: (uci) => void move(uci), askPromotion: async () => "q" });
    this.board = board; this.cleanup.push(bindAppearance(board)); board.setFlipped(!white);
    const sync = async () => { board.setPosition(fen, turnOf(fen)); board.setInteractive(!finished && !failed); await board.reloadLegal(); };
    const finish = async (outcome: "clean" | "hinted" | "failed") => {
      if (line) { // allenamento mirato: nessuna pianificazione, solo l'esito
        clear(result); result.append(banner(outcome === "failed" ? "fail" : outcome === "hinted" ? "warn" : "success", t(`memory.doneTitle.${outcome}`), t(`memory.stress.result.${outcome}`))); hintBtn.hidden = true; return;
      }
      const g = await api.memoryGrade(card.opening.id, card.colour, outcome);
      clear(result); result.append(banner(outcome === "failed" ? "fail" : outcome === "hinted" ? "warn" : "success", t(`memory.doneTitle.${outcome}`), t(`memory.result.${outcome}`, { d: Math.max(1, Math.round(g.interval_days)) })));
      nextBtn.hidden = false; nextBtn.focus(); hintBtn.hidden = true;
    };
    const s = line ? await api.practiceStartLine(line, white, "recall") : await api.practiceStart(card.opening.id, white, "recall");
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
          msg.textContent = finished ? "" : t("openings.practice.correct");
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

/** Percorso fino alla deviazione + continuazione del motore, terminando sulla mossa dell'utente (al massimo 8 semimosse dopo il percorso). */
function trainingLine(f: StressFinding): string[] {
  const line = [...f.path, ...f.pv].slice(0, Math.max(f.path.length + 4, 8));
  const parity = f.user_white ? 0 : 1;
  while (line.length > 0 && (line.length - 1) % 2 !== parity) line.pop();
  return line;
}
