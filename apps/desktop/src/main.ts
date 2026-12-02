import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { createRecipeEditor, pngPresets, resamplingFilters, type OriginalAction } from "./editor";
import { createImageComparison } from "./comparison";
import "./style.css";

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
  width: number;
  height: number;
  resize?: {
    output_width: number; output_height: number; settings: { resampling: string };
    exif_orientation?: number; applied_orientation?: number;
  };
  copyright?: CopyrightChange;
}
interface Preview {
  id: number;
  source_keys: string[] | null;
  plan: {
    output_root: string;
    performance: {
      max_threads: number; logical_cpus: number; ram_budget_bytes: number;
      total_memory_bytes: number; available_memory_bytes: number; estimated_parallel_inputs: number;
    };
    inputs: { original_action: OriginalAction; estimated_ram_bytes: number; outputs: PlanRow[] }[];
  };
}
interface SourceRow {
  selection_key: string;
  name: string;
  source: string;
  archive_member?: string | null;
}
type SortColumn = "name" | "path";
interface SizeChange {
  delta_bytes: number;
  delta_percent: number | null;
}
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
  size_change?: SizeChange;
  png_output?: { color_type: string; bit_depth: number };
  resize_result?: ResizeResult;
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
  completion: CompletionResult;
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
const comparison = createImageComparison();
const meter = el<HTMLProgressElement>("progress");
const integers = new Intl.NumberFormat("de-DE");
const mib = (bytes: number) => integers.format(Math.ceil(bytes / 1048576)) + " MiB";
const percentages = new Intl.NumberFormat("de-DE", { maximumFractionDigits: 2 });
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
  larger_than_original: "Ausgabe größer als das Original.",
  original_retained: "Ersatz verworfen. Original behalten.",
  incomplete_outputs: "Varianten unvollständig.",
  cancelled: "Auftrag abgebrochen.",
};
let reviewed: Preview | undefined;
let phase: "idle" | "preview" | "export" = "idle";
let picking = false;
let logAvailable = false;
const selectedFiles = new Map<string, string>();
let readingClipboard = false;
let sourceRows: SourceRow[] = [];
const uncheckedSources = new Set<string>();
let sourceMessage: string | undefined;
let sortOrder: { column: SortColumn; ascending: boolean } | undefined;
const collator = new Intl.Collator("de", { numeric: true });
const formatAliases: Record<string, string> = { jpg: "jpeg", jpe: "jpeg", tif: "tiff", heif: "heic" };
let listRequest = Date.now();
let activeListRequest: number | undefined;
let listTimer: number | undefined;

interface LogStatus { path: string | null; error: string | null }
function showLog(status: LogStatus) {
  logAvailable = !!status.path && !status.error;
  button("open-log").disabled = !status.path;
  el("log-path").textContent = [status.path, status.error && "Protokollierung fehlgeschlagen: " + status.error].filter(Boolean).join(" · ");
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
  catch (error) { logUiError(error); notice(String(error)); }
};

function usesEditor() {
  return recipe.value === "editor" || recipe.value === "copyright";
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
  if (actions.sound) labels.push("Ton");
  if (actions.open_folder) labels.push("Ordner öffnen");
  if (actions.clear_list) labels.push("Liste leeren");
  if (actions.end === "quit") labels.push("App beenden");
  if (actions.end === "shutdown") labels.push("PC herunterfahren");
  return labels;
}
function showCompletionSelection() {
  const actions = selectedCompletion();
  el("completion-selection").textContent = completionLabels(actions).join(" · ") || "Keine Aktion";
  const hint = el("completion-end-hint");
  hint.hidden = actions.end === "none";
  hint.textContent = actions.end === "shutdown"
    ? "Nach dem Speichern des Abschlussberichts fordert die App Windows zum Herunterfahren auf."
    : actions.end === "quit" ? "Die App schließt sich nach dem Speichern des Abschlussberichts." : "";
}
function resetCompletionSelection() {
  for (const id of ["completion-sound", "completion-open-folder", "completion-clear-list"]) input(id).checked = false;
  completionEnd.value = "none";
  showCompletionSelection();
}
function controls() {
  const busy = phase !== "idle" || picking;
  el<HTMLFieldSetElement>("settings").disabled = busy;
  el<HTMLFieldSetElement>("editor-settings").disabled = busy;
  el<HTMLFieldSetElement>("source-settings").disabled = busy;
  button("preview").disabled =
    busy || !sourceRows.some(isIncluded) ||
    (recipe.value === "custom" && !input("file").value.trim()) ||
    (usesEditor() && !editor.valid);
  button("run").disabled = busy || !reviewed;
  button("reset").disabled =
    busy || !(selectedFiles.size || input("source").value || input("output").value || input("thread-limit").value || input("ram-limit").value || recipe.value !== "original" ||
      el("content").classList.contains("reported") || completionLabels(selectedCompletion()).length);
  button("cancel").hidden = phase === "idle";
}

function notice(message = "") {
  el("notice").textContent = message;
  el("notice").hidden = !message;
}
function showError(error: unknown) {
  const detail = error as Partial<Failure> | null;
  if (!detail?.message || error instanceof Error) logUiError(error);
  const blocked = detail?.blocked?.map((row) => row.message);
  if (logAvailable && blocked && blocked.length > 3) {
    notice([detail?.message, blocked[0], `Alle ${blocked.length} blockierten Ausgaben stehen im Protokoll.`].join("\n"));
    return;
  }
  notice([detail?.message ?? String(error), ...(blocked ?? [])].join("\n"));
}
function resetView() {
  comparison.close();
  reviewed = undefined;
  table.replaceChildren();
  el("view-title").textContent = "Exportvorschau";
  el("summary").textContent = "Vorschau ausstehend";
  el("count").textContent = "";
  for (const id of ["content", "actions", "base", "performance-preview", "progress", "size-column", "size-totals", "completion-result"]) el(id).hidden = true;
  el("report-path").textContent = "";
  el("completion-status").textContent = "";
  el("content").classList.remove("reported");
  el("empty").hidden = false;
  notice();
  controls();
}
function showSources() {
  const count = selectedFiles.size;
  input("source").hidden = count > 0;
  el("file-selection").hidden = count === 0;
  el("output-hint").textContent = count > 0
    ? "Ohne Zielauswahl liegt „Export“ neben dem ersten Bild. Rezepte mit „Eingabeordner verwenden“ benötigen bei Bildern aus verschiedenen Ordnern einen Zielordner."
    : "Ohne Auswahl wird „Export“ bei der Quelle verwendet. Rezepte mit „Eingabeordner verwenden“ schreiben direkt dort.";
  refreshSourceList();
}
function setSource(path: string) {
  const replaced = selectedFiles.size > 0;
  selectedFiles.clear();
  resetSourceSelection();
  input("source").value = path;
  showSources();
  resetView();
  if (replaced && path) notice("Die neue Quelle ersetzt die bisherige Bildauswahl.");
}
async function selectPaths(paths: string[], allowContainer: boolean) {
  if (!paths.length) return;
  const keys = await invoke<string[] | "container">("classify_sources", { paths });
  if (keys === "container") {
    if (allowContainer) setSource(paths[0]);
    else notice("Bitte im Explorer eine oder mehrere Bilddateien kopieren.");
    return;
  }
  const count = selectedFiles.size;
  if (!count) resetSourceSelection();
  for (const [i, key] of keys.entries()) {
    if (!selectedFiles.has(key)) selectedFiles.set(key, paths[i]);
  }
  if (selectedFiles.size === count) return;
  const replaced = !!input("source").value.trim();
  input("source").value = "";
  showSources();
  resetView();
  if (replaced) notice("Die Bildauswahl ersetzt den bisherigen Ordner- oder ZIP-Auftrag.");
}
async function pick(action: () => Promise<void>) {
  if (phase !== "idle" || picking) return;
  picking = true;
  controls();
  try {
    await action();
  } catch (error) {
    showError(error);
  } finally {
    picking = false;
    controls();
  }
}
function browse(kind: "folder" | "zip" | "file" | "output" | "images") {
  return pick(async () => {
    if (kind === "images") {
      const paths = await open({
        title: "Bilddateien hinzufügen",
        multiple: true,
        filters: [{
          name: "Bilddateien",
          extensions: ["png", "jpg", "jpeg", "jpe", "webp", "tif", "tiff", "heic", "heif", "jxl", "gif"],
        }],
      });
      if (paths) await selectPaths(paths, false);
      return;
    }
    const directory = kind === "folder" || kind === "output";
    const path = await open({
      directory,
      multiple: false,
      title: {
        folder: "Quellordner wählen",
        zip: "ZIP-Archiv wählen",
        file: "Rezeptdatei wählen",
        output: "Zielordner wählen",
      }[kind],
      filters: directory
        ? undefined
        : [
            {
              name: kind === "zip" ? "ZIP-Archiv" : "JSON-Rezept",
              extensions: [kind === "zip" ? "zip" : "json"],
            },
          ],
    });
    if (path) {
      if (kind === "folder" || kind === "zip") setSource(path);
      else {
        input(kind).value = path;
        recipeSettingsChanged();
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
function part(tag: string, text: string, css = "") {
  const node = document.createElement(tag);
  node.textContent = text;
  node.className = css;
  return node;
}

function resetSourceSelection() {
  uncheckedSources.clear();
  sourceFormat.value = "";
}

function isVisible(row: SourceRow) {
  if (!sourceFormat.value) return true;
  const extension = row.name.slice(row.name.lastIndexOf(".") + 1).toLowerCase();
  return (formatAliases[extension] ?? extension) === sourceFormat.value;
}

function isIncluded(row: SourceRow) {
  return !uncheckedSources.has(row.selection_key) && isVisible(row);
}

function updateSourceCounts() {
  const total = sourceRows.length;
  let visible = 0;
  let included = 0;
  for (const row of sourceRows) {
    if (isVisible(row)) {
      visible++;
      if (!uncheckedSources.has(row.selection_key)) included++;
    }
  }
  const count = included + " von " + total + (total === 1 ? " Quelle" : " Quellen") + " ausgewählt";
  el("source-status").textContent = sourceMessage ?? (total
    ? count + (sourceFormat.value ? " · " + visible + " sichtbar" : "")
    : "Keine Bilddateien gefunden.");
  el("source-table").hidden = !visible;
  if (selectedFiles.size) {
    el("selected-files").textContent = included === total
      ? included + (included === 1 ? " Bild ausgewählt" : " Bilder ausgewählt")
      : included + " von " + total + (total === 1 ? " Bild" : " Bildern") + " ausgewählt";
  }
}

function renderSourceRows() {
  const ordered = sourceRows.filter(isVisible);
  if (sortOrder) {
    const { column, ascending } = sortOrder;
    ordered.sort((a, b) => {
      const byName = column === "name" ? collator.compare(a.name, b.name) : 0;
      const order = byName || collator.compare(a.source, b.source) ||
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
    label.append(choice, entry.name);
    row.insertCell().append(label);
    const path = row.insertCell();
    if (entry.archive_member) {
      path.append(part("span", entry.source, "archive-path"), part("span", entry.archive_member, "archive-member"));
    } else {
      path.textContent = entry.source;
    }
    rows.append(row);
  }
  el("source-rows").replaceChildren(rows);
  for (const column of ["name", "path"] as const) {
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

function setSourceRows(rows: SourceRow[], message?: string, error = false) {
  sourceRows = rows;
  sourceMessage = message;
  el("source-status").classList.toggle("error", error);
  updateSourceCounts();
  renderSourceRows();
  controls();
}

function sourceRow(path: string, selection_key: string, archive_member?: string): SourceRow {
  const source = displayPath(path);
  const fullName = archive_member ?? source;
  return { name: fullName.split(/[\\/]/).pop() || fullName, source, selection_key, archive_member };
}

function cancelSourceScan(request: number) {
  if (activeListRequest === undefined) return;
  activeListRequest = undefined;
  void invoke("list_sources", { request, input: "", selection: "original", file: null, output: null })
    .catch(logUiError);
}

function recipeOptions() {
  return {
    selection: usesEditor() ? "editor" : recipe.value,
    file: recipe.value === "custom" ? input("file").value.trim() || null : null,
    draft: usesEditor() ? editor.draft : null,
  };
}

function refreshSourceList(delay = 0) {
  const request = ++listRequest;
  window.clearTimeout(listTimer);
  const path = input("source").value.trim();
  const options = {
    request, input: path, ...recipeOptions(),
    output: input("output").value.trim() || null,
  };
  el("source-list").hidden = !path && !selectedFiles.size;
  if (!path || selectedFiles.size) {
    cancelSourceScan(request);
    setSourceRows(Array.from(selectedFiles, ([key, raw]) => sourceRow(raw, key)));
    return;
  }
  if (usesEditor() && !editor.valid) {
    cancelSourceScan(request);
    setSourceRows([], "Zum Lesen der Quellen bitte die Rezeptangaben vervollständigen.");
    return;
  }
  setSourceRows([], "Quellen werden gelesen …");
  const load = async () => {
    activeListRequest = request;
    try {
      const rows = await invoke<SourceRow[]>("list_sources", options);
      if (request === listRequest) {
        setSourceRows(rows.map(row => ({ ...row, source: displayPath(row.source) })));
      }
    } catch (error) {
      if (request === listRequest) {
        const cause = (error as Partial<Failure> | null)?.message ?? String(error);
        setSourceRows([], "Quellen konnten nicht gelesen werden. " + cause, true);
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
function flag(cell: HTMLElement, label: string, style = "", detail?: string) {
  cell.replaceChildren(part("span", label, "flag " + style));
  if (detail) cell.append(part("span", detail, "detail"));
}
function originalList(items: string[]) {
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
  if (stage === "unwritten") block.append("Nur geplant · ");
  block.append(part("span", "Copyright " + verbs[change.action], "copyright-action"));
  const values = part("div", "", "copyright-values");
  if (change.action === "unchanged" && change.before === change.after) {
    values.append("Vorhanden · ", part("span", change.after, "copyright-before copyright-after"));
  } else {
    values.append(part("span", change.before ?? "Leer", "copyright-before"), " → ", part("span", change.after, "copyright-after"));
  }
  block.append(values);
  if (previous) previous.replaceWith(block);
  else cell.append(block);
}
function showPlan(view: Preview, restrictedContainer: boolean) {
  const base = view.plan.output_root;
  el("base").textContent = "Zielordner · " + displayPath(base);
  el("base").hidden = false;
  const limits = view.plan.performance;
  const concurrency = limits.estimated_parallel_inputs;
  const performance = el("performance-preview");
  performance.textContent = `Geschätzt bis zu ${concurrency} ${concurrency === 1 ? "Bild" : "Bilder"} gleichzeitig · Threadlimit ${limits.max_threads} · RAM-Budget ${mib(limits.ram_budget_bytes)}`;
  performance.title = `${limits.logical_cpus} logische Prozessoren · ${mib(limits.available_memory_bytes)} verfügbar von ${mib(limits.total_memory_bytes)} RAM`;
  performance.hidden = false;
  el("empty").hidden = true;
  el("content").hidden = false;
  const rows = document.createDocumentFragment();
  const actions = new Set<string>();
  const plannedSources: SourceRow[] = [];
  for (const [index, group] of view.plan.inputs.entries()) {
    const first = group.outputs[0];
    if (!restrictedContainer && view.source_keys && first) {
      plannedSources.push(sourceRow(first.source, view.source_keys[index], first.archive_member));
    }
    actions.add(actionNames[group.original_action]);
    for (const p of group.outputs) {
      const tr = document.createElement("tr");
      const names = tr.insertCell();
      names.append(
        part("small", p.archive_member ?? (selectedFiles.size ? displayPath(p.source) : relative(p.source, input("source").value))),
        part("span", relative(p.destination, base), "dest"),
      );
      names.title = [p.source, p.archive_member, p.destination].filter(Boolean).join("\n");
      const presetLabel = pngPresets.get(p.preset);
      if (presetLabel) names.append(part("small", presetLabel, "png-preset"));
      if (p === first) names.append(part("small", "Geschätzter RAM je Quelle · " + mib(group.estimated_ram_bytes), "estimated-ram"));
      if (p.resize) {
        const filter = resamplingFilters.get(p.resize.settings.resampling);
        if (filter) names.append(part("small", "Skalierungsfilter · " + filter, "resize-filter"));
      }
      showCopyright(names, p.copyright, "preview");
      tr.insertCell().textContent =
        (p.resize?.output_width ?? p.width) + " × " + (p.resize?.output_height ?? p.height);
      const status = tr.insertCell();
      if (group.original_action === "replace" && p.destination === p.source)
        flag(status, "Ersetzt Original", "warn");
      else if (p.destination_exists) flag(status, "Ziel belegt", "warn");
      else flag(status, "Geplant");
      if (p.skip_if_larger) status.append(part("span", "Größere Ausgabe überspringen", "detail size-rule"));
      rows.append(tr);
    }
  }
  table.replaceChildren(rows);
  if (!selectedFiles.size) {
    window.clearTimeout(listTimer);
    cancelSourceScan(++listRequest);
    if (!restrictedContainer) setSourceRows(plannedSources);
  }
  const sources = view.plan.inputs.length;
  el("count").textContent =
    sources +
    (sources === 1 ? " Quelle" : " Quellen") +
    " · " +
    table.rows.length +
    (table.rows.length === 1 ? " Ausgabe" : " Ausgaben");
  el("summary").textContent = "Originaldateien · " + [...actions].join(", ");
  if ([...actions].some((a) => a !== actionNames.keep))
    notice("Beim Export gilt für die Originaldateien die Rezeptaktion „" + [...actions].join(", ") + "“.");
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
  el("summary").textContent = "Vorschau wird berechnet …";
  controls();
  try {
    const view = await invoke<Preview>("preview", {
      input: input("source").value.trim(),
      files: selectedFiles.size ? active.map(row => selectedFiles.get(row.selection_key)!) : null,
      includedSources: restrictedContainer ? active.map(row => row.selection_key) : null,
      ...recipeOptions(),
      output: input("output").value.trim() || null,
      performance: { threads: input("thread-limit").valueAsNumber || null, ram_mib: input("ram-limit").valueAsNumber || null },
    });
    showPlan(view, restrictedContainer);
    reviewed = view;
  } catch (error) {
    showError(error);
    if (restrictedContainer) refreshSourceList();
    el("summary").textContent = "Keine ausführbare Vorschau";
  } finally {
    phase = "idle";
    controls();
  }
}
function bytes(value: number) {
  return integers.format(value) + " Byte";
}

function sizeDifference(change: SizeChange) {
  const difference = bytes(Math.abs(change.delta_bytes));
  const percent = change.delta_percent === null ? null : Math.abs(change.delta_percent);
  const amount = percent !== null && percent > 0 && percent < 0.01 ? "< 0,01" :
    percent === null ? null : percentages.format(percent);
  const comparison = amount === null ? difference : difference + " (" + amount + " %)";
  if (change.delta_bytes < 0) return comparison + " Ersparnis";
  if (change.delta_bytes > 0) return comparison + " Zuwachs";
  return comparison;
}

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
      changes.push(`Skaliert ${resize.input_width} × ${resize.input_height} → ${resize.output_width} × ${resize.output_height} px`);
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
  const cell = tr.insertCell(2);
  cell.className = "size-cell";
  const line = part("div", "", "size-flow");
  const original = part("span", bytes(row.plan.input_bytes), "size-input");
  cell.append(line);
  if (row.size_change && row.output_bytes != null) {
    line.append(original, " → ", part("span", bytes(row.output_bytes), "size-output"));
    cell.append(part("div", sizeDifference(row.size_change), "size-change"));
    const change = variantChange(row);
    if (change) tr.cells[0].append(part("div", change, "variant-change"));
    if (row.png_output) {
      const { color_type, bit_depth } = row.png_output;
      const depth = bit_depth + (color_type === "Indexed" ? " Bit je Index" : " Bit je Kanal");
      tr.cells[0].append(part("div", "PNG · " + (pngColorNames[color_type] ?? color_type) + " · " + depth, "png-output"));
    }
  } else {
    line.append("Laut Plan ", original);
    if (row.reason === "larger_than_original" && row.output_bytes != null) {
      cell.append(part("div", "Verworfen · " + bytes(row.output_bytes), "size-candidate"));
    }
  }
}

function showSizeTotals(totals: SizeTotals, written: number) {
  el("total-input").textContent = bytes(totals.input_bytes);
  el("total-output").textContent = bytes(totals.output_bytes);
  el("total-change").textContent = written ? sizeDifference(totals) : "—";
  el("size-count").textContent = written
    ? (written === 1 ? "1 geschriebene Ausgabe" : written + " geschriebene Ausgaben") + " · jede Quelle einmal"
    : "Keine Ausgabe geschrieben.";
  el("size-totals").hidden = false;
}

function showReport(report: Report, id: number) {
  el("view-title").textContent = "Exportergebnis";
  const active = report.performance.peak_active_inputs;
  const performance = el("performance-preview");
  performance.textContent = `Höchstens ${active} ${active === 1 ? "Bild" : "Bilder"} gleichzeitig verarbeitet · Höchste RAM-Reservierung ${mib(report.performance.peak_reserved_bytes)}`;
  performance.removeAttribute("title");
  el("content").classList.add("reported");
  el("size-column").hidden = false;
  let written = 0,
    skipped = 0,
    failed = 0,
    cancelled = 0;
  for (const [i, row] of report.outputs.entries()) {
    const tr = table.rows[i];
    const cell = tr.cells[2];
    if (row.status === "skipped") {
      skipped++;
      flag(cell, "Übersprungen", "warn", reasons[row.reason ?? ""] ?? row.reason);
    } else if (row.status === "error") {
      failed++;
      flag(cell, "Fehler", "bad", row.message);
    } else if (row.status === "cancelled") {
      cancelled++;
      flag(cell, "Abgebrochen", "warn");
    } else {
      written++;
      flag(cell, "Geschrieben", "ok");
    }
    showOutputSizes(tr, row);
    showCopyright(tr.cells[0], row.plan.copyright, row.size_change ? "written" : "unwritten");
    const reason = report.comparison_reasons[i];
    if (reason === null) {
      const { source, destination, archive_member, resize } = row.plan;
      const orientation = (resize?.exif_orientation ?? 1) === 1 ? resize?.applied_orientation ?? 1 : 1;
      const compare = document.createElement("button");
      compare.className = "compare-open";
      compare.textContent = "Bilder vergleichen";
      compare.setAttribute("aria-haspopup", "dialog");
      compare.onclick = () => {
        void comparison.open(id, i, displayPath(source), displayPath(destination), orientation, archive_member);
      };
      tr.cells[0].append(compare);
    } else if (reason && row.size_change) {
      tr.cells[0].append(part("small", reason, "compare-unavailable"));
    }
  }
  showSizeTotals(report.size_totals, written);
  const titles: Record<string, string> = {
    completed: "Export abgeschlossen",
    partial: "Teilweise abgeschlossen",
    error: "Export fehlgeschlagen",
    cancelled: "Export abgebrochen",
  };
  el("summary").textContent =
    (titles[report.status] ?? report.status) +
    " · " +
    [
      written + " geschrieben",
      skipped && skipped + " übersprungen",
      failed && failed + " fehlerhaft",
      cancelled && cancelled + " abgebrochen",
    ]
      .filter(Boolean)
      .join(", ");
  const originals = report.original_actions ?? [];
  originalList(
    originals.length === 0
      ? ["Behalten · Originaldateien wurden beibehalten."]
      : originals.map((item) => {
          const status =
            item.status === "applied"
              ? {
                  keep: "Behalten",
                  replace: "Ersetzt",
                  trash: "Im Papierkorb",
                  delete: "Dauerhaft gelöscht",
                }[item.action]
              : item.status === "retained"
                ? "Original behalten"
                : "Originalaktion fehlgeschlagen";
          return (
            displayPath(item.source) +
            " · " +
            status +
            (item.status === "applied" ? "" : " · " + (reasons[item.reason] ?? item.reason))
          );
        }),
  );
}
function showCompletion(result: CompletionResult, actions: CompletionActions) {
  const messages = [];
  if (result.clear_list) {
    selectedFiles.clear();
    resetSourceSelection();
    input("source").value = "";
    showSources();
    messages.push("Eingabeliste geleert.");
  }
  if (result.error) {
    messages.push(result.error);
  } else if (result.eligible) {
    if (actions.sound) messages.push("Abschlusston abgespielt.");
    if (actions.open_folder) messages.push("Ausgabeordner geöffnet.");
    if (actions.end === "shutdown") messages.push("Herunterfahren angefordert.");
    if (actions.end === "quit") messages.push("Beenden der App angefordert.");
  } else if (completionLabels(actions).length) {
    messages.push("Abschlussaktionen ausgelassen. Die Eingabeliste bleibt erhalten.");
  }
  const status = el("completion-status");
  status.textContent = messages.join(" ");
  status.hidden = !messages.length;
  status.classList.toggle("bad", !!result.error);
  el("report-path").textContent = result.report_path ? displayPath(result.report_path) : "";
  el("report-location").hidden = !result.report_path;
  el("completion-result").hidden = !messages.length && !result.report_path;
}
async function run() {
  if (!reviewed || phase !== "idle") return;
  const id = reviewed.id;
  const actions = selectedCompletion();
  reviewed = undefined;
  phase = "export";
  button("cancel").disabled = false;
  meter.max = table.rows.length;
  meter.value = 0;
  meter.hidden = false;
  notice();
  el("summary").textContent = "Export läuft …";
  controls();
  const progress = new Channel<Progress>();
  let completed = 0;
  progress.onmessage = (event) => {
    if (phase !== "export") return;
    const row = table.rows[event.index - 1];
    if (row && event.status === "started") flag(row.cells[2], "In Arbeit");
    else if (row) {
      const label: Record<string, string> = {
        error: "Fehler",
        skipped: "Übersprungen",
        staged: "Vorbereitet",
      };
      flag(row.cells[2], label[event.status] ?? "Geschrieben");
      meter.value = ++completed;
    }
    el("summary").textContent = completed + " von " + event.total + " Ausgaben abgeschlossen";
  };
  try {
    const report = await invoke<Report>("export", { id, progress, actions });
    showReport(report, id);
    showCompletion(report.completion, actions);
  } catch (error) {
    showError(error);
    el("summary").textContent = "Export fehlgeschlagen";
  } finally {
    phase = "idle";
    meter.hidden = true;
    resetCompletionSelection();
    controls();
  }
}

const editor = createRecipeEditor(() => recipeSettingsChanged(250), pick);

for (const id of ["thread-limit", "ram-limit"]) input(id).addEventListener("input", resetView);

el("completion-options").addEventListener("change", () => {
  showCompletionSelection();
  controls();
});
for (const id of ["source", "file", "output"]) {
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
for (const column of ["name", "path"] as const) {
  button("sort-" + column).onclick = () => {
    sortOrder = { column, ascending: sortOrder?.column !== column || !sortOrder.ascending };
    renderSourceRows();
  };
}
recipe.addEventListener("change", () => {
  el("custom").hidden = recipe.value !== "custom";
  el("recipe-editor").hidden = !usesEditor();
  if (usesEditor()) editor.selectMode(recipe.value === "copyright" ? "copyright" : "editor");
  recipeSettingsChanged();
});
for (const kind of ["folder", "zip", "file", "output"] as const) {
  button(kind === "file" || kind === "output" ? "browse-" + kind : kind).onclick = () => browse(kind);
}
button("add-files").onclick = () => browse("images");
button("clear-files").onclick = () => setSource("");
button("reset").onclick = () => {
  resetCompletionSelection();
  selectedFiles.clear();
  resetSourceSelection();
  sortOrder = undefined;
  for (const id of ["source", "output", "file", "thread-limit", "ram-limit"]) input(id).value = "";
  recipe.value = "original";
  el("custom").hidden = true;
  el("recipe-editor").hidden = true;
  showSources();
  resetView();
  input("source").focus();
};
async function pasteFiles() {
  if (phase !== "idle" || picking || readingClipboard || comparison.visible) return;
  readingClipboard = true;
  try {
    const paths = await invoke<string[]>("clipboard_files");
    if (paths.length) await pick(() => selectPaths(paths, false));
  } catch (error) {
    showError(error);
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
button("run").onclick = run;
button("cancel").onclick = async () => {
  button("cancel").disabled = true;
  try {
    await invoke("cancel");
  } catch (error) {
    showError(error);
    button("cancel").disabled = false;
  }
};
getCurrentWebview()
  .onDragDropEvent(({ payload }) => {
    if (phase !== "idle" || picking || comparison.visible) return;
    el("dropzone").classList.toggle("over", payload.type === "enter" || payload.type === "over");
    if (payload.type !== "drop") return;
    void pick(() => selectPaths(payload.paths, true));
  })
  .catch(showError);
resetCompletionSelection();
controls();
