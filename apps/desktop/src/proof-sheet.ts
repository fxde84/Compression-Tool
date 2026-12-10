import { bindLanguage, diagnostic, setLocalizedText, t } from "./i18n";
import { invoke } from "@tauri-apps/api/core";
import "./proof-sheet.css";

const pageSize = 12;
// Keep at most one large raster on the sheet alongside the small exports.
const largeImagePixels = 2_000_000;
const statusNames = {
  present: "Vorhanden", omitted: "Bewusst ausgelassen", missing: "Datei fehlt",
  unreadable: "Nicht lesbar", changed: "Datei verändert", skipped: "Beim Export übersprungen",
  error: "Exportfehler", cancelled: "Export abgebrochen",
};
type ProofStatus = keyof typeof statusNames;
interface ProofRow {
  index: number;
  source: string;
  archive_member: string | null;
  variant_index: number;
  label: string | null;
  destination: string | null;
  status: ProofStatus;
  reason: string | null;
  report_index: number | null;
}
interface ProofJob {
  id: number;
  sourceName: (path: string) => string;
  outputName: (path: string) => string;
  output: (index: number) => { pixels: number; compare?: () => void; reason?: string } | undefined;
}
const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
function element<K extends keyof HTMLElementTagNameMap>(tag: K, css: string, value?: string | (() => string)) {
  const node = document.createElement(tag);
  node.className = css;
  if (typeof value === "function") setLocalizedText(node, value);
  else if (value) node.textContent = value;
  return node;
}
function nativeSize(image: HTMLImageElement) {
  image.style.width = image.naturalWidth / window.devicePixelRatio + "px";
  image.style.height = image.naturalHeight / window.devicePixelRatio + "px";
}

export function createProofSheet() {
  const dialog = byId<HTMLDialogElement>("proof-sheet");
  const grid = byId("proof-grid");
  const message = byId("proof-message");
  const page = byId("proof-page");
  const background = byId<HTMLSelectElement>("proof-background");
  const variant = byId<HTMLSelectElement>("proof-variant");
  const filter = byId<HTMLSelectElement>("proof-filter");
  const openButton = byId<HTMLButtonElement>("proof-open");
  const previous = byId<HTMLButtonElement>("proof-prev");
  const next = byId<HTMLButtonElement>("proof-next");
  const back = byId<HTMLButtonElement>("proof-back");
  let job: ProofJob | undefined;
  let offset = 0;
  let generation = 0;
  let resolution: MediaQueryList | undefined;
  let focused: HTMLElement | undefined;
  let releaseLarge: (() => void) | undefined;
  const urls = new Set<string>();

  function watchResolution() {
    resolution?.removeEventListener("change", watchResolution);
    resolution = window.matchMedia("(resolution: " + window.devicePixelRatio + "dppx)");
    resolution.addEventListener("change", watchResolution, { once: true });
    for (const image of grid.querySelectorAll<HTMLImageElement>(".proof-image")) nativeSize(image);
  }
  function detail(card?: HTMLElement) {
    const last = focused;
    focused = card;
    for (const child of grid.querySelectorAll<HTMLElement>(".proof-card")) child.hidden = !!card && child !== card;
    grid.classList.toggle("single", !!card);
    previous.hidden = next.hidden = page.hidden = !!card;
    back.hidden = !card;
    if (card) back.focus();
    else last?.querySelector<HTMLButtonElement>(".proof-compare")?.focus();
  }
  function clearPage() {
    generation++;
    releaseLarge = undefined;
    focused = undefined;
    grid.replaceChildren();
    detail();
    for (const url of urls) URL.revokeObjectURL(url);
    urls.clear();
    grid.setAttribute("aria-busy", "false");
    message.hidden = true;
    message.classList.remove("bad");
  }
  function close() {
    clearPage();
    resolution?.removeEventListener("change", watchResolution);
    resolution = undefined;
    if (dialog.open) dialog.close();
  }
  function render(row: ProofRow, current: ProofJob, token: number) {
    const card = element("article", "proof-card");
    card.dataset.index = String(row.index);
    card.dataset.status = row.status;
    const source = row.archive_member || current.sourceName(row.source);
    const variant = () => row.label || t("Variante ") + (row.variant_index + 1);
    const heading = element("h3", "proof-variant", variant);
    const sourceLabel = element("p", "proof-source", source);
    sourceLabel.title = [row.source, row.archive_member].filter(Boolean).join("\n");
    card.append(heading, sourceLabel);
    if (row.destination) {
      const relativePath = current.outputName(row.destination);
      card.dataset.destination = relativePath;
      const path = element("p", "proof-file", relativePath);
      path.title = row.destination;
      card.append(path);
    }
    const viewport = element("div", "proof-viewport");
    const status = element("span", "proof-status", () => t(statusNames[row.status]));
    const reason = element("p", "proof-reason", () => row.reason ? diagnostic(row.reason) : "");
    card.append(viewport, status, reason);
    grid.append(card);
    if (row.status !== "present" || row.report_index === null) return;
    const output = current.output(row.report_index);
    const large = !output || output.pixels > largeImagePixels;
    const mat = element("div", "proof-mat");
    const compare = element("button", "proof-compare", () => output?.compare ? t("Bilder vergleichen") : t("Einzelansicht"));
    compare.type = "button";
    if (output?.compare) {
      compare.setAttribute("aria-haspopup", "dialog");
      compare.setAttribute("aria-controls", "image-comparison");
    }
    compare.onclick = () => output?.compare ? output.compare() : detail(card);
    if (output?.reason) setLocalizedText(reason, () => diagnostic(output.reason));
    card.append(compare);
    const loadButton = element("button", "proof-load", () => t("Bild in Originalgröße laden"));
    loadButton.type = "button";
    let revision = 0;
    let url = "";
    function unload() {
      revision++;
      mat.replaceChildren();
      viewport.replaceChildren(loadButton);
      viewport.removeAttribute("tabindex");
      compare.hidden = true;
      if (url) {
        URL.revokeObjectURL(url);
        urls.delete(url);
        url = "";
      }
    }
    async function load() {
      if (token !== generation) return;
      if (large) {
        releaseLarge?.();
        releaseLarge = unload;
      }
      const version = ++revision;
      const active = () => token === generation && revision === version;
      const loading = element("span", "proof-loading", () => t("Bild wird geladen …"));
      viewport.replaceChildren(loading);
      try {
        const data = await invoke<ArrayBuffer>("proof_image", { id: current.id, index: row.index });
        if (!active()) return;
        const image = element("img", "proof-image");
        bindLanguage(image, () => { image.alt = source + " · " + variant(); });
        url = URL.createObjectURL(new Blob([data]));
        urls.add(url);
        image.src = url;
        await image.decode();
        if (!active()) return;
        nativeSize(image);
        const dimensions = image.naturalWidth + " × " + image.naturalHeight + " px";
        setLocalizedText(status, () => t(statusNames.present) + " · " + dimensions);
        image.onclick = compare.onclick;
        mat.replaceChildren(image);
        viewport.replaceChildren(mat);
        viewport.tabIndex = 0;
        bindLanguage(viewport, () => { viewport.setAttribute("aria-label", t("Export in Originalgröße · ") + variant()); });
        compare.hidden = false;
      } catch (error) {
        if (!active()) return;
        unload();
        if (large) releaseLarge = undefined;
        viewport.replaceChildren();
        const state = (error as {status?: string} | null)?.status;
        const kind = state === "missing" || state === "changed" ? state : "unreadable";
        card.dataset.status = kind;
        setLocalizedText(status, () => t(statusNames[kind]));
        setLocalizedText(reason, () => diagnostic(error));
      }
    }
    loadButton.onclick = () => void load();
    unload();
    return !large || !releaseLarge ? load : undefined;
  }
  async function showPage(start: number) {
    if (!job) return;
    const current = job;
    clearPage();
    const token = generation;
    offset = start;
    previous.disabled = next.disabled = true;
    grid.setAttribute("aria-busy", "true");
    setLocalizedText(page, () => t("Seite wird geladen …"));
    grid.scrollTop = 0;
    try {
      const result = await invoke<{
        total: number; rows: ProofRow[]; variants: {index: number; label: string | null}[];
      }>("proof_page", {
        id: current.id, offset, limit: pageSize,
        variantIndex: variant.value === "" ? null : Number(variant.value), filter: filter.value,
      });
      if (generation !== token) return;
      if (variant.options.length === 1) {
        for (const entry of result.variants) {
          const option = new Option("", String(entry.index));
          setLocalizedText(option, () => entry.label || t("Variante ") + (entry.index + 1));
          variant.add(option);
        }
      }
      if (offset > 0 && offset >= result.total) {
        await showPage(Math.floor(Math.max(0, result.total - 1) / pageSize) * pageSize);
        return;
      }
      previous.disabled = offset === 0;
      next.disabled = offset + pageSize >= result.total;
      if (!result.total) {
        setLocalizedText(page, () => t("0 Varianten"));
        setLocalizedText(message, () => filter.value === "missing" ? t("Für diese Auswahl fehlen keine Dateien.")
          : filter.value === "omitted" ? t("Für diese Auswahl wurde keine Variante bewusst ausgelassen.")
          : t("Für diese Auswahl gibt es keine Einträge."));
        message.hidden = false;
        return;
      }
      const total = result.total;
      setLocalizedText(page, () => t("Seite ") + (1 + Math.floor(offset / pageSize)) + t(" von ") +
        Math.max(1, Math.ceil(total / pageSize)) + " · " + total + (total === 1 ? t(" Variante") : t(" Varianten")));
      for (const row of result.rows) {
        const load = render(row, current, token);
        if (load) await load();
        if (generation !== token) return;
      }
    } catch (error) {
      if (generation !== token) return;
      setLocalizedText(message, () => t("Prüfbogen konnte nicht geladen werden. ") + diagnostic(error));
      message.classList.add("bad");
      message.hidden = false;
      page.textContent = "";
    } finally {
      if (generation === token) grid.setAttribute("aria-busy", "false");
    }
  }
  openButton.onclick = () => {
    if (!job) return;
    dialog.showModal();
    watchResolution();
    void showPage(0);
  };
  byId("proof-close").onclick = close;
  dialog.oncancel = event => {
    event.preventDefault();
    if (focused) detail();
    else close();
  };
  back.onclick = () => detail();
  previous.onclick = () => void showPage(Math.max(0, offset - pageSize));
  next.onclick = () => void showPage(offset + pageSize);
  byId("proof-refresh").onclick = () => void showPage(offset);
  variant.onchange = filter.onchange = () => void showPage(0);
  background.onchange = () => { grid.dataset.background = background.value; };
  return {
    setJob(value?: ProofJob) {
      close();
      job = value;
      variant.options.length = 1;
      variant.value = "";
      filter.value = "all";
      openButton.hidden = !job;
    },
    get visible() { return dialog.open; },
  };
}
