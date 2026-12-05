// Scelta e caricamento della lingua: inglese incorporato, altre lingue scaricate da GitHub (file `IT.json`)
// e salvate sul dispositivo. Qualsiasi errore di rete lascia l'app utilizzabile in inglese o nelle lingue già installate.
import { api, errText, type LocaleInfo } from "./api";
import { clear, h } from "./dom";
import logo from "./assets/logo.svg";
import { setDictionary, systemLanguage, t } from "./i18n";
import { getSetting, setSetting } from "./settings";

// Lingue incluse nell'app (cartella locales/, file `IT.json`, `FR.json`…): funzionano senza rete e senza download.
const BUNDLED = import.meta.glob("../locales/[A-Z][A-Z].json", { import: "default" }) as Record<string, () => Promise<unknown>>;
const BUNDLED_NAMES = import.meta.glob("../locales/[A-Z][A-Z].json", { eager: true, import: "meta" }) as Record<string, { name?: string }>;
const bundledCode = (path: string) => path.slice(path.lastIndexOf("/") + 1, -5);
const bundledPath = (code: string) => Object.keys(BUNDLED).find((p) => bundledCode(p) === code);

/** Applica la lingua salvata. Restituisce false se non è mai stata scelta (primo avvio). */
export async function applySavedLanguage(): Promise<boolean> {
  const code = getSetting("language", "");
  if (!code) return false;
  await activate(code);
  return true;
}

export async function activate(code: string): Promise<void> {
  if (code === "en") { setDictionary("en", null); return; }
  const path = bundledPath(code);
  if (path) { try { setDictionary(code, (await BUNDLED[path]!()) as never); return; } catch { setDictionary("en", null); return; } }
  try { setDictionary(code, (await api.localesLoad(code)) as never); }
  catch { setDictionary("en", null); } // file mancante o rovinato: inglese
}

export interface Option { code: string; name: string; installed: boolean; coverage?: LocaleInfo["coverage"] }

/** Inglese + lingue installate + lingue disponibili online (se la rete risponde). */
export async function languageOptions(): Promise<{ options: Option[]; online: boolean }> {
  const installed = await api.localesInstalled().catch(() => [] as LocaleInfo[]);
  const bundled: Option[] = Object.entries(BUNDLED_NAMES).map(([p, m]) => ({ code: bundledCode(p), name: m?.name ?? bundledCode(p), installed: true }));
  const options: Option[] = [{ code: "en", name: "English", installed: true }, ...bundled, ...installed.filter((l) => !bundled.some((b) => b.code === l.code)).map((l) => ({ code: l.code, name: l.name, installed: true, coverage: l.coverage }))];
  let online = false;
  try {
    for (const code of await Promise.race([api.localesRemote(), new Promise<string[]>((_, rej) => setTimeout(() => rej(new Error("timeout")), 8000))])) {
      if (!options.some((o) => o.code === code)) options.push({ code, name: code, installed: false });
    }
    online = true;
  } catch { /* offline: restano inglese e lingue installate */ }
  return { options, online };
}

/** Installa (se serve) e seleziona una lingua; poi ricarica l'interfaccia. */
export async function chooseLanguage(o: Option): Promise<void> {
  if (!o.installed) await api.localesInstall(o.code);
  await setSetting("language", o.code);
  location.reload();
}

/** Schermata del primo avvio: sceglie la lingua prima che si disegni il resto dell'app. */
export async function firstRunLanguage(app: HTMLElement): Promise<void> {
  const sys = systemLanguage().toUpperCase();
  const box = h("div", { class: "card col first-run" });
  app.append(h("div", { class: "first-run-wrap" }, box));
  const render = (options: Option[], online: boolean, error = "") => {
    clear(box);
    box.append(h("img", { class: "first-run-logo", src: logo, alt: "", width: 84, height: 84 }), h("h1", {}, "CaissoraChess"), h("h2", {}, t("language.choose")), h("p", { class: "dim" }, online ? t("language.chooseHint") : t("language.offlineHint")));
    if (error) box.append(h("div", { class: "error-box" }, error));
    const list = h("div", { class: "col" });
    const sorted = [...options].sort((a, b) => Number(b.code === sys) - Number(a.code === sys) || Number(a.code !== "en") - Number(b.code !== "en") || a.code.localeCompare(b.code));
    for (const o of sorted) list.append(h("button", { class: o.code === sys ? "btn primary" : "btn", type: "button", onClick: async (e: Event) => {
      const b = e.currentTarget as HTMLButtonElement; b.disabled = true; b.textContent = t("language.downloading");
      try { await chooseLanguage(o); } catch (x) { render(options, online, t("language.failed", { error: errText(x) })); }
    } }, o.installed || o.code === "en" ? o.name : `${o.code} — ${t("language.download")}`));
    box.append(list);
  };
  render([{ code: "en", name: "English", installed: true }], true);
  const { options, online } = await languageOptions();
  render(options, online);
}
