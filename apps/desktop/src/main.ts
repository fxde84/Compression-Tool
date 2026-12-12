import { editDescription, type PhotoEdit } from "./photo-edit";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { createRecipeEditor, pngPresets, readEditorRecipe, resamplingFilters, type OriginalAction } from "./editor";
import { createDeliveryReview } from "./delivery";
import { createImageComparison } from "./comparison";
import { createProofSheet } from "./proof-sheet";
import { sourceFormat as canonicalSourceFormat } from "./variant-conditions";
import { createVideoBatch } from "./video-batch";
import { createVideoExport } from "./video-export";
import { createMetadataEditor, type Origin } from "./metadata";
import { createAudioExport } from "./audio-export";
import { bytes, compactBytes, mib, sizeDifferenceLabel, type SizeChange } from "./file-size";
import "./style.css";
import "./media-settings.css";
import { addAppHelp } from "./help";
import { checkForUpdate } from "./updates";
import { bindLanguage, diagnostic, initializeLanguage, localizedText, setLocalizedText, t, uiLocale } from "./i18n";

initializeLanguage();

const appearance = document.getElementById("appearance") as HTMLSelectElement;
const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
const appearanceKey = "compression-tool.appearance";
try {
  const saved = localStorage.getItem(appearanceKey);
  if (saved === "dark" || saved === "light") appearance.value = saved;
} catch { /* The system setting also works without access to local storage. */ }

const appbar = document.querySelector<HTMLElement>(".appbar")!;
let nativeAppearance = Promise.resolve();

function applyAppearance() {
  const theme = appearance.value === "dark" || appearance.value === "light" ? appearance.value : null;
  const effective = theme ?? (systemDark.matches ? "dark" : "light");
  document.documentElement.style.colorScheme = effective;
  document.documentElement.dataset.theme = effective;

  // The resolved header colors come from the same CSS palette as the rest of the window.
  const header = getComputedStyle(appbar);
  const channels = (color: string) => color.match(/\d+/g)?.map(Number);
  const colors = { theme, background: channels(header.backgroundColor), text: channels(header.color) };
  nativeAppearance = nativeAppearance.then(() => invoke<void>("set_window_appearance", colors)).catch(logUiError);
}
appearance.addEventListener("change", () => {
  applyAppearance();
  try { localStorage.setItem(appearanceKey, appearance.value); }
  catch { /* Keep the choice active for the current session. */ }
});
systemDark.addEventListener("change", () => {
  if (appearance.value === "system") applyAppearance();
});
applyAppearance();

addAppHelp();

interface CopyrightChange {
  before: string | null;
  after: string;
  action: "added" | "replaced" | "unchanged";
}
interface PlanRow {
  operation: string;
  preset: string;
  input_bytes: number;
  source: string;
  archive_member?: string;
  destination: string;
  destination_exists: boolean;
  skip_if_larger?: boolean;
  max_bytes?: number | null;
  min_quality?: number | null;
  quality?: number | null;
  width: number;
  height: number;
  resize?: {
    output_width: number; output_height: number; settings: { resampling: string; photo_edit?: PhotoEdit };
    exif_orientation?: number; applied_orientation?: number;
    series_crop?: { x: number; y: number; width: number; height: number; padding: number; empty: boolean };
  };
  copyright?: CopyrightChange;
}
interface OmittedVariant {
  source: string;
  archive_member?: string;
  variant_index: number;
  label?: string;
  reasons: string[];
}
interface Preview {
  id: number;
  source_rows: SourceRow[] | null;
  visual_preview_reasons: (string | null)[][];
  plan: {
    output_root: string;
    performance: {
      max_threads: number; logical_cpus: number; ram_budget_bytes: number;
      total_memory_bytes: number; available_memory_bytes: number; estimated_parallel_inputs: number;
    };
    inputs: { original_action: OriginalAction; estimated_ram_bytes: number; outputs: PlanRow[] }[];
    omitted_variants?: OmittedVariant[];
  };
}
interface SourceRow {
  selection_key: string;
  input_bytes: number;
  name: string;
  source: string;
  archive_member?: string | null;
}
const sortColumns = ["name", "path", "size"] as const;
type SortColumn = typeof sortColumns[number];
interface SizeTotals extends SizeChange {
  input_bytes: number;
  output_bytes: number;
}
interface ResizeResult {
  input_width: number;
  input_height: number;
  output_width: number;
  output_height: number;
  input_format: string;
  output_format: string;
  dimensions_changed: boolean;
}
interface ResultRow {
  plan: PlanRow;
  status: string;
  reason?: string;
  message?: string;
  output_bytes?: number | null;
  output_sha256?: string;
  size_change?: SizeChange;
  png_output?: { color_type: string; bit_depth: number };
  resize_result?: ResizeResult;
  byte_limit?: {
    max_bytes: number; min_quality: number; max_quality: number; tested: number;
    smallest_bytes: number; smallest_quality: number; selected_quality?: number | null;
  };
}
interface Original {
  source: string;
  action: OriginalAction;
  status: string;
  reason: string;
}
interface CompletionActions {
  sound: boolean;
  open_folder: boolean;
  clear_list: boolean;
  end: "none" | "quit" | "shutdown";
}
interface CompletionResult {
  report_path: string | null;
  eligible: boolean;
  clear_list: boolean;
  error: string | null;
}
interface Report {
  status: string;
  performance: { peak_active_inputs: number; peak_reserved_bytes: number };
  size_totals: SizeTotals;
  outputs: ResultRow[];
  comparison_reasons: (string | null)[];
  original_actions?: Original[];
  omitted_variants?: OmittedVariant[];
  completion: CompletionResult;
  delivery_manifest?: { Ok: string } | { Err: string } | null;
}
interface Progress {
  index: number;
  total: number;
  status: string;
}
interface Failure {
  message: string;
  blocked?: { source: string; destination: string; message: string }[];
}

const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const input = (id: string) => el<HTMLInputElement>(id);
const button = (id: string) => el<HTMLButtonElement>(id);
const recipe = el<HTMLSelectElement>("recipe");
const sourceFormat = el<HTMLSelectElement>("source-format");
const completionEnd = el<HTMLSelectElement>("completion-end");
const table = el<HTMLTableSectionElement>("rows");
const reviewDelivery = createDeliveryReview();
const comparison = createImageComparison();
const proof = createProofSheet();
type MediaTab = Origin | "metadata";
const mediaTabs: MediaTab[] = ["images", "video", "audio", "metadata"];
let activeTab: MediaTab = "images";
const video = createVideoExport(controls);
const videoBatch = createVideoBatch(controls);
const audio = createAudioExport(controls);
const meter = el<HTMLProgressElement>("progress");
const pngColorNames: Record<string, string> = {
  Indexed: "Palette", Rgba: "RGBA", Rgb: "RGB", Grayscale: "Graustufen", GrayscaleAlpha: "Graustufen mit Alpha",
};
const actionNames: Record<OriginalAction, string> = {
  keep: "Behalten",
  replace: "Ersetzen",
  trash: "Papierkorb",
  delete: "Dauerhaft löschen",
};
const reasons: Record<string, string> = {
  destination_exists: "Ziel bereits belegt.",
  byte_limit_unmet: "Keine getestete Qualitätsstufe hält das Dateigrößenlimit ein.",
  larger_than_original: "Ausgabe größer als das Original.",
  original_retained: "Ersatz verworfen. Original behalten.",
  incomplete_outputs: "Varianten unvollständig.",
  cancelled: "Auftrag abgebrochen.",
};
let reviewed: Preview | undefined;
let phase: "idle" | "preview" | "estimate" | "export" | "delivery" = "idle";
let cancelRecipeRead: (() => void) | undefined;
let picking = false;
let logAvailable = false;
const selectedFiles = new Map<string, SourceRow>();
let readingClipboard = false;
let sourceRows: SourceRow[] = [];
const uncheckedSources = new Set<string>();
let sourceMessage: (() => string) | undefined;
let sortOrder: { column: SortColumn; ascending: boolean } | undefined;
let listRequest = Date.now();
let activeListRequest: number | undefined;
let listTimer: number | undefined;

const metadata = createMetadataEditor(controls);
function syncMetadata() {
  const single = video.selection;
  metadata.sync([
    ...sourceRows.map(row => ({ kind: "images" as const, source: displayPath(row.source), archive_member: row.archive_member, included: isIncluded(row) })),
    ...(single ? [{ source: single.path, included: true }] : videoBatch.metadataSources).map(row => ({ ...row, kind: "video" as const })),
    ...audio.metadataSources.map(row => ({ ...row, kind: "audio" as const })),
  ]);
}

for (const kind of ["images", "video", "audio"] as const) {
  button(kind + "-metadata").onclick = () => {
    showTab("metadata", kind);
    button("tab-metadata").focus();
  };
}

interface LogStatus { path: string | null; error: string | null; version?: string }
function showLog(status: LogStatus) {
  if (status.version) el("app-version").textContent = `Version ${status.version}`;
  logAvailable = !!status.path && !status.error;
  button("open-log").disabled = !status.path;
  setLocalizedText(el("log-path"), () => [status.path, status.error && t("Protokollierung fehlgeschlagen: ") + diagnostic(status.error)].filter(Boolean).join(" · "));
  if (status.error) document.querySelector("details.diagnostics")?.setAttribute("open", "");
}
function logUiError(error: unknown) {
  const message = error instanceof Error ? error.message : String(error);
  void invoke("log_ui_error", { message }).catch(() => {});
}
window.addEventListener("error", event => logUiError(event.message));
window.addEventListener("unhandledrejection", event => logUiError(event.reason));
async function connectLog() {
  try {
    await listen<LogStatus>("diagnostics-error", ({ payload }) => showLog(payload));
    showLog(await invoke<LogStatus>("log_status"));
  } catch (error) {
    showLog({path: null, error: String(error)});
  }
}
void connectLog();
button("open-log").onclick = async () => {
  try { await invoke("open_log_folder"); }
  catch (error) { logUiError(error); notice(() => diagnostic(error)); }
};

let linkedRecipeRequest = 0;
let linkedRecipePath = "";
let linkedRecipeTimer: number | undefined;

function currentRecipeReady() {
  return editor.valid && (recipe.value !== "custom" ||
    (!!linkedRecipePath && linkedRecipePath === input("file").value.trim()));
}

function showRecipeMode() {
  const linked = recipe.value === "custom";
  el("custom").hidden = !linked;
  el("custom-status").hidden = true;
  el("recipe-editor").hidden = linked;
  linkedRecipeRequest++;
  linkedRecipePath = "";
  window.clearTimeout(linkedRecipeTimer);
}

function refreshLinkedRecipe(delay = 0) {
  showRecipeMode();
  const path = input("file").value.trim();
  recipeSettingsChanged();
  if (!path) return;
  const request = linkedRecipeRequest;
  const status = el("custom-status");
  status.hidden = false;
  setLocalizedText(status, () => t("Rezept wird gelesen …"));
  const load = async () => {
    try {
      const loaded = await readEditorRecipe(path);
      if (request !== linkedRecipeRequest) return;
      editor.setFile(path, loaded);
      linkedRecipePath = path;
      el("recipe-editor").hidden = false;
      status.hidden = true;
      recipeSettingsChanged();
    } catch (error) {
      if (request === linkedRecipeRequest) setLocalizedText(status, () => diagnostic(error));
    }
  };
  if (delay) linkedRecipeTimer = window.setTimeout(load, delay);
  else void load();
}
function selectedCompletion(): CompletionActions {
  return {
    sound: input("completion-sound").checked,
    open_folder: input("completion-open-folder").checked,
    clear_list: input("completion-clear-list").checked,
    end: completionEnd.value as CompletionActions["end"],
  };
}
function completionLabels(actions: CompletionActions) {
  const labels = [];
  if (actions.sound) labels.push(t("Ton"));
  if (actions.open_folder) labels.push(t("Ordner öffnen"));
  if (actions.clear_list) labels.push(t("Liste leeren"));
  if (actions.end === "quit") labels.push(t("App beenden"));
  if (actions.end === "shutdown") labels.push(t("PC herunterfahren"));
  return labels;
}
function showCompletionSelection() {
  const actions = selectedCompletion();
  setLocalizedText(el("completion-selection"), () => completionLabels(actions).join(" · ") || t("Keine Aktion"));
  const hint = el("completion-end-hint");
  hint.hidden = actions.end === "none";
  setLocalizedText(hint, () => actions.end === "shutdown"
    ? t("Nach dem Speichern des Abschlussberichts fordert die App Windows zum Herunterfahren auf.")
    : actions.end === "quit" ? t("Die App schließt sich nach dem Speichern des Abschlussberichts.") : "");
}
function resetCompletionSelection() {
  for (const id of ["completion-sound", "completion-open-folder", "completion-clear-list"]) input(id).checked = false;
  completionEnd.value = "none";
  showCompletionSelection();
}
function controls() {
  const busy = phase !== "idle" || picking;
  el("preview-loading").hidden = phase !== "preview";
  el("empty").hidden = phase === "preview" || !el("content").hidden;
  el("estimate-result").classList.toggle("preview-loading", phase === "estimate");
  el<HTMLFieldSetElement>("settings").disabled = busy;
  el<HTMLFieldSetElement>("job-settings").disabled = busy;
  el<HTMLFieldSetElement>("destination-settings").disabled = busy;
  el<HTMLFieldSetElement>("editor-settings").disabled = busy;
  el<HTMLFieldSetElement>("source-settings").disabled = busy;
  button("preview").disabled =
    busy || !sourceRows.some(isIncluded) ||
    !currentRecipeReady();
  button("delivery-check").disabled = button("preview").disabled;
  button("run").disabled = busy || !reviewed;
  button("preview").classList.toggle("primary", !reviewed);
  button("estimate").disabled = busy || !reviewed;
  for (const trial of table.querySelectorAll<HTMLButtonElement>(".trial-open")) trial.disabled = busy || !reviewed;
  const imageJob = input("delivery-save").checked || selectedFiles.size || input("source").value || input("output").value ||
    input("thread-limit").value || input("ram-limit").value || recipe.value !== "original" ||
    el("content").classList.contains("reported") || completionLabels(selectedCompletion()).length;
  const workingTab = phase !== "idle" ? "images" : video.busy || videoBatch.busy ? "video" : audio.busy ? "audio" : metadata.busy ? "metadata" : undefined;
  const occupied = Boolean(workingTab) || picking;
  const hasJob = activeTab === "metadata" ? metadata.hasChanges : activeTab === "images" ? imageJob : activeTab === "audio" ? audio.hasSources : video.hasSources || videoBatch.hasSources;
  button("reset").disabled = occupied || !hasJob;
  button("video-add-files").disabled = button("audio-add-files").disabled = occupied;
  for (const kind of ["images", "video", "audio"] as const) {
    button(kind + "-metadata").disabled = occupied;
  }
  for (const tab of mediaTabs) el("panel-" + tab).inert = workingTab ? workingTab !== tab : picking;
  const activity = el("media-activity");
  activity.hidden = !workingTab || workingTab === activeTab;
  if (!activity.hidden) setLocalizedText(activity, () => t("Ein Auftrag im Bereich „{0}“ läuft.", el("tab-" + workingTab).textContent!.trim()));
  button("cancel").hidden = phase === "idle" || phase === "delivery";
}

function showTab(next: MediaTab, origin?: Origin) {
  activeTab = next;
  if (next === "metadata") {
    metadata.open(origin);
    syncMetadata();
  }
  for (const tab of mediaTabs) {
    const selected = tab === next;
    const control = button("tab-" + tab);
    control.setAttribute("aria-selected", String(selected));
    control.tabIndex = selected ? 0 : -1;
    el("panel-" + tab).hidden = !selected;
  }
  controls();
}

for (const [index, tab] of mediaTabs.entries()) {
  const control = button("tab-" + tab);
  control.onclick = () => showTab(tab);
  control.onkeydown = event => {
    let next: MediaTab;
    switch (event.key) {
      case "ArrowLeft": next = mediaTabs[(index + mediaTabs.length - 1) % mediaTabs.length]; break;
      case "ArrowRight": next = mediaTabs[(index + 1) % mediaTabs.length]; break;
      case "Home": next = mediaTabs[0]; break;
      case "End": next = mediaTabs[mediaTabs.length - 1]; break;
      default: return;
    }
    event.preventDefault();
    showTab(next);
    button("tab-" + next).focus();
  };
}

function notice(message?: () => string) {
  if (message) setLocalizedText(el("notice"), message);
  else el("notice").textContent = "";
  el("notice").hidden = !message;
}
function showError(error: unknown) {
  const detail = error as Partial<Failure> | null;
  if (!detail?.message || error instanceof Error) logUiError(error);
  const blocked = detail?.blocked;
  if (logAvailable && blocked && blocked.length > 3) {
    notice(() => [diagnostic(error), diagnostic(blocked[0].message), t("Alle {0} blockierten Ausgaben stehen im Protokoll.", blocked.length)].join("\n"));
    return;
  }
  notice(() => [diagnostic(error), ...(blocked ?? []).map(row => diagnostic(row.message))].join("\n"));
}
function resetView() {
  comparison.close();
  proof.setJob();
  reviewed = undefined;
  el("size-estimate").hidden = true;
  el("estimate-result").textContent = "";
  table.replaceChildren();
  showOmissions([]);
  setLocalizedText(el("view-title"), () => t("Exportvorschau"));
  setLocalizedText(el("summary"), () => t("Vorschau ausstehend"));
  el("count").textContent = "";
  for (const id of ["content", "actions", "result-details", "base", "performance-preview", "series-crop-preview", "progress", "size-totals", "completion-result"]) el(id).hidden = true;
  el<HTMLDetailsElement>("result-details").open = false;
  el("delivery-saved").hidden = true;
  el("report-path").textContent = "";
  el("completion-status").textContent = "";
  el("content").classList.remove("reported");
  notice();
  controls();
}
function showSources() {
  const count = selectedFiles.size;
  input("source").hidden = count > 0;
  el("file-selection").hidden = count === 0;
  setLocalizedText(el("output-hint"), () => count > 0
    ? t("Standardziel ist „Export“ neben dem ersten Bild, sofern das Rezept kein anderes Ziel vorgibt.")
    : t("Standardziel ist „Export“ bei der Quelle, sofern das Rezept kein anderes Ziel vorgibt."));
  refreshSourceList();
}
function setSource(path: string) {
  const replaced = selectedFiles.size > 0;
  selectedFiles.clear();
  resetSourceSelection();
  input("source").value = path;
  showSources();
  resetView();
  if (replaced && path) notice(() => t("Die neue Quelle ersetzt die bisherige Bildauswahl."));
}
async function selectPaths(paths: string[], allowContainer: boolean) {
  if (!paths.length) return;
  const images = await invoke<Pick<SourceRow, "selection_key" | "input_bytes">[] | "container" | "video" | "audio">("classify_sources", { paths });
  if (images === "audio") {
    showTab("audio");
    el("audio-input-notice").hidden = true;
    audio.open(paths);
    return;
  }
  if (images === "video") {
    showTab("video");
    el("video-input-notice").hidden = true;
    if (videoBatch.hasSources) await videoBatch.open(paths);
    else if (video.hasSources) {
      const additions = paths.filter(path => !video.matches(path));
      if (additions.length) {
        const inspection = videoBatch.open(additions, video.selection);
        if (videoBatch.hasSources) video.reset();
        await inspection;
      } else await video.open(paths[0]);
    } else if (paths.length === 1) await video.open(paths[0]);
    else await videoBatch.open(paths);
    return;
  }
  if (images === "container") {
    if (!allowContainer) throw new Error("Bitte im Explorer einzelne Dateien kopieren.");
    showTab("images");
    setSource(paths[0]);
    return;
  }
  showTab("images");
  const count = selectedFiles.size;
  if (!count) resetSourceSelection();
  for (const [i, { selection_key, input_bytes }] of images.entries()) {
    if (!selectedFiles.has(selection_key)) {
      selectedFiles.set(selection_key, sourceRow(paths[i], selection_key, input_bytes));
    }
  }
  if (selectedFiles.size === count) return;
  const replaced = !!input("source").value.trim();
  input("source").value = "";
  showSources();
  resetView();
  if (replaced) notice(() => t("Die Bildauswahl ersetzt den bisherigen Ordner- oder ZIP-Auftrag."));
}
async function pick(action: () => Promise<void>) {
  if (phase !== "idle" || picking || video.busy || videoBatch.busy || audio.busy || metadata.busy) return;
  picking = true;
  controls();
  try {
    await action();
  } catch (error) {
    inputError(error);
  } finally {
    picking = false;
    if (activeTab === "metadata") syncMetadata();
    controls();
  }
}
function inputError(error: unknown) {
  if (activeTab === "images") { showError(error); return; }
  const notice = el(activeTab + "-input-notice");
  setLocalizedText(notice, () => diagnostic(error));
  notice.hidden = false;
}

const fileFilters = {
  images: { name: "Bilder und ZIP-Archive", extensions: ["png", "jpg", "jpeg", "jpe", "webp", "tif", "tiff", "heic", "heif", "jxl", "gif", "psd", "zip"] },
  video: { name: "Videoaufnahmen", extensions: ["mp4", "mkv"] },
  audio: { name: "Audiodateien", extensions: ["wav", "flac", "mp3", "m4a", "opus", "ogg"] },
};
function browse(kind: "folder" | "file" | "output" | Origin) {
  return pick(async () => {
    if (kind === "images" || kind === "video" || kind === "audio") {
      const filter = { ...fileFilters[kind], name: t(fileFilters[kind].name) };
      const paths = await open({
        title: t("{0} wählen", filter.name),
        multiple: true,
        filters: [filter],
      });
      if (paths) await selectPaths(paths, true);
      return;
    }
    const directory = kind === "folder" || kind === "output";
    const path = await open({
      directory,
      multiple: false,
      title: {
        folder: t("Quellordner wählen"),
        file: t("Rezeptdatei wählen"),
        output: t("Zielordner wählen"),
      }[kind],
      filters: directory ? undefined : [{ name: t("JSON-Rezept"), extensions: ["json"] }],
    });
    if (path) {
      if (kind === "folder") setSource(path);
      else {
        input(kind).value = path;
        input(kind).dispatchEvent(new Event("input"));
      }
    }
  });
}

// Tauri's core returns the canonical Windows root, which may include an extended-path prefix.
function displayPath(path: string) {
  return path.replace(/^\\\\\?\\UNC\\/i, "\\\\").replace(/^\\\\\?\\/, "");
}
function relative(path: string, base: string) {
  const full = displayPath(path);
  const prefix = displayPath(base).replace(/[\\/]+$/, "") + "\\";
  return full.toLowerCase().startsWith(prefix.toLowerCase()) ? full.slice(prefix.length) : full;
}
type Label = string | (() => string);
function part(tag: string, text: Label, css = "") {
  const node = document.createElement(tag);
  if (typeof text === "string") node.textContent = text;
  else setLocalizedText(node, text);
  node.className = css;
  return node;
}

function resetSourceSelection() {
  metadata.forget("images");
  uncheckedSources.clear();
  sourceFormat.value = "";
}

function rowFormat(row: SourceRow) {
  return canonicalSourceFormat(row.name.slice(row.name.lastIndexOf(".") + 1));
}

function isVisible(row: SourceRow) {
  return !sourceFormat.value || rowFormat(row) === sourceFormat.value;
}

function isIncluded(row: SourceRow) {
  return !uncheckedSources.has(row.selection_key) && isVisible(row);
}

function updateSourceCounts() {
  const total = sourceRows.length;
  let visible = 0;
  let included = 0;
  const formats = new Set<string>();
  for (const row of sourceRows) {
    if (isVisible(row)) {
      visible++;
      if (!uncheckedSources.has(row.selection_key)) {
        included++;
        formats.add(rowFormat(row));
      }
    }
  }
  editor.setSelectedFormats(formats);
  const count = () => included + t(" von ") + total + (total === 1 ? t(" Quelle") : t(" Quellen")) + t(" ausgewählt");
  setLocalizedText(el("source-status"), () => sourceMessage?.() ?? (total
    ? count() + (sourceFormat.value ? " · " + visible + t(" sichtbar") : "")
    : t("Keine Bilddateien gefunden.")));
  el("source-table").hidden = !visible;
  if (selectedFiles.size) {
    setLocalizedText(el("selected-files"), () => included === total
      ? included + (included === 1 ? t(" Bild ausgewählt") : t(" Bilder ausgewählt"))
      : included + t(" von ") + total + (total === 1 ? t(" Bild") : t(" Bildern")) + t(" ausgewählt"));
  }
}

function renderSourceRows() {
  const ordered = sourceRows.filter(isVisible);
  if (sortOrder) {
    const { column, ascending } = sortOrder;
    const collator = new Intl.Collator(uiLocale, { numeric: true });
    ordered.sort((a, b) => {
      const byColumn = column === "size" ? a.input_bytes - b.input_bytes
        : column === "name" ? collator.compare(a.name, b.name) : 0;
      const order = byColumn || collator.compare(a.source, b.source) ||
        collator.compare(a.archive_member ?? "", b.archive_member ?? "");
      return ascending ? order : -order;
    });
  }
  const rows = document.createDocumentFragment();
  for (const entry of ordered) {
    const row = document.createElement("tr");
    const choice = document.createElement("input");
    choice.type = "checkbox";
    choice.value = entry.selection_key;
    choice.checked = !uncheckedSources.has(entry.selection_key);
    choice.setAttribute("aria-label", entry.archive_member ?? entry.source);
    const label = document.createElement("label");
    label.className = "source-choice";
    label.title = entry.name;
    label.append(choice, part("span", entry.name));
    row.insertCell().append(label);
    const path = row.insertCell();
    const sourcePath = displayPath(entry.source);
    path.title = entry.archive_member ? sourcePath + "\n" + entry.archive_member : sourcePath;
    if (entry.archive_member) {
      path.append(part("span", sourcePath, "archive-path"), part("span", entry.archive_member, "archive-member"));
    } else {
      path.textContent = sourcePath;
    }
    const size = row.insertCell();
    size.className = "source-bytes";
    bindLanguage(size, () => {
      size.title = bytes(entry.input_bytes);
      size.textContent = compactBytes(entry.input_bytes);
    });
    rows.append(row);
  }
  el("source-rows").replaceChildren(rows);
  for (const column of sortColumns) {
    const control = button("sort-" + column);
    const header = control.closest("th")!;
    if (sortOrder?.column === column) {
      header.setAttribute("aria-sort", sortOrder.ascending ? "ascending" : "descending");
      control.querySelector("span")!.textContent = sortOrder.ascending ? "↑" : "↓";
    } else {
      header.removeAttribute("aria-sort");
      control.querySelector("span")!.textContent = "↕";
    }
  }
}

function setSourceRows(rows: SourceRow[], message?: () => string, error = false) {
  sourceRows = rows;
  if (activeTab === "metadata") syncMetadata();
  sourceMessage = message;
  el("source-status").classList.toggle("error", error);
  updateSourceCounts();
  renderSourceRows();
  controls();
}

function sourceRow(source: string, selection_key: string, input_bytes: number, archive_member?: string): SourceRow {
  const fullName = archive_member ?? source;
  return { name: fullName.split(/[\\/]/).pop() || fullName, source, selection_key, input_bytes, archive_member };
}

function cancelSourceScan(request: number) {
  if (activeListRequest === undefined) return;
  activeListRequest = undefined;
  void invoke("list_sources", { request, input: "", selection: "original", file: null, output: null })
    .catch(logUiError);
}

function recipeOptions() {
  return { selection: "editor", draft: editor.draft };
}

function refreshSourceList(delay = 0) {
  const request = ++listRequest;
  window.clearTimeout(listTimer);
  const path = input("source").value.trim();
  const options = {
    request, input: path, ...(currentRecipeReady() ? recipeOptions() : { selection: "original" }),
    output: input("output").value.trim() || null,
  };
  const hasSources = Boolean(path || selectedFiles.size);
  el("dropzone").classList.toggle("has-sources", hasSources);
  el("source-list").hidden = !hasSources;
  if (!path || selectedFiles.size) {
    cancelSourceScan(request);
    setSourceRows(Array.from(selectedFiles.values()));
    return;
  }
  setSourceRows([], () => t("Quellen werden gelesen …"));
  const load = async () => {
    activeListRequest = request;
    try {
      const rows = await invoke<SourceRow[]>("list_sources", options);
      if (request === listRequest) {
        setSourceRows(rows.map(row => ({ ...row, source: displayPath(row.source) })));
      }
    } catch (error) {
      if (request === listRequest) {
        setSourceRows([], () => t("Quellen konnten nicht gelesen werden. ") + diagnostic(error), true);
      }
    } finally {
      if (activeListRequest === request) activeListRequest = undefined;
    }
  };
  if (delay) listTimer = window.setTimeout(load, delay);
  else void load();
}

function recipeSettingsChanged(delay = 0) {
  resetView();
  if (!selectedFiles.size) refreshSourceList(delay);
}
function flag(cell: HTMLElement, label: string, style = "", detail?: () => string) {
  cell.replaceChildren(part("span", () => t(label), "flag " + style));
  if (detail) cell.append(part("span", detail, "detail"));
}
function originalList(items: (() => string)[]) {
  el("actions").hidden = !items.length;
  el("actions")
    .querySelector("ul")!
    .replaceChildren(...items.map((text) => part("li", text)));
}
function showCopyright(cell: HTMLElement, change: CopyrightChange | undefined, stage: "preview" | "written" | "unwritten") {
  const previous = cell.querySelector(".copyright-change");
  if (!change) {
    previous?.remove();
    return;
  }
  const verbs = stage === "written"
    ? { added: "ergänzt", replaced: "ersetzt", unchanged: "beibehalten" }
    : { added: "ergänzen", replaced: "ersetzen", unchanged: "beibehalten" };
  const block = part("div", "", "copyright-change");
  block.dataset.action = change.action;
  block.dataset.stage = stage;
  if (stage === "unwritten") block.append(localizedText(() => t("Nur geplant · ")));
  block.append(part("span", () => "Copyright " + t(verbs[change.action]), "copyright-action"));
  const values = part("div", "", "copyright-values");
  if (change.action === "unchanged" && change.before === change.after) {
    values.append(localizedText(() => t("Vorhanden · ")), part("span", change.after, "copyright-before copyright-after"));
  } else {
    values.append(part("span", change.before ?? (() => t("Leer")), "copyright-before"), " → ", part("span", change.after, "copyright-after"));
  }
  block.append(values);
  if (previous) previous.replaceWith(block);
  else cell.append(block);
}
function comparisonTarget(p: PlanRow, outputBytes?: number | null) {
  const resize = p.resize;
  return {
    source: displayPath(p.source),
    destination: displayPath(p.destination),
    member: p.archive_member,
    inputBytes: p.input_bytes,
    outputBytes,
    orientation: (resize?.exif_orientation ?? 1) === 1 ? resize?.applied_orientation ?? 1 : 1,
  };
}
function compareButton(css: string, label: string, open: () => void) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = css;
  setLocalizedText(button, () => t(label));
  button.setAttribute("aria-haspopup", "dialog");
  button.setAttribute("aria-controls", "image-comparison");
  button.onclick = open;
  return button;
}
function showOmissions(omissions: OmittedVariant[]) {
  const panel = el<HTMLDetailsElement>("omitted-variants");
  panel.hidden = !omissions.length;
  setLocalizedText(panel.querySelector("summary")!, () => omissions.length === 1
    ? t("1 Variante entfällt") : omissions.length + t(" Varianten entfallen"));
  const rows = document.createDocumentFragment();
  for (const omitted of omissions) {
    const row = document.createElement("li");
    const path = omitted.archive_member ?? (selectedFiles.size
      ? displayPath(omitted.source) : relative(omitted.source, input("source").value));
    const source = part("small", path, "omitted-source");
    source.title = [displayPath(omitted.source), omitted.archive_member].filter(Boolean).join("\n");
    row.append(source, part("strong", () => omitted.label || t("Variante ") + (omitted.variant_index + 1), "omitted-variant"),
      part("span", () => omitted.reasons.map(diagnostic).join(" "), "omitted-reasons"));
    rows.append(row);
  }
  el("omitted-rows").replaceChildren(rows);
}
function offerProof(id: number, outputRoot: string, report?: Report) {
  const sourceRoot = selectedFiles.size ? "" : input("source").value;
  proof.setJob({
    id,
    sourceName: path => sourceRoot ? relative(path, sourceRoot) : displayPath(path),
    outputName: path => relative(path, outputRoot),
    output(index) {
      if (!report) return;
      const row = report.outputs[index];
      if (!row) return;
      const plan = row.plan;
      const reason = report.comparison_reasons[index];
      return {
        pixels: (plan.resize?.output_width ?? plan.width) * (plan.resize?.output_height ?? plan.height),
        reason: reason ?? undefined,
        compare: reason === null ? () => { void comparison.open(comparisonTarget(plan, row.output_bytes), { id, index }); } : undefined,
      };
    },
  });
}
function showPlan(view: Preview, restrictedContainer: boolean) {
  const hasOutputs = view.plan.inputs.length > 0;
  el("size-estimate").hidden = !hasOutputs;
  const base = view.plan.output_root;
  setLocalizedText(el("base"), () => t("Zielordner · ") + displayPath(base));
  el("result-details").hidden = el("base").hidden = false;
  const limits = view.plan.performance;
  const concurrency = limits.estimated_parallel_inputs;
  const performance = el("performance-preview");
  const concurrentImages = () => t(concurrency === 1 ? "{0} Bild" : "{0} Bilder", concurrency);
  setLocalizedText(performance, () => t("Geschätzt bis zu {0} gleichzeitig · Threadlimit {1} · RAM-Budget {2}", concurrentImages(), limits.max_threads, mib(limits.ram_budget_bytes)));
  bindLanguage(performance, () => {
    performance.title = t("{0} logische Prozessoren · {1} verfügbar von {2} RAM", limits.logical_cpus, mib(limits.available_memory_bytes), mib(limits.total_memory_bytes));
  });
  performance.hidden = !hasOutputs;
  el("content").hidden = false;
  table.closest("table")!.hidden = !hasOutputs;
  const rows = document.createDocumentFragment();
  const cropInfo = el("series-crop-preview");
  cropInfo.hidden = true;
  const actions = new Set<OriginalAction>();
  const actionLabels = () => [...actions].map(action => t(actionNames[action])).join(", ");
  for (const [index, group] of view.plan.inputs.entries()) {
    const first = group.outputs[0];
    actions.add(group.original_action);
    for (const [outputIndex, p] of group.outputs.entries()) {
      const tr = document.createElement("tr");
      const names = tr.insertCell();
      names.append(
        part("small", p.archive_member ?? (selectedFiles.size ? displayPath(p.source) : relative(p.source, input("source").value))),
        part("span", relative(p.destination, base), "dest"),
      );
      names.title = [p.source, p.archive_member, p.destination].filter(Boolean).join("\n");
      if (p.operation === "copy_original") names.append(part("small", () => t("Bytegleiche Originalkopie"), "original-copy"));
      const presetLabel = pngPresets.get(p.preset);
      if (presetLabel) names.append(part("small", () => t(presetLabel), "png-preset"));
      if (p.max_bytes != null) {
        const range = p.min_quality === p.quality ? String(p.quality) : p.min_quality + "–" + p.quality;
        names.append(part("small", () => "Limit " + bytes(p.max_bytes!) + t(" · Qualität ") + range, "byte-limit-plan"));
      }
      const technicalDetails: HTMLElement[] = [];
      if (p === first) technicalDetails.push(part("small", () => t("Geschätzter RAM je Quelle · ") + mib(group.estimated_ram_bytes), "estimated-ram"));
      const crop = p.resize?.series_crop;
      if (crop && cropInfo.hidden) {
        const width = crop.width + 2 * crop.padding, height = crop.height + 2 * crop.padding;
        setLocalizedText(cropInfo, () => t("Gemeinsamer Zuschnitt · Motivrahmen {0} × {1} px ab x={2}, y={3} · {4} px Rand je Seite · {5} × {6} px vor dem Skalieren", crop.width, crop.height, crop.x, crop.y, crop.padding, width, height));
        cropInfo.hidden = false;
      }
      if (crop?.empty) names.append(part("small", () => t("Vollständig transparente Quelle · gleicher Serienrahmen"), "series-crop-empty"));
      if (p.resize) {
        const edit = p.resize.settings.photo_edit;
        if (edit) names.append(part("small", () => editDescription(edit), "photo-edit-plan"));
        const filter = resamplingFilters.get(p.resize.settings.resampling);
        if (filter) technicalDetails.push(part("small", () => t("Skalierungsfilter · ") + t(filter), "resize-filter"));
      }
      showCopyright(names, p.copyright, "preview");
      const reason = view.visual_preview_reasons[index][outputIndex];
      if (reason) names.append(part("small", () => diagnostic(reason), "trial-unavailable"));
      else {
        const trial = compareButton("trial-open", "Bildvorschau", () => {
          if (reviewed?.id !== view.id || phase !== "idle" || picking) return;
          void comparison.open(comparisonTarget(p), { id: view.id, inputIndex: index, outputIndex });
        });
        bindLanguage(trial, () => { trial.title = t("Original, Variante und tatsächliche Dateigröße vor dem Export vergleichen"); });
        names.append(trial);
      }
      if (technicalDetails.length) {
        const details = part("details", "", "row-technical-details");
        details.append(part("summary", () => t("Technische Details")), ...technicalDetails);
        names.append(details);
      }
      const meta = tr.insertCell();
      const dimensions = (p.resize?.output_width ?? p.width) + " × " + (p.resize?.output_height ?? p.height);
      const status = part("div", "", "output-status");
      meta.append(part("div", dimensions, "output-dimensions"), status);
      if (group.original_action === "replace" && p.destination === p.source)
        flag(status, "Ersetzt Original", "warn");
      else if (p.destination_exists) flag(status, "Ziel belegt", "warn");
      else flag(status, "Geplant");
      if (p.skip_if_larger && p.operation !== "copy_original") status.append(part("span", () => t("Größere Ausgabe überspringen"), "detail size-rule"));
      rows.append(tr);
    }
  }
  table.replaceChildren(rows);
  if (!selectedFiles.size) {
    window.clearTimeout(listTimer);
    cancelSourceScan(++listRequest);
    if (!restrictedContainer && view.source_rows) setSourceRows(view.source_rows);
  }
  const omissions = view.plan.omitted_variants ?? [];
  showOmissions(omissions);
  if (!hasOutputs && omissions.length) offerProof(view.id, base);
  el<HTMLDetailsElement>("omitted-variants").open = omissions.length > 0;
  const sources = view.source_rows?.length ?? sourceRows.filter(isIncluded).length;
  setLocalizedText(el("count"), () => sources +
    (sources === 1 ? t(" Quelle") : t(" Quellen")) +
    " · " +
    table.rows.length +
    (table.rows.length === 1 ? t(" Ausgabe") : t(" Ausgaben")) +
    (omissions.length ? (omissions.length === 1 ? t(" · 1 entfällt") : " · " + omissions.length + t(" entfallen")) : ""));
  setLocalizedText(el("summary"), () => hasOutputs ? t("Originaldateien · ") + actionLabels()
    : t("Keine Variante erfüllt die Bedingungen für die ausgewählten Bilder."));
  if ([...actions].some((a) => a !== "keep"))
    notice(() => t("Beim Export gilt für die Originaldateien die Rezeptaktion „{0}“.", actionLabels()));
}

async function preview() {
  if (button("preview").disabled) return;
  for (const field of [input("thread-limit"), input("ram-limit")]) {
    if (!field.validity.valid) {
      el<HTMLDetailsElement>("performance-options").open = true;
      field.reportValidity();
      return;
    }
  }
  const active = sourceRows.filter(isIncluded);
  const restrictedContainer = !selectedFiles.size && (sourceFormat.value !== "" || uncheckedSources.size > 0);
  resetView();
  phase = "preview";
  button("cancel").disabled = false;
  el("summary").textContent = "";
  controls();
  try {
    // A linked JSON file may have changed on disk since the last preview.
    // Capture one snapshot for the editor and the plan that export will use.
    if (recipe.value === "custom") {
      const path = input("file").value.trim();
      const loaded = await Promise.race([
        readEditorRecipe(path),
        new Promise<null>(resolve => { cancelRecipeRead = () => resolve(null); }),
      ]);
      cancelRecipeRead = undefined;
      if (loaded === null) {
        setLocalizedText(el("summary"), () => t("Vorschau abgebrochen"));
        return;
      }
      editor.setFile(path, loaded);
    }
    const view = await invoke<Preview>("preview", {
      input: input("source").value.trim(),
      files: selectedFiles.size ? active.map(row => row.source) : null,
      includedSources: restrictedContainer ? active.map(row => row.selection_key) : null,
      ...recipeOptions(),
      output: input("output").value.trim() || null,
      performance: { threads: input("thread-limit").valueAsNumber || null, ram_mib: input("ram-limit").valueAsNumber || null },
    });
    showPlan(view, restrictedContainer);
    reviewed = view.plan.inputs.length ? view : undefined;
    return view;
  } catch (error) {
    showError(error);
    if (restrictedContainer) refreshSourceList();
    setLocalizedText(el("summary"), () => t("Keine ausführbare Vorschau"));
  } finally {
    cancelRecipeRead = undefined;
    phase = "idle";
    controls();
  }
}
button("estimate").onclick = async () => {
  if (!reviewed || phase !== "idle") return;
  const { id } = reviewed;
  phase = "estimate";
  button("cancel").disabled = false;
  const result = el("estimate-result");
  setLocalizedText(result, () => t("Varianten werden zur Größenmessung im Arbeitsspeicher erzeugt …"));
  controls();
  try {
    const estimate = await invoke<{
      sampled_sources: number; total_sources: number; sample_only: boolean; totals: SizeTotals;
    }>("estimate_size", { id });
    if (reviewed?.id !== id) return;
    const { sampled_sources: measured, total_sources: total, totals } = estimate;
    const label = () => measured === total
      ? t("Gemessen für ") + (total === 1 ? t("1 Quelle") : total + t(" Quellen"))
      : (estimate.sample_only ? t("Nur Stichprobe") : t("Hochrechnung")) + " · " + measured + t(" von ") + total + t(" Quellen gemessen");
    const sizes = () => totals.input_bytes
      ? bytes(totals.input_bytes) + " → " + bytes(totals.output_bytes)
      : t("Alle gemessenen Varianten würden übersprungen.");
    setLocalizedText(result, () => label() + ". " + sizes());
    if (totals.input_bytes) result.append(" · ", sizeDifferenceLabel(totals));
  } catch (error) {
    if (reviewed?.id === id) setLocalizedText(result, () => diagnostic(error));
  } finally {
    phase = "idle";
    controls();
  }
};

function formatName(format: string) {
  if (format === "webp") return "WebP";
  if (format === "jpg") return "JPEG";
  return format.toUpperCase();
}

function variantChange(row: ResultRow) {
  const resize = row.resize_result;
  if (resize) {
    const changes: string[] = [];
    if (resize.dimensions_changed) {
      changes.push(t("Skaliert {0} × {1} → {2} × {3} px", resize.input_width, resize.input_height, resize.output_width, resize.output_height));
    }
    const from = formatName(resize.input_format);
    const to = formatName(resize.output_format);
    if (from !== to) changes.push("Format " + from + " → " + to);
    return changes.join(" · ");
  }
  switch (row.plan.operation) {
    case "convert_png_to_webp_lossless":
    case "convert_png_to_webp_lossy": return "Format PNG → WebP";
    case "archive_jpeg_to_jxl": return "Format JPEG → JXL";
    case "restore_jpeg_from_jxl": return "Format JXL → JPEG";
    default: return "";
  }
}

function showOutputSizes(tr: HTMLTableRowElement, row: ResultRow) {
  const sizes = part("div", "", "size-cell");
  const names = tr.cells[0];
  const technicalDetails = names.querySelector(".row-technical-details");
  names.insertBefore(sizes, technicalDetails);
  const line = part("div", "", "size-flow");
  const original = part("span", () => bytes(row.plan.input_bytes), "size-input");
  sizes.append(line);
  if (row.size_change && row.output_bytes != null) {
    line.append(original, " → ", part("span", () => bytes(row.output_bytes!), "size-output"));
    const changeLine = part("div", "", "size-change");
    changeLine.append(sizeDifferenceLabel(row.size_change));
    sizes.append(changeLine);
    const change = variantChange(row);
    if (change) tr.cells[0].append(part("div", () => variantChange(row), "variant-change"));
    if (row.png_output) {
      const { color_type, bit_depth } = row.png_output;
      const depth = () => bit_depth + (color_type === "Indexed" ? t(" Bit je Index") : t(" Bit je Kanal"));
      tr.cells[0].append(part("div", () => "PNG · " + t(pngColorNames[color_type] ?? color_type) + " · " + depth(), "png-output"));
    }
  } else {
    line.append(localizedText(() => t("Laut Plan ")), original);
    if (row.reason === "larger_than_original" && row.output_bytes != null) {
      sizes.append(part("div", () => t("Verworfen · ") + bytes(row.output_bytes!), "size-candidate"));
    }
  }
  const search = row.byte_limit;
  if (search) {
    const outcome = () => search.selected_quality != null ? t("Gewählte Qualität ") + search.selected_quality
      : t("Kleinster Versuch ") + bytes(search.smallest_bytes) + t(" bei Qualität ") + search.smallest_quality;
    const attempts = () => search.tested === 1 ? t("1 Stufe geprüft") : search.tested + t(" Stufen geprüft");
    sizes.append(part("div", () => outcome() + " · " + attempts(), "byte-limit-result"));
  }
}

const compactImageResults = window.matchMedia("(max-width: 900px), (max-height: 680px)");
const sizeTotals = el<HTMLDetailsElement>("size-totals");
compactImageResults.addEventListener("change", ({ matches }) => {
  sizeTotals.open = !matches;
});

function showSizeTotals(totals: SizeTotals, written: number) {
  setLocalizedText(el("total-input"), () => bytes(totals.input_bytes));
  setLocalizedText(el("total-output"), () => bytes(totals.output_bytes));
  el("total-change").replaceChildren(written ? sizeDifferenceLabel(totals) : "—");
  setLocalizedText(el("size-count"), () => written
    ? (written === 1 ? t("1 geschriebene Ausgabe") : written + t(" geschriebene Ausgaben")) + t(" · jede Quelle einmal")
    : t("Keine Ausgabe geschrieben."));
  sizeTotals.open = !compactImageResults.matches;
  sizeTotals.hidden = false;
}

function showReport(report: Report, id: number, outputRoot: string) {
  setLocalizedText(el("view-title"), () => t("Exportergebnis"));
  showOmissions(report.omitted_variants ?? []);
  if (report.outputs.length || report.omitted_variants?.length) offerProof(id, outputRoot, report);
  const active = report.performance.peak_active_inputs;
  const performance = el("performance-preview");
  const activeImages = () => t(active === 1 ? "{0} Bild" : "{0} Bilder", active);
  setLocalizedText(performance, () => t("Höchstens {0} gleichzeitig verarbeitet · Höchste RAM-Reservierung {1}", activeImages(), mib(report.performance.peak_reserved_bytes)));
  bindLanguage(performance, () => performance.removeAttribute("title"));
  el("content").classList.add("reported");
  let written = 0,
    skipped = 0,
    failed = 0,
    cancelled = 0;
  for (const [i, row] of report.outputs.entries()) {
    const tr = table.rows[i];
    const cell = tr.querySelector<HTMLElement>(".output-status")!;
    if (row.status === "skipped") {
      skipped++;
      flag(cell, "Übersprungen", "warn", row.reason ? () => t(reasons[row.reason!] ?? row.reason!) : undefined);
    } else if (row.status === "error") {
      failed++;
      flag(cell, "Fehler", "bad", row.message ? () => diagnostic(row.message) : undefined);
    } else if (row.status === "cancelled") {
      cancelled++;
      flag(cell, "Abgebrochen", "warn");
    } else {
      written++;
      flag(cell, "Geschrieben", "ok");
      if (row.status === "original_copied" && row.output_sha256) {
        const checksum = document.createElement("details");
        checksum.className = "detail";
        checksum.append(part("summary", () => t("SHA-256 geprüft")), part("code", row.output_sha256));
        cell.append(checksum);
      }
    }
    showOutputSizes(tr, row);
    showCopyright(tr.cells[0], row.plan.copyright, row.size_change ? "written" : "unwritten");
    const reason = report.comparison_reasons[i];
    if (reason === null) {
      tr.cells[0].append(compareButton("compare-open", "Bilder vergleichen", () => {
        void comparison.open(comparisonTarget(row.plan, row.output_bytes), { id, index: i });
      }));
    } else if (reason && row.size_change) {
      tr.cells[0].append(part("small", () => diagnostic(reason), "compare-unavailable"));
    }
  }
  showSizeTotals(report.size_totals, written);
  const titles: Record<string, string> = {
    completed: "Export abgeschlossen",
    partial: "Teilweise abgeschlossen",
    error: "Export fehlgeschlagen",
    cancelled: "Export abgebrochen",
  };
  setLocalizedText(el("summary"), () => t(titles[report.status] ?? report.status) +
    " · " +
    [
      written + t(" geschrieben"),
      skipped && skipped + t(" übersprungen"),
      failed && failed + t(" fehlerhaft"),
      cancelled && cancelled + t(" abgebrochen"),
    ]
      .filter(Boolean)
      .join(", "));
  const originals = report.original_actions ?? [];
  originalList(
    originals.length === 0
      ? [() => t("Behalten · Originaldateien wurden beibehalten.")]
      : originals.map((item) => () => {
          const status =
            item.status === "applied"
              ? {
                  keep: t("Behalten"),
                  replace: t("Ersetzt"),
                  trash: t("Im Papierkorb"),
                  delete: t("Dauerhaft gelöscht"),
                }[item.action]
              : item.status === "retained"
                ? t("Original behalten")
                : t("Originalaktion fehlgeschlagen");
          return (
            displayPath(item.source) +
            " · " +
            status +
            (item.status === "applied" ? "" : " · " + t(reasons[item.reason] ?? item.reason))
          );
        }),
  );
}
function showCompletion(result: CompletionResult, actions: CompletionActions) {
  const messages: (() => string)[] = [];
  if (result.clear_list) {
    selectedFiles.clear();
    resetSourceSelection();
    input("source").value = "";
    showSources();
    messages.push(() => t("Eingabeliste geleert."));
  }
  if (result.error) {
    messages.push(() => diagnostic(result.error));
  } else if (result.eligible) {
    if (actions.sound) messages.push(() => t("Abschlusston abgespielt."));
    if (actions.open_folder) messages.push(() => t("Ausgabeordner geöffnet."));
    if (actions.end === "shutdown") messages.push(() => t("Herunterfahren angefordert."));
    if (actions.end === "quit") messages.push(() => t("Beenden der App angefordert."));
  } else if (completionLabels(actions).length) {
    messages.push(() => t("Abschlussaktionen ausgelassen. Die Eingabeliste bleibt erhalten."));
  }
  const status = el("completion-status");
  setLocalizedText(status, () => messages.map(render => render()).join(" "));
  status.hidden = !messages.length;
  status.classList.toggle("bad", !!result.error);
  el("report-path").textContent = result.report_path ? displayPath(result.report_path) : "";
  el("report-location").hidden = !result.report_path;
  el("completion-result").hidden = !messages.length && !result.report_path;
}
async function run() {
  if (!reviewed || phase !== "idle") return;
  const id = reviewed.id;
  const outputRoot = reviewed.plan.output_root;
  const actions = selectedCompletion();
  reviewed = undefined;
  el("size-estimate").hidden = true;
  phase = "export";
  for (const entry of table.querySelectorAll(".trial-open, .trial-unavailable")) entry.remove();
  button("cancel").disabled = false;
  meter.max = table.rows.length;
  meter.value = 0;
  meter.hidden = false;
  notice();
  setLocalizedText(el("summary"), () => t("Export läuft …"));
  controls();
  const progress = new Channel<Progress>();
  let completed = 0;
  progress.onmessage = (event) => {
    if (phase !== "export") return;
    const row = table.rows[event.index - 1];
    if (row && event.status === "started") flag(row.querySelector<HTMLElement>(".output-status")!, "In Arbeit");
    else if (row) {
      const label: Record<string, string> = {
        error: "Fehler",
        skipped: "Übersprungen",
        staged: "Vorbereitet",
      };
      flag(row.querySelector<HTMLElement>(".output-status")!, label[event.status] ?? "Geschrieben");
      meter.value = ++completed;
    }
    setLocalizedText(el("summary"), () => completed + t(" von ") + event.total + t(" Ausgaben abgeschlossen"));
  };
  try {
    const report = await invoke<Report>("export", { id, progress, actions, saveManifest: input("delivery-save").checked });
    showReport(report, id, outputRoot);
    showCompletion(report.completion, actions);
    const saved = report.delivery_manifest;
    if (saved) {
      const status = el("delivery-saved");
      setLocalizedText(status, () => "Ok" in saved ? t("Prüfliste gespeichert · ") + displayPath(saved.Ok) : t("Prüfliste konnte nicht gespeichert werden. ") + diagnostic(saved.Err));
      status.classList.toggle("bad", "Err" in saved);
      status.hidden = false;
    }
  } catch (error) {
    showError(error);
    setLocalizedText(el("summary"), () => t("Export fehlgeschlagen"));
  } finally {
    phase = "idle";
    meter.hidden = true;
    resetCompletionSelection();
    controls();
  }
}

const editor = createRecipeEditor(() => recipeSettingsChanged(250), pick, () => {
  recipe.value = "editor";
  showRecipeMode();
});

for (const id of ["thread-limit", "ram-limit"]) input(id).addEventListener("input", resetView);

input("delivery-save").addEventListener("change", controls);
el("completion-options").addEventListener("change", () => {
  showCompletionSelection();
  controls();
});
input("file").addEventListener("input", () => refreshLinkedRecipe(250));
for (const id of ["source", "output"]) {
  input(id).addEventListener("input", () => {
    if (id === "source") resetSourceSelection();
    recipeSettingsChanged(250);
  });
}
sourceFormat.addEventListener("change", () => {
  updateSourceCounts();
  renderSourceRows();
  resetView();
});
el("source-rows").addEventListener("change", event => {
  const checkbox = event.target;
  if (!(checkbox instanceof HTMLInputElement) || checkbox.type !== "checkbox") return;
  if (checkbox.checked) uncheckedSources.delete(checkbox.value);
  else uncheckedSources.add(checkbox.value);
  updateSourceCounts();
  resetView();
});
for (const column of sortColumns) {
  button("sort-" + column).onclick = () => {
    sortOrder = { column, ascending: sortOrder?.column !== column || !sortOrder.ascending };
    renderSourceRows();
  };
}
recipe.addEventListener("change", () => {
  editor.selectTemplate(recipe.value);
  if (recipe.value === "custom") refreshLinkedRecipe();
  else {
    showRecipeMode();
    recipeSettingsChanged();
  }
});
for (const kind of ["folder", "file", "output"] as const) {
  button(kind === "file" || kind === "output" ? "browse-" + kind : kind).onclick = () => browse(kind);
}
button("add-files").onclick = () => browse("images");
button("video-add-files").onclick = () => browse("video");
button("audio-add-files").onclick = () => browse("audio");
button("clear-files").onclick = () => setSource("");
button("reset").onclick = () => {
  if (activeTab === "metadata") {
    metadata.reset();
    return;
  }
  if (activeTab !== "images") {
    metadata.forget(activeTab);
    if (activeTab === "audio") audio.reset();
    else { video.reset(); videoBatch.reset(); }
    el(activeTab + "-input-notice").hidden = true;
    controls();
    button(activeTab + "-add-files").focus();
    return;
  }
  input("delivery-save").checked = false;
  resetCompletionSelection();
  selectedFiles.clear();
  resetSourceSelection();
  sortOrder = undefined;
  for (const id of ["source", "output", "file", "thread-limit", "ram-limit"]) input(id).value = "";
  recipe.value = "original";
  editor.selectTemplate("original");
  showRecipeMode();
  showSources();
  resetView();
  input("source").focus();
};
function canImportFiles() {
  return phase === "idle" && !picking && !video.busy && !videoBatch.busy && !audio.busy && !metadata.busy && !document.querySelector("dialog[open]");
}
async function pasteFiles() {
  if (readingClipboard || !canImportFiles()) return;
  readingClipboard = true;
  try {
    const paths = await invoke<string[]>("clipboard_files");
    if (paths.length) await pick(() => selectPaths(paths, false));
  } catch (error) {
    inputError(error);
  } finally {
    readingClipboard = false;
  }
}
document.addEventListener("keydown", event => {
  if (!event.ctrlKey || event.shiftKey || event.altKey || event.metaKey || event.key.toLowerCase() !== "v") return;
  // WebView2 can omit the DOM paste event for an Explorer file list, even in a text field.
  if (!(event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement)) event.preventDefault();
  if (!event.repeat) void pasteFiles();
});
document.addEventListener("paste", event => {
  // Keep normal text paste in editable paths. Native Explorer file lists use CF_HDROP.
  const types = event.clipboardData?.types;
  if (types?.includes("text/plain") && !types.includes("Files")) return;
  event.preventDefault();
  void pasteFiles();
});
button("preview").onclick = preview;
button("delivery-check").onclick = async () => {
  const view = await preview();
  if (!view) return;
  phase = "delivery";
  controls();
  try { await reviewDelivery(view.id, resetView); }
  finally { phase = "idle"; controls(); }
};
button("run").onclick = run;
button("cancel").onclick = async () => {
  button("cancel").disabled = true;
  if (cancelRecipeRead) {
    cancelRecipeRead();
    return;
  }
  try {
    await invoke("cancel");
  } catch (error) {
    showError(error);
    button("cancel").disabled = false;
  }
};
getCurrentWebview()
  .onDragDropEvent(({ payload }) => {
    const over = canImportFiles() && (payload.type === "enter" || payload.type === "over");
    for (const tab of mediaTabs) {
      el(tab === "images" ? "dropzone" : "panel-" + tab).classList.toggle("over", tab === activeTab && over);
    }
    if (!canImportFiles()) return;
    if (payload.type !== "drop") return;
    void pick(() => selectPaths(payload.paths, true));
  })
  .catch(showError);
resetCompletionSelection();
showTab("images");
void checkForUpdate();
