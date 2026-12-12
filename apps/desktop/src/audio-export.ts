import { diagnostic, setLocalizedText, t } from "./i18n";
import { Channel, invoke } from "@tauri-apps/api/core";
import { sep } from "@tauri-apps/api/path";
import { open, save } from "@tauri-apps/plugin-dialog";
import { additionalMediaPaths, mediaFolder } from "./media-paths";
import { bytes, formatNumber, sizeDifferenceLabel } from "./file-size";

interface PreviewRow {
  destination: string;
  source?: { codec: string; channels: number; sample_rate: number; duration_seconds: number; input_bytes: number };
  output_sample_rate?: number;
  destination_exists?: boolean;
  error?: string;
}

interface ExportRow {
  index: number;
  error?: string;
  report?: {
    status: "written" | "cancelled" | "skipped_existing";
    input_bytes: number;
    output_bytes: number | null;
    saved_bytes: number | null;
    saved_percent: number | null;
  };
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const filename = (path: string) => path.slice(mediaFolder(path).length);
function addDetail(item: HTMLElement, text: string | (() => string), error = false) {
  const line = document.createElement("small");
  if (typeof text === "function") setLocalizedText(line, text);
  else line.textContent = text;
  line.toggleAttribute("data-error", error);
  item.append(line);
  return line;
}
const profileNotes: Record<string, string> = {
  flac: "Speichert den Ton verlustfrei. Unterstützt PCM (z. B. WAV), FLAC und Apple Lossless (ALAC) mit ganzzahligen Abtastwerten bis 24 Bit.",
  mp3: "Für Mono und Stereo. Eine niedrigere Bitrate spart Platz, kann aber hörbare Details kosten.",
  m4a: "Speichert AAC-Ton als M4A-Datei. Eine niedrigere Bitrate spart Platz, kann aber hörbare Details kosten.",
  opus: "Speichert Opus-Ton mit 48 kHz. Eine niedrigere Bitrate spart Platz, kann aber hörbare Details kosten.",
  wav: "Speichert den Ton unkomprimiert als PCM. Eine WAV-Datei kann deshalb deutlich größer als die Quelle werden.",
};

export function createAudioExport(onStateChange: () => void) {
  const panel = byId("audio-export");
  const settings = byId<HTMLFieldSetElement>("audio-settings");
  const profile = byId<HTMLSelectElement>("audio-profile");
  const bitrate = byId<HTMLSelectElement>("audio-bitrate");
  const destination = byId<HTMLInputElement>("audio-destination");
  const browse = byId<HTMLButtonElement>("audio-browse-output");
  const action = byId<HTMLButtonElement>("audio-action");
  const cancel = byId<HTMLButtonElement>("audio-cancel");
  const status = byId("audio-status");
  const list = byId("audio-rows");
  const resultList = byId("audio-results");
  const paths: string[] = [];
  const excluded = new Set<string>();
  const selected = () => paths.filter(path => !excluded.has(path));
  let rows: PreviewRow[] = [];
  let planId: number | undefined;
  let phase: "idle" | "browse" | "plan" | "run" = "idle";
  const lossy = () => ["mp3", "m4a", "opus"].includes(profile.value);

  function message(text: () => string = () => "", error = false) {
    setLocalizedText(status, text);
    status.toggleAttribute("data-error", error);
    status.hidden = !status.textContent;
  }
  function controls() {
    settings.disabled = phase !== "idle";
    for (const include of list.querySelectorAll<HTMLInputElement>("input")) include.disabled = settings.disabled;
    byId<HTMLFieldSetElement>("audio-destination-settings").disabled = settings.disabled;
    browse.disabled = !profile.value;
    cancel.hidden = phase !== "plan" && phase !== "run";
    status.classList.toggle("preview-loading", phase === "plan");
    byId("audio-progress").hidden = phase !== "run";
    setLocalizedText(action, () => planId === undefined ? t("Export prüfen") : t("Export starten"));
    action.disabled = phase !== "idle" || excluded.size === paths.length || !profile.value || !destination.value.trim() ||
      (paths.length === 1 && !destination.value.toLowerCase().endsWith("." + profile.value));
    onStateChange();
  }
  function renderRows(results: ExportRow[] = [], cancelled = false) {
    const exported = new Map(results.map(row => [row.index, row]));
    const resultItems = document.createDocumentFragment();
    let selectedIndex = 0;
    const items = paths.map((path, index) => {
      const item = document.createElement("li");
      const name = document.createElement("strong");
      name.textContent = filename(path);
      name.title = path;
      const label = document.createElement("label");
      label.className = "audio-source-row";
      const include = document.createElement("input");
      include.type = "checkbox";
      include.checked = !excluded.has(path);
      include.onchange = () => {
        if (include.checked) excluded.delete(path);
        else excluded.add(path);
        settingsChanged();
        list.querySelectorAll<HTMLInputElement>("input")[index]?.focus();
      };
      label.append(include, name);
      item.append(label);
      if (!rows.length) return item;
      const outputItem = document.createElement("li");
      outputItem.append(name.cloneNode(true));
      resultItems.append(outputItem);
      if (!include.checked) {
        addDetail(outputItem, () => t("Ausgelassen"));
        return item;
      }
      const exportIndex = selectedIndex++;
      const row = rows[exportIndex];
      if (!row) return item;
      if (row.source) {
        const source = row.source;
        addDetail(item, () => [source.codec.toUpperCase(), formatNumber(source.sample_rate) + " Hz", source.channels === 1 ? "Mono" : source.channels + t(" Kanäle"),
          formatNumber(source.duration_seconds) + " s", bytes(source.input_bytes)].join(" · "));
        const outputRate = row.output_sample_rate;
        if (outputRate && outputRate !== source.sample_rate) {
          addDetail(outputItem, () => t("Ausgabe mit ") + formatNumber(outputRate) + " Hz");
        }
      }
      addDetail(outputItem, row.destination);
      const result = exported.get(exportIndex);
      const report = result?.report;
      const error = row.error || result?.error;
      if (error) addDetail(outputItem, () => diagnostic(error), true);
      else if (row.destination_exists || report?.status === "skipped_existing") addDetail(outputItem, () => t("Übersprungen · Zieldatei existiert bereits."));
      else if (report?.status === "written" && report.output_bytes !== null && report.saved_bytes !== null) {
        const outputBytes = report.output_bytes;
        const sizes = addDetail(outputItem, () => bytes(report.input_bytes) + " → " + bytes(outputBytes) + " · ");
        sizes.append(sizeDifferenceLabel({ delta_bytes: -report.saved_bytes, delta_percent: report.saved_percent }));
      } else if (cancelled || report?.status === "cancelled") addDetail(outputItem, () => t("Abgebrochen"));
      else addDetail(outputItem, () => t("Bereit zum Export"));
      return item;
    });
    list.replaceChildren(...items);
    resultList.replaceChildren(resultItems);
  }
  function settingsChanged() {
    planId = undefined;
    rows = [];
    byId("audio-bitrate-field").hidden = !lossy();
    byId("audio-format-details").hidden = !profile.value;
    setLocalizedText(byId("audio-format"), () => profile.value
      ? t(profileNotes[profile.value]) + t(" Tags, Cover und Kapitel werden ausgelassen.") : "");
    renderRows();
    if (paths.length === 1 && profile.value && destination.value &&
        !destination.value.toLowerCase().endsWith("." + profile.value)) {
      message(() => t("Für dieses Format muss die Zieldatei auf .") + profile.value + t(" enden."), true);
    } else message();
    controls();
  }
  profile.onchange = () => {
    if (paths.length === 1 && destination.value) {
      destination.value = destination.value.replace(/\.(flac|mp3|m4a|opus|wav)$/i, "") + "." + profile.value;
    }
    settingsChanged();
  };
  bitrate.onchange = destination.oninput = settingsChanged;
  browse.onclick = async () => {
    phase = "browse";
    controls();
    try {
      const path = paths.length === 1
        ? await save({ title: t("Audio-Zieldatei wählen"), defaultPath: destination.value,
          filters: [{ name: profile.value.toUpperCase(), extensions: [profile.value] }] })
        : await open({ title: t("Audio-Zielordner wählen"), directory: true });
      if (path) {
        destination.value = path;
        settingsChanged();
      }
    } catch (error) { message(() => diagnostic(error), true); }
    finally { phase = "idle"; controls(); }
  };
  cancel.onclick = async () => {
    cancel.disabled = true;
    message(() => t("Verarbeitung wird abgebrochen …"));
    try { await invoke("cancel"); }
    catch (error) { message(() => diagnostic(error), true); cancel.disabled = false; }
  };
  action.onclick = async () => {
    if (action.disabled || phase !== "idle") return;
    const active = selected();
    cancel.disabled = false;
    const id = planId;
    planId = undefined;
    phase = id === undefined ? "plan" : "run";
    controls();
    try {
      if (id === undefined) {
        message(() => t("Quellen und Ziele werden geprüft …"));
        // The native single-file API expects a filename, including when only one batch row is checked.
        const target = paths.length > 1 && active.length === 1
          ? destination.value.replace(/[\\/]+$/, "") + sep() + filename(active[0]).replace(/\.[^.]+$/, "") + "." + profile.value
          : destination.value;
        const preview = await invoke<{ id: number; ready: number; rows: PreviewRow[] }>("plan_audio", {
          paths: active, destination: target, format: profile.value,
          bitrateKbps: lossy() ? Number(bitrate.value) : null,
        });
        rows = preview.rows;
        renderRows();
        if (preview.ready) planId = preview.id;
        message(() => t("{0} von {1} für den Export bereit.", preview.ready, active.length), preview.ready === 0);
      } else {
        const progress = new Channel<number>();
        progress.onmessage = index => message(() => t("Wird exportiert · ") + filename(active[index]));
        const result = await invoke<{ rows: ExportRow[]; cancelled: boolean }>("export_audio", { id, progress });
        renderRows(result.rows, result.cancelled);
        const written = result.rows.filter(row => row.report?.status === "written").length;
        const skipped = rows.filter(row => row.destination_exists).length +
          result.rows.filter(row => row.report?.status === "skipped_existing").length;
        const errors = [...rows, ...result.rows].filter(row => row.error).length;
        message(() => [result.cancelled ? t("Abgebrochen") : "", written + t(" exportiert"),
          skipped ? skipped + t(" übersprungen") : "", errors ? errors + t(" fehlgeschlagen") : ""].filter(Boolean).join(" · "), errors > 0);
      }
    } catch (error) { message(() => diagnostic(error), true); }
    finally { phase = "idle"; controls(); }
  };

  return {
    get busy() { return phase !== "idle"; },
    get metadataSources() { return paths.map(source => ({ source, included: !excluded.has(source) })); },
    get hasSources() { return paths.length > 0; },
    reset() {
      if (phase !== "idle") return;
      panel.hidden = true;
      paths.length = 0;
      excluded.clear();
      profile.value = "";
      bitrate.value = "128";
      destination.value = "";
      settingsChanged();
    },
    open(selection: string[]) {
      if (phase !== "idle") return;
      const added = additionalMediaPaths(paths, selection);
      if (!added.length) return;
      const previousCount = paths.length;
      paths.push(...added);
      const single = paths.length === 1;
      if (!previousCount) {
        profile.value = paths.every(path => /\.(flac|wav)$/i.test(path)) ? "flac" : "";
        bitrate.value = "128";
        const first = paths[0];
        destination.value = single
          ? first.replace(/\.[^.]+$/, "") + "-export" + (profile.value ? "." + profile.value : "")
          : mediaFolder(first) + "Export";
      } else if (previousCount === 1) {
        destination.value = mediaFolder(destination.value);
      }
      setLocalizedText(byId("audio-destination-label"), () => single ? t("Zieldatei") : t("Zielordner"));
      panel.hidden = false;
      settingsChanged();
    },
  };
}
