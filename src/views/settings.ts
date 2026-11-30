import { applyAccent, applyMode, applyReducedMotion, isHexColor, type Mode } from "../theme";
import { clear, h, toast } from "../dom";
import { api, errText, type BackupFile } from "../api";
import { chooseLanguage, languageOptions } from "../language";
import { language, systemLanguage, t } from "../i18n";
import { getSetting, setSetting } from "../settings";
import type { View } from "./types";

export async function settingsView(): Promise<View> {
  const save = async (k: string, v: string, after?: () => void) => { try { await setSetting(k, v); after?.(); } catch (e) { toast(errText(e), "error"); } };
  const field = (labelKey: string, control: HTMLElement, hint?: string) => h("label", { class: "field" }, h("span", {}, t(labelKey)), control, hint ? h("span", { class: "dim small" }, hint) : null);
  const select = (key: string, fallback: string, options: [string, string][], after?: () => void) =>
    h("select", { onChange: (e: Event) => void save(key, (e.target as HTMLSelectElement).value, after) }, ...options.map(([v, l]) => h("option", { value: v, selected: getSetting(key, fallback) === v }, l)));

  const mode = select("theme_mode", "system", [["system", t("settings.modeSystem")], ["light", t("settings.modeLight")], ["dark", t("settings.modeDark")]], () => applyMode(getSetting("theme_mode", "system") as Mode));
  const accent = h("input", { type: "color", value: getSetting("accent", "#d9a441"), "aria-label": t("settings.accent"), onInput: (e: Event) => { const v = (e.target as HTMLInputElement).value; if (isHexColor(v)) applyAccent(v); }, onChange: (e: Event) => void save("accent", (e.target as HTMLInputElement).value) });
  const reduce = h("input", { type: "checkbox", checked: getSetting("reduce_motion", "0") === "1", onChange: (e: Event) => { const on = (e.target as HTMLInputElement).checked; void save("reduce_motion", on ? "1" : "0", () => applyReducedMotion(on)); } });
  const undo = h("input", { type: "checkbox", checked: getSetting("allow_undo", "1") === "1", onChange: (e: Event) => void save("allow_undo", (e.target as HTMLInputElement).checked ? "1" : "0") });
  const viewMode = select("view_mode", "auto", [["auto", t("settings.viewAuto")], ["2d", t("settings.view2d")]]);
  const quality = select("quality", "auto", [["auto", t("settings.qualityAuto")], ["high", t("settings.qualityHigh")], ["low", t("settings.qualityLow")]]);
  const companion = select("companion", "coach", [["coach", t("companion.tone.coach")], ["friend", t("companion.tone.friend")], ["brief", t("companion.tone.brief")], ["off", t("companion.tone.off")]]);
  const tc = select("default_time_control", "5+0", [["1+0", t("play.tc.bullet")], ["5+0", t("play.tc.blitz")], ["10+0", t("play.tc.rapid")], ["30+0", t("play.tc.classical")], ["unlimited", t("play.tc.unlimited")]]);
  const lang = h("select", { disabled: true }, h("option", { value: language }, language));
  const langNote = h("span", { class: "dim small" }, t("settings.languageHint", { current: language, system: systemLanguage() }));
  void languageOptions().then(({ options, online }) => {
    lang.replaceChildren(...options.map((o) => h("option", { value: o.code, selected: o.code === language }, o.installed ? `${o.name}${o.coverage && o.coverage.translated < o.coverage.total ? ` (${Math.round((o.coverage.translated / o.coverage.total) * 100)}%)` : ""}` : `${o.code} — ${t("language.download")}`)));
    (lang as HTMLSelectElement).disabled = false;
    lang.onchange = () => { const o = options.find((x) => x.code === (lang as HTMLSelectElement).value); if (o) void chooseLanguage(o).catch((e) => toast(t("language.failed", { error: errText(e) }), "error")); };
    langNote.textContent = online ? t("settings.languageOnline") : t("settings.languageOffline");
  });

  const el = h("div", { class: "view" },
    h("div", { class: "page-head" }, h("h1", {}, t("nav.settings"))),
    h("div", { class: "col", style: "max-width:640px" },
      h("section", { class: "card col" }, h("h2", {}, t("settings.appearance")), field("settings.colorMode", mode), field("settings.viewMode", viewMode, t("settings.viewHint")), h("div", { class: "row" }, field("settings.accent", accent)), h("label", { class: "row" }, reduce, h("span", {}, t("settings.reduceMotion"))), field("settings.qualityLabel", quality, t("settings.qualityHint"))),
      h("section", { class: "card col" }, h("h2", {}, t("settings.language")), h("label", { class: "field" }, h("span", {}, t("settings.language")), lang, langNote)),
      h("section", { class: "card col" }, h("h2", {}, t("settings.game")), field("settings.defaultTc", tc), field("companion.tone.label", companion, t("companion.hint")), h("label", { class: "row" }, undo, h("span", {}, t("settings.allowUndo")))),
      backupCard(),
      h("section", { class: "card col" }, h("h2", {}, t("settings.about")), h("p", { class: "dim" }, t("settings.aboutText")))));
  return { el };
}

function backupCard(): HTMLElement {
  const out = h("div", { class: "col" });
  const list = h("div", { class: "col" });
  const fmt = (n: number) => (n > 1048576 ? `${(n / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`);
  const report = async (p: Promise<import("../api").BackupReport>) => {
    try {
      const r = await p;
      const n = Object.values(r.restored).reduce((a, b) => a + b, 0);
      toast(t("backup.restored", { n, themes: r.themes }), "info");
      setTimeout(() => location.reload(), 1200);
    } catch (e) { toast(errText(e), "error"); }
  };
  const restoreBtn = (f: BackupFile) => {
    const b = h("button", { class: "btn small", type: "button" }, t("backup.restore"));
    let armed = false;
    b.onclick = () => {
      if (!armed) { armed = true; b.textContent = t("backup.confirm"); b.classList.add("danger"); setTimeout(() => { armed = false; b.textContent = t("backup.restore"); b.classList.remove("danger"); }, 5000); return; }
      void report(api.backupRestoreSaved(f.name));
    };
    return b;
  };
  const refresh = async () => {
    clear(list);
    const files = await api.backupList().catch(() => [] as BackupFile[]);
    if (!files.length) { list.append(h("p", { class: "dim small" }, t("backup.none"))); return; }
    for (const f of files.slice(0, 6)) list.append(h("div", { class: "row between" }, h("span", { class: "mono small" }, `${f.name} · ${fmt(f.bytes)}`), restoreBtn(f)));
    if (files[0]) list.append(h("p", { class: "dim small" }, t("backup.where", { path: files[0].path.replace(/[^/\\]+$/, "") })));
  };
  const create = h("button", { class: "btn primary", type: "button", onClick: async () => {
    try { const f = await api.backupCreate(); out.textContent = t("backup.created", { name: f.name, size: fmt(f.bytes) }); await refresh(); } catch (e) { toast(errText(e), "error"); }
  } }, t("backup.create"));
  const file = h("input", { type: "file", accept: ".caissora", hidden: true, onChange: async (e: Event) => {
    const f = (e.target as HTMLInputElement).files?.[0]; if (!f) return;
    if (f.size > 256 * 1024 * 1024) { toast(t("backup.tooLarge"), "error"); return; }
    await report(api.backupRestoreBytes(new Uint8Array(await f.arrayBuffer())));
  } });
  const pick = h("button", { class: "btn", type: "button", onClick: () => (file as HTMLInputElement).click() }, t("backup.fromFile"));
  void refresh();
  return h("section", { class: "card col" }, h("h2", {}, t("backup.title")), h("p", { class: "dim" }, t("backup.intro")), h("div", { class: "row" }, create, pick, file), out, list);
}
