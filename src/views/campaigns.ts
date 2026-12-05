import { api, errText, type Scenario, type ScenarioGoal } from "../api";
import { clear, h, toast } from "../dom";
import { t } from "../i18n";
import data from "../academy/campaigns.json";
import { playScenario } from "./scenarios";

interface Chapter { id: string; fen: string; color: string; elo: number | null; style: string; seconds: number | null; goal: ScenarioGoal }
interface Campaign { id: string; chapters: Chapter[] }
const campaigns = data.campaigns as unknown as Campaign[];

const ck = (c: string, ch: string | null, f: string) => `campaigns.${c}${ch ? `.chapters.${ch}` : ""}.${f}`;
const pid = (c: string, ch: string) => `${c}/${ch}`;

export async function campaignsTab(root: HTMLElement): Promise<() => void> {
  let stop: () => void = () => {};
  let done = new Set<string>(); let attempts = new Map<string, number>();
  const load = async () => {
    const p = await api.scenarioProgress();
    done = new Set(p.filter((x) => x.completed).map((x) => x.chapter_id));
    attempts = new Map(p.map((x) => [x.chapter_id, x.attempts]));
  };
  const count = (c: Campaign) => c.chapters.filter((ch) => done.has(pid(c.id, ch.id))).length;
  const unlocked = (c: Campaign, i: number) => i === 0 || done.has(pid(c.id, c.chapters[i - 1]!.id));

  async function home() {
    stop(); stop = () => {}; await load(); clear(root);
    root.append(h("div", { class: "card col" }, h("h3", {}, t("campaign.title")), h("p", { class: "dim" }, t("campaign.intro"))));
    for (const c of campaigns) {
      const n = count(c);
      root.append(h("button", { type: "button", class: "card campaign-card", onClick: () => void campaign(c) },
        h("strong", {}, t(ck(c.id, null, "title"))), h("span", { class: "dim" }, t(ck(c.id, null, "summary"))),
        h("span", { class: "badge" }, t("campaign.chapterCount", { done: n, total: c.chapters.length })),
        h("progress", { max: c.chapters.length, value: n, "aria-label": t("campaign.chapterCount", { done: n, total: c.chapters.length }) })));
    }
  }

  async function campaign(c: Campaign) {
    stop(); stop = () => {}; await load(); clear(root);
    root.append(h("div", { class: "row" }, h("button", { class: "btn small", type: "button", onClick: () => void home() }, t("campaign.back"))),
      h("div", { class: "card col" }, h("h3", {}, t(ck(c.id, null, "title"))), h("p", { class: "dim" }, t(ck(c.id, null, "summary"))),
        count(c) === c.chapters.length ? h("p", { class: "ok-text" }, t("campaign.allDone")) : ""));
    c.chapters.forEach((ch, i) => {
      const ok = unlocked(c, i); const fin = done.has(pid(c.id, ch.id)); const a = attempts.get(pid(c.id, ch.id)) ?? 0;
      root.append(h("button", { type: "button", class: `card chapter-card${ok ? "" : " locked"}`, disabled: !ok, onClick: () => intro(c, i) },
        h("span", { class: "badge mono" }, fin ? "✓" : String(i + 1)),
        h("span", { class: "col" }, h("strong", {}, t(ck(c.id, ch.id, "title"))), h("span", { class: "dim small" }, ok ? t(ck(c.id, ch.id, "task")) + (a ? ` · ${t("campaign.attempts", { n: a })}` : "") : t("campaign.locked")))));
    });
  }

  function intro(c: Campaign, i: number) {
    const ch = c.chapters[i]!; clear(root);
    root.append(h("div", { class: "card col" }, h("span", { class: "dim small" }, t("campaign.chapter", { n: i + 1 })), h("h3", {}, t(ck(c.id, ch.id, "title"))),
      h("p", {}, h("strong", {}, t("campaign.goalHeader")), ": ", t(ck(c.id, ch.id, "task"))), h("p", {}, t(ck(c.id, ch.id, "intro"))),
      h("div", { class: "row" }, h("button", { class: "btn primary", type: "button", onClick: () => play(c, i) }, t("campaign.start")), h("button", { class: "btn", type: "button", onClick: () => void campaign(c) }, t("scenario.back")))));
  }

  function play(c: Campaign, i: number) {
    const ch = c.chapters[i]!;
    const sc: Scenario = { name: t(ck(c.id, ch.id, "title")), fen: ch.fen, color: ch.color as "white" | "black", elo: ch.elo, style: ch.style, seconds: ch.seconds, goal: ch.goal, note: t(ck(c.id, ch.id, "task")) };
    const next = c.chapters[i + 1];
    stop = playScenario(root, sc, {
      chapterId: pid(c.id, ch.id), onClose: () => void campaign(c),
      onDone: (ok) => {
        if (!ok) return;
        const lesson = h("div", { class: "card col" }, h("strong", {}, t("campaign.lesson")), h("p", {}, t(ck(c.id, ch.id, "done"))),
          next ? h("button", { class: "btn primary", type: "button", onClick: () => { stop(); intro(c, i + 1); } }, t("campaign.next")) : h("p", { class: "ok-text" }, t("campaign.allDone")));
        root.querySelector(".scenario-play")?.after(lesson);
      },
    });
  }

  try { await home(); } catch (e) { toast(errText(e), "error"); }
  return () => stop();
}
