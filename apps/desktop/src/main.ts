import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import "./style.css";

type Action = "keep" | "replace" | "trash" | "delete";
interface PlanRow {
  source: string;
  archive_member?: string;
  destination: string;
  destination_exists: boolean;
  width: number;
  height: number;
  resize?: { output_width: number; output_height: number };
}
interface Preview {
  id: number;
  plan: { output_root: string; inputs: { original_action: Action; outputs: PlanRow[] }[] };
}
interface ResultRow {
  plan: PlanRow;
  status: string;
  reason?: string;
  message?: string;
}
interface Original {
  source: string;
  action: Action;
  status: string;
  reason: string;
}
interface Report {
  status: string;
  outputs: ResultRow[];
  original_actions?: Original[];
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
const table = el<HTMLTableSectionElement>("rows");
const meter = el<HTMLProgressElement>("progress");
const actionNames: Record<Action, string> = {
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

function controls() {
  const busy = phase !== "idle" || picking;
  el<HTMLFieldSetElement>("settings").disabled = busy;
  button("preview").disabled =
    busy || !input("source").value.trim() || (recipe.value === "custom" && !input("file").value.trim());
  button("run").disabled = busy || !reviewed;
  button("reset").disabled =
    busy || !(input("source").value || input("output").value || recipe.value !== "original");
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
  reviewed = undefined;
  table.replaceChildren();
  el("view-title").textContent = "Exportvorschau";
  el("summary").textContent = "Vorschau ausstehend";
  el("count").textContent = "";
  for (const id of ["content", "actions", "base", "progress"]) el(id).hidden = true;
  el("empty").hidden = false;
  notice();
  controls();
}
function setSource(path: string) {
  input("source").value = path;
  resetView();
}
async function browse(kind: "folder" | "zip" | "file" | "output") {
  if (phase !== "idle" || picking) return;
  picking = true;
  controls();
  try {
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
        resetView();
      }
    }
  } catch (error) {
    showError(error);
  } finally {
    picking = false;
    controls();
  }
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
function showPlan(view: Preview) {
  const base = view.plan.output_root;
  el("base").textContent = "Zielordner · " + displayPath(base);
  el("base").hidden = false;
  el("empty").hidden = true;
  el("content").hidden = false;
  const rows = document.createDocumentFragment();
  const actions = new Set<string>();
  for (const group of view.plan.inputs) {
    actions.add(actionNames[group.original_action]);
    for (const p of group.outputs) {
      const tr = document.createElement("tr");
      const names = tr.insertCell();
      names.append(
        part("small", p.archive_member ?? relative(p.source, input("source").value)),
        part("span", relative(p.destination, base), "dest"),
      );
      names.title = [p.source, p.archive_member, p.destination].filter(Boolean).join("\n");
      tr.insertCell().textContent =
        (p.resize?.output_width ?? p.width) + " × " + (p.resize?.output_height ?? p.height);
      const status = tr.insertCell();
      if (group.original_action === "replace" && p.destination === p.source)
        flag(status, "Ersetzt Original", "warn");
      else if (p.destination_exists) flag(status, "Ziel belegt", "warn");
      else flag(status, "Geplant");
      rows.append(tr);
    }
  }
  table.replaceChildren(rows);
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
  resetView();
  phase = "preview";
  button("cancel").disabled = false;
  el("summary").textContent = "Vorschau wird berechnet …";
  controls();
  try {
    const view = await invoke<Preview>("preview", {
      input: input("source").value.trim(),
      selection: recipe.value,
      file: recipe.value === "custom" ? input("file").value.trim() : null,
      output: input("output").value.trim() || null,
    });
    showPlan(view);
    reviewed = view;
  } catch (error) {
    showError(error);
    el("summary").textContent = "Keine ausführbare Vorschau";
  } finally {
    phase = "idle";
    controls();
  }
}
function showReport(report: Report) {
  el("view-title").textContent = "Exportergebnis";
  let written = 0,
    skipped = 0,
    failed = 0,
    cancelled = 0;
  for (const [i, row] of report.outputs.entries()) {
    const cell = table.rows[i].cells[2];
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
  }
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
async function run() {
  if (!reviewed || phase !== "idle") return;
  const id = reviewed.id;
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
      meter.value = event.index;
    }
    el("summary").textContent = "Ausgabe " + event.index + " von " + event.total;
  };
  try {
    showReport(await invoke<Report>("export", { id, progress }));
  } catch (error) {
    showError(error);
    el("summary").textContent = "Export fehlgeschlagen";
  } finally {
    phase = "idle";
    meter.hidden = true;
    controls();
  }
}

for (const id of ["source", "file", "output"]) input(id).addEventListener("input", resetView);
recipe.addEventListener("change", () => {
  el("custom").hidden = recipe.value !== "custom";
  resetView();
});
for (const kind of ["folder", "zip", "file", "output"] as const) {
  button(kind === "file" || kind === "output" ? "browse-" + kind : kind).onclick = () => browse(kind);
}
button("reset").onclick = () => {
  for (const id of ["source", "output", "file"]) input(id).value = "";
  recipe.value = "original";
  el("custom").hidden = true;
  resetView();
  input("source").focus();
};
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
    if (phase !== "idle" || picking) return;
    el("dropzone").classList.toggle("over", payload.type === "enter" || payload.type === "over");
    if (payload.type !== "drop") return;
    if (payload.paths.length === 1) setSource(payload.paths[0]);
    else {
      resetView();
      notice("Bitte einen einzelnen Ordner oder ein ZIP ablegen.");
    }
  })
  .catch(showError);
controls();
