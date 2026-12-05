import { dnaTab } from "./dna";
import { api, errText, type HistQuery, type HistSource, type HistSummary } from "../api";
import { clear, h, toast } from "../dom";
import { t } from "../i18n";
import { createStudy, type Study } from "./study";
import type { View } from "./types";

const monthsAvailable = (): string[] => {
  const out: string[] = []; const now = new Date();
  let y = now.getFullYear(), m = now.getMonth(); // mese precedente (1-12 = m)
  if (m === 0) { y -= 1; m = 12; }
  for (; y >= 2020; ) { out.push(`${y}-${String(m).padStart(2, "0")}`); m -= 1; if (m === 0) { m = 12; y -= 1; } }
  return out;
};
const resultText = (r: string) => r === "1-0" ? t("archive.whiteWins") : r === "0-1" ? t("archive.blackWins") : r === "1/2-1/2" ? t("archive.drawn") : t("archive.unknownResult");
const elo = (v: number | null) => (v ? ` (${v})` : "");

export async function archiveView(): Promise<View> {
  const root = h("div", { class: "view" });
  let study: Study | null = null;
  let tab: "historical" | "mine" | "dna" = "historical";
  const query: HistQuery = {};

  const home = async () => {
    study?.destroy(); study = null; clear(root);
    const tabs = h("div", { class: "tabs", role: "tablist" });
    for (const id of ["historical", "mine", "dna"] as const) tabs.append(h("button", { class: "tab", role: "tab", "aria-selected": String(tab === id), onClick: () => { tab = id; void home(); } }, t(`archive.tab.${id}`)));
    root.append(h("div", { class: "page-head" }, h("h1", {}, t("nav.archive")), h("p", { class: "dim" }, t("archive.subtitle"))), tabs);
    const body = h("div"); root.append(body);
    try { await (tab === "historical" ? historical(body) : tab === "dna" ? dnaTab(body) : mine(body)); } catch (e) { body.append(h("div", { class: "error-box" }, errText(e))); }
  };

  const open = async (header: HTMLElement, moves: string[], flipped = false) => {
    clear(root);
    study = await createStudy({ moves, flipped, header });
    root.append(h("button", { class: "btn", type: "button", onClick: () => void home() }, `← ${t("archive.back")}`), study.el);
  };

  // ------------------------------------------------------------ partite storiche
  const historical = async (body: HTMLElement) => {
    const sources = await api.histOverview();
    const list = h("div", { class: "list" }); const head = h("p", { class: "dim small" }); const more = h("button", { class: "btn", type: "button" }, t("puzzles.loadMore"));
    let offset = 0;
    const page = async (reset: boolean) => {
      try {
        if (reset) { offset = 0; clear(list); }
        const r = await api.histFind(query, 40, offset); offset += r.items.length;
        head.textContent = t("archive.matches", { n: r.total });
        if (!r.items.length && reset) list.append(h("div", { class: "empty" }, t("archive.noMatch")));
        for (const g of r.items) list.append(row(g));
        more.hidden = offset >= r.total;
      } catch (e) { list.append(h("div", { class: "error-box" }, errText(e))); }
    };
    const row = (g: HistSummary) => h("button", { class: "list-item", type: "button", onClick: () => void openGame(g.id) },
      h("span", { class: "col tight" }, h("strong", {}, `${g.white}${elo(g.white_elo)} – ${g.black}${elo(g.black_elo)}`), h("span", { class: "dim small" }, [g.event, g.date.replace(/\.\?\?/g, "").replace(/\.$/, ""), g.note || g.opening].filter(Boolean).join(" · "))),
      h("span", { class: "badge", title: g.result === "1/2-1/2" ? "½-½" : g.result }, resultText(g.result)));
    const openGame = async (id: number) => {
      const g = await api.histGet(id); if (!g) return;
      const header = h("div", { class: "card col" }, h("h2", {}, `${g.white} – ${g.black}`), h("p", {}, h("strong", {}, resultText(g.result)), ` · ${Math.ceil(g.plies / 2)} ${t("archive.moves")}`), h("p", { class: "dim small" }, [g.event, g.site, g.date.replace(/\.\?\?/g, ""), g.round !== "-" ? `${t("archive.round")} ${g.round}` : "", g.opening, g.note].filter(Boolean).join(" · ")),
        h("p", { class: "dim small" }, `${t("archive.source")}: ${g.source_name} · ${t("archive.licence")}: `, h("a", { href: g.licence_url, target: "_blank", rel: "noopener noreferrer" }, g.licence)),
        h("p", { class: "dim small" }, g.attribution), g.url ? h("a", { class: "small", href: g.url, target: "_blank", rel: "noopener noreferrer" }, t("archive.original")) : null);
      await open(header, g.moves_uci.split(" ").filter(Boolean));
    };
    const text = h("input", { type: "search", placeholder: t("archive.searchPlaceholder"), "aria-label": t("archive.searchPlaceholder"), value: query.text ?? "", onChange: (e: Event) => { query.text = (e.target as HTMLInputElement).value.trim() || null; void page(true); } });
    const num = (key: "year_min" | "year_max" | "min_elo", ph: string) => h("input", { type: "number", placeholder: ph, "aria-label": ph, value: query[key] ?? "", onChange: (e: Event) => { const v = (e.target as HTMLInputElement).value; query[key] = v === "" ? null : Number(v); void page(true); } });
    const res = h("select", { "aria-label": t("archive.result"), onChange: (e: Event) => { query.result = (e.target as HTMLSelectElement).value || null; void page(true); } },
      h("option", { value: "" }, t("archive.anyResult")), h("option", { value: "1-0" }, "1-0"), h("option", { value: "0-1" }, "0-1"), h("option", { value: "1/2-1/2" }, "½-½"));
    const src = h("select", { "aria-label": t("archive.source"), onChange: (e: Event) => { query.source = (e.target as HTMLSelectElement).value || null; void page(true); } },
      h("option", { value: "" }, t("archive.allSources")), ...sources.map((s) => h("option", { value: s.id }, `${s.name} (${s.games})`)));
    body.append(h("div", { class: "card about-card" }, h("strong", {}, t("archive.aboutTitle")), h("p", { class: "dim" }, t("archive.about")), sources.some((x) => x.id.startsWith("broadcast-")) ? null : h("p", { class: "dim" }, t("archive.aboutMore"))));
    body.append(h("div", { class: "split puzzle-split" },
      h("div", { class: "col" }, h("div", { class: "card col" }, text, h("div", { class: "row" }, num("year_min", t("archive.yearMin")), num("year_max", t("archive.yearMax"))), num("min_elo", t("archive.minElo")), res, src), library(sources)),
      h("div", { class: "card col" }, head, list, more)));
    await page(true);
  };

  /** Fonti installate con licenza, e download dei mesi delle trasmissioni Lichess. */
  const library = (sources: HistSource[]): HTMLElement => {
    const have = new Set(sources.map((s) => s.id));
    const sel = h("select", { "aria-label": t("archive.month") }, ...monthsAvailable().filter((m) => !have.has(`broadcast-${m}`)).map((m) => h("option", { value: m }, m)));
    const bar = h("div", { class: "progress", hidden: true }, h("i", { style: "width:0%" }));
    const dl = h("button", { class: "btn small primary", type: "button", onClick: async () => {
      const month = sel.value; if (!month) return;
      dl.disabled = true; bar.hidden = false; const fill = bar.firstElementChild as HTMLElement;
      const un = await api.onDownloadProgress((p) => { if (p.name === `hist-${month}`) fill.style.width = `${p.total ? Math.min(100, (p.done / p.total) * 100) : 50}%`; });
      try { const r = await api.histDownload(month); toast(t("archive.imported", { month, games: r.games, skipped: r.skipped }), "info"); void home(); }
      catch (e) { toast(errText(e), "error"); dl.disabled = false; bar.hidden = true; } finally { un(); }
    } }, t("archive.download"));
    // Una riga per licenza (non una per mese): la licenza compare una volta sola, i singoli mesi stanno in un elenco a scomparsa.
    const groups = new Map<string, HistSource[]>();
    for (const s of sources) { const k = s.licence_url || s.licence; groups.set(k, [...(groups.get(k) ?? []), s]); }
    const groupName = (g: HistSource[]) => g.every((s) => s.id.startsWith("broadcast-")) ? t("archive.broadcasts") : g.length === 1 ? g[0]!.name : g.map((s) => s.name).join(", ");
    const removable = (s: HistSource) => s.id !== "curated";
    return h("div", { class: "card col" }, h("h3", {}, t("archive.sources")),
      ...[...groups.values()].map((g) => h("div", { class: "col tight" },
        h("strong", {}, `${groupName(g)} · ${t("archive.gamesCount", { n: g.reduce((a, s) => a + s.games, 0) })}`),
        h("span", { class: "dim small" }, `${t("archive.licence")}: `, h("a", { href: g[0]!.licence_url, target: "_blank", rel: "noopener noreferrer" }, g[0]!.licence)),
        g.some(removable) ? h("details", { class: "small" }, h("summary", {}, t("archive.manage", { n: g.length })),
          ...g.filter(removable).map((s) => h("div", { class: "row between" }, h("span", { class: "small" }, `${s.name} · ${s.games}`),
            h("button", { class: "btn small", type: "button", onClick: async () => { try { await api.histRemove(s.id); void home(); } catch (e) { toast(errText(e), "error"); } } }, t("puzzles.remove"))))) : null)),
      h("hr"), h("strong", { class: "small" }, t("archive.addMore")), h("p", { class: "dim small" }, t("archive.broadcastText")), h("div", { class: "row" }, sel, dl), bar);
  };

  // ------------------------------------------------------------ le mie partite
  const mine = async (body: HTMLElement) => {
    const games = await api.gamesList();
    if (!games.length) { body.append(h("div", { class: "empty" }, t("archive.empty"))); return; }
    const label = (g: { result: string; user_is_white: boolean }) => g.result === "1/2-1/2" ? t("play.draw") : g.result === "*" ? t("archive.unfinished") : (g.result === "1-0") === g.user_is_white ? t("archive.win") : t("archive.loss");
    body.append(h("div", { class: "card col" }, ...games.map((g) => h("button", { class: "list-item", type: "button", onClick: () => void open(
      h("div", { class: "card col" }, h("h2", {}, `${label(g)} · ${g.opponent}${g.engine_elo ? ` ${g.engine_elo}` : ""}`), h("p", { class: "dim small" }, `${new Date(g.played_at.replace(" ", "T") + "Z").toLocaleString()} · ${g.time_control}`)),
      g.moves_uci ? g.moves_uci.split(" ") : [], !g.user_is_white) },
      h("span", {}, new Date(g.played_at.replace(" ", "T") + "Z").toLocaleString()), h("span", { class: "badge" }, `${label(g)} · ${g.opponent}`)))));
  };

  await home();
  return { el: root, destroy: () => study?.destroy() };
}
