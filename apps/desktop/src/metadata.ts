import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { diagnostic, onLanguageChange, t } from "./i18n";
import { mediaFolder, mediaPathKey } from "./media-paths";
import "./metadata.css";

export type Origin = "images" | "video" | "audio";
interface Source {
  kind: Origin;
  source: string;
  archive_member?: string | null;
  included: boolean;
}
interface Field { id: string; group: string; name: string; value: string; editable: boolean }
interface Inspection { revision: string; fields: Field[] }
interface Draft {
  kind: Origin;
  inspection: Inspection;
  changes: Map<string, string>;
  destination: string;
  saved?: string;
  error?: unknown;
}

const byId = <T extends HTMLElement = HTMLElement>(suffix: string) => document.getElementById("metadata-" + suffix) as T;
const keyOf = (row: Source) => JSON.stringify([row.kind, mediaPathKey(row.source), row.archive_member ?? ""]);
const fileName = (row: Source) => (row.archive_member || row.source).split(/[\\/]/).pop()!;
const pathLabel = (row: Source) => row.source + (row.archive_member ? " › " + row.archive_member : "");
const origins = { images: "Bilder", video: "Video", audio: "Audio" };
const names: Record<string, string> = {
  title: "Titel", xptitle: "Titel", artist: "Interpret", author: "Autor", xpauthor: "Autor",
  creator: "Urheber", xpkeywords: "Schlagwörter", xpcomment: "Kommentar", comment: "Kommentar",
  xpsubject: "Betreff", description: "Beschreibung", imagedescription: "Bildbeschreibung", date: "Datum",
  album: "Album", genre: "Genre", copyright: "Copyright", composer: "Komponist", album_artist: "Albuminterpret",
  track: "Titelnummer", make: "Hersteller", model: "Modell", source: "Quelle",
};
function label(field: Field) {
  const name = field.group === "EXIF" && field.name === "Artist" ? "Urheber" : Object.hasOwn(names, field.name.toLowerCase()) ? names[field.name.toLowerCase()] : undefined;
  return name ? t(name) : field.name;
}

function defaultTarget(row: Source) {
  return mediaFolder(row.source) + fileName(row).replace(/(\.[^.]+)$/, "-meta$1");
}

function node(tag: string, value: string, className = "") {
  const item = document.createElement(tag);
  item.textContent = value;
  item.className = className;
  return item;
}

export function createMetadataEditor(onStateChange: () => void) {
  const origin = byId<HTMLSelectElement>("origin");
  const list = byId("sources");
  const filter = byId<HTMLInputElement>("filter");
  const fields = byId<HTMLFieldSetElement>("fields");
  const destination = byId<HTMLInputElement>("destination");
  const browse = byId<HTMLButtonElement>("browse");
  const action = byId<HTMLButtonElement>("export");
  const undo = byId<HTMLButtonElement>("undo");
  const cancel = byId<HTMLButtonElement>("cancel");
  const reload = byId<HTMLButtonElement>("reload");
  const status = byId("status");
  const drafts = new Map<string, Draft>();
  let sources: Source[] = [];
  let active: Source | undefined;
  let key = "";
  let loading = false;
  let loadError: unknown;
  let phase: "idle" | "browse" | "export" = "idle";
  let request = 0;
  let reader = Promise.resolve();

  function visible() {
    return sources.filter(row => origin.value === "all" || row.kind === origin.value);
  }

  function files() {
    const rows = visible();
    byId("count").textContent = rows.length === sources.length ? String(rows.length) : rows.length + " / " + sources.length;
    byId("empty").hidden = !!rows.length;
    byId("empty").textContent = sources.length ? t("Keine Dateien in diesem Bereich. Wähle „Alle“ für die gemeinsame Liste.") :
      t("Füge Dateien in Bilder, Video oder Audio hinzu. Sie erscheinen hier automatisch.");
    const hadFocus = list.contains(document.activeElement);
    list.replaceChildren(...rows.map((row, index) => {
      const id = keyOf(row);
      const li = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.dataset.origin = row.kind;
      button.setAttribute("aria-current", String(id === key));
      button.tabIndex = id === key ? 0 : -1;
      const draft = drafts.get(id);
      const details = node("span", "", "metadata-source-origin");
      details.append(node("span", t(origins[row.kind])));
      if (draft?.changes.size) details.append(node("span", t(draft.saved ? "Gespeichert" : "Geändert"), "metadata-source-state"));
      button.append(details, node("strong", fileName(row)));
      if (!row.included) button.append(node("small", t("Im Rezept abgewählt")));
      if (row.archive_member) {
        const memberFolder = mediaFolder(row.archive_member);
        if (memberFolder) button.append(node("span", memberFolder, "metadata-source-path"));
      }
      button.append(node("span", row.archive_member ? row.source : mediaFolder(row.source), "metadata-source-path"));
      button.title = pathLabel(row);
      button.onclick = () => { if (key !== id) select(row); };
      button.onkeydown = event => {
        let next: number;
        switch (event.key) {
          case "ArrowUp": next = Math.max(0, index - 1); break;
          case "ArrowDown": next = Math.min(rows.length - 1, index + 1); break;
          case "Home": next = 0; break;
          case "End": next = rows.length - 1; break;
          default: return;
        }
        event.preventDefault();
        select(rows[next]);
        list.querySelector<HTMLButtonElement>('[aria-current="true"]')?.focus();
      };
      li.append(button);
      return li;
    }));
    if (hadFocus) list.querySelector<HTMLButtonElement>('[aria-current="true"]')?.focus({ preventScroll: true });
  }

  function preview() {
    const draft = drafts.get(key);
    destination.title = destination.value.trim();
    byId("filename").textContent = destination.title.split(/[\\/]/).pop() || "";
    const busy = phase !== "idle";
    list.inert = busy;
    fields.disabled = origin.disabled = destination.disabled = browse.disabled = reload.disabled = busy;
    const changes = draft?.inspection.fields.filter(field => draft.changes.has(field.id)) ?? [];
    const panel = byId("preview");
    panel.replaceChildren();
    byId("target").hidden = !draft?.inspection.fields.some(f => f.editable);
    if (!changes.length) panel.append(node("p", t("Noch keine Änderungen."), "metadata-empty-preview"));
    for (const field of changes) {
      const change = node("div", "", "metadata-change");
      const values = node("dl", "");
      const updated = draft!.changes.get(field.id)!;
      values.append(node("dt", t("Bisher")), node("dd", field.value || "—"),
        node("dt", t("Neu")), node("dd", updated || t("Entfernen"), updated ? "metadata-new-value" : "metadata-remove-value"));
      change.append(node("strong", label(field)), node("small", field.group + " · " + field.name), values);
      panel.append(change);
    }
    const blocked = changes.some(f => f.group === "Copyright" && !draft!.changes.get(f.id)?.trim());
    const same = active && mediaPathKey(destination.value.trim()) === mediaPathKey(active.source);
    undo.disabled = busy || !changes.length;
    action.disabled = busy || !changes.length || !destination.value.trim() || Boolean(same) || blocked || !!draft?.saved;
    cancel.hidden = phase !== "export";
    const error = !!draft?.error || !!same || blocked;
    status.toggleAttribute("data-error", error);
    status.dataset.state = phase === "export" ? "progress" : error ? "error" : draft?.saved ? "success" : "";
    status.textContent = phase === "export" ? t("Kopie wird geschrieben und geprüft …") :
      draft?.error ? diagnostic(draft.error) : same ? t("Bitte eine andere Zieldatei wählen.") :
      blocked ? t("Copyright kann nur ersetzt werden.") :
      draft?.saved ? t("Kopie gespeichert.") : "";
  }

  function search() {
    const term = filter.value.trim().toLowerCase();
    for (const item of fields.querySelectorAll("label")) {
      const value = item.querySelector("textarea")?.value ?? "";
      item.hidden = !((item.textContent ?? "") + " " + value).toLowerCase().includes(term);
    }
    for (const section of fields.querySelectorAll("section")) section.hidden = !section.querySelector("label:not([hidden])");
  }

  function edit() {
    const draft = drafts.get(key);
    const data = draft?.inspection.fields ?? [];
    const editable = data.some(field => field.editable);
    destination.value = draft?.destination ?? "";
    byId("tools").hidden = !active;
    byId("name").textContent = active ? fileName(active) : "";
    filter.disabled = !data.length;
    reload.hidden = !active || loading;
    reload.textContent = draft?.changes.size ? t("Verwerfen und neu laden") : t("Neu laden");
    byId("info").textContent = loading ? t("Metadaten werden gelesen …") :
      loadError ? diagnostic(loadError) : !active ? t("Wähle links eine Datei aus.") :
      !editable ? t("Für diese Datei sind keine bearbeitbaren Felder verfügbar.") : "";
    byId("info").toggleAttribute("data-error", !!loadError);
    fields.replaceChildren();
    if (draft) {
      for (const writable of [true, false]) {
        const section = node("section", "");
        section.append(node("h3", writable ? t("Bearbeitbare Felder") : t("Nur lesen")));
        for (const field of data.filter(f => f.editable === writable)) {
          const item = document.createElement("label");
          item.append(node("span", label(field)), node("small", field.group + " · " + field.name));
          if (writable) {
            const input = document.createElement("textarea");
            input.dataset.field = field.id;
            input.maxLength = 16384;
            input.value = draft.changes.get(field.id) ?? field.value;
            const longText = /description|comment|lyrics|synopsis/i.test(field.name) || input.value.length > 80 || input.value.includes("\n");
            input.rows = longText ? 3 : 1;
            item.classList.toggle("changed", draft.changes.has(field.id));
            input.oninput = () => {
              const dirty = draft.changes.size > 0;
              const saved = draft.saved;
              if (input.value === field.value) draft.changes.delete(field.id);
              else draft.changes.set(field.id, input.value);
              item.classList.toggle("changed", draft.changes.has(field.id));
              draft.saved = draft.error = undefined;
              reload.textContent = draft.changes.size ? t("Verwerfen und neu laden") : t("Neu laden");
              if (dirty !== !!draft.changes.size || saved) files();
              preview();
              onStateChange();
            };
            item.append(input);
          } else item.append(node("output", field.value));
          section.append(item);
        }
        if (section.childElementCount > 1) fields.append(section);
      }
    }
    search();
    preview();
  }

  function select(row?: Source, refresh = false) {
    const id = row ? keyOf(row) : "";
    if (!refresh && row && key === id) {
      files();
      return;
    }
    // Keep unsaved drafts across tabs, but avoid caching full tag lists for untouched files.
    if (!drafts.get(key)?.changes.size && active && drafts.get(key)?.destination === defaultTarget(active)) drafts.delete(key);
    const token = ++request;
    active = row;
    key = id;
    filter.value = "";
    loadError = undefined;
    if (refresh) drafts.delete(id);
    loading = !!row && !drafts.has(id);
    files();
    edit();
    fields.parentElement!.scrollTop = 0;
    byId("preview").parentElement!.scrollTop = 0;
    if (!row || !loading) return;
    // Bound image memory and FFprobe processes when rapidly switching rows.
    reader = reader.then(async () => {
      if (token !== request) return;
      const inspection = await invoke<Inspection>("inspect_metadata", { input: row });
      if (token !== request) return;
      drafts.set(id, { inspection, changes: new Map(), kind: row.kind, destination: defaultTarget(row) });
    }).catch(error => {
      if (token === request) loadError = error;
    }).finally(() => {
      if (token === request) { loading = false; edit(); }
    });
  }

  function choose() {
    const rows = visible();
    select(rows.find(row => keyOf(row) === key) ?? rows.find(row => row.included) ?? rows[0]);
    list.querySelector('[aria-current="true"]')?.scrollIntoView({ block: "nearest" });
  }
  origin.onchange = choose;
  filter.oninput = search;
  destination.oninput = () => {
    const draft = drafts.get(key)!;
    const saved = draft.saved;
    draft.destination = destination.value;
    draft.saved = draft.error = undefined;
    preview();
    if (saved) files();
  };
  undo.onclick = () => {
    const draft = drafts.get(key)!;
    draft.changes.clear();
    draft.saved = draft.error = undefined;
    files(); edit(); onStateChange();
  };
  reload.onclick = () => { select(active, true); onStateChange(); };
  function setPhase(next: typeof phase) {
    phase = next;
    preview();
    onStateChange();
  }
  browse.onclick = async () => {
    const draft = drafts.get(key)!;
    const ext = fileName(active!).split(".").pop()!;
    setPhase("browse");
    try {
      const path = await save({ title: t("Zieldatei wählen"), defaultPath: draft.destination, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
      if (path) { destination.value = path; destination.dispatchEvent(new Event("input")); }
    } catch (error) { draft.error = error; }
    finally { setPhase("idle"); }
  };
  cancel.onclick = async () => {
    const draft = drafts.get(key)!;
    try { await invoke("cancel"); }
    catch (error) { draft.error = error; preview(); }
  };
  action.onclick = async () => {
    const draft = drafts.get(key)!;
    draft.error = undefined;
    setPhase("export");
    try {
      await invoke("export_metadata", { job: { input: active, revision: draft.inspection.revision,
        changes: Object.fromEntries(draft.changes), destination: draft.destination.trim() } });
      draft.saved = draft.destination.trim();
      files();
    } catch (error) { draft.error = error; }
    finally { setPhase("idle"); }
  };
  onLanguageChange(() => { files(); edit(); });
  edit();
  return {
    get busy() { return phase !== "idle"; },
    get hasChanges() { return [...drafts.values()].some(draft => draft.changes.size > 0); },
    open(kind?: Origin) { if (phase === "idle") origin.value = kind ?? "all"; },
    sync(rows: Source[]) {
      if (phase !== "idle") return;
      sources = rows;
      choose();
    },
    forget(kind: Origin) {
      for (const [id, draft] of drafts) if (draft.kind === kind) drafts.delete(id);
      if (active?.kind === kind) { ++request; key = ""; active = undefined; loading = false; loadError = undefined; }
    },
    reset() {
      drafts.clear();
      select(active, true);
      onStateChange();
    },
  };
}
