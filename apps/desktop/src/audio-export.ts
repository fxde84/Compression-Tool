import { Channel, invoke } from "@tauri-apps/api/core";
import { sep } from "@tauri-apps/api/path";
import { open, save } from "@tauri-apps/plugin-dialog";
import { bytes, sizeDifference } from "./file-size";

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
    output_bytes: number | null;
    saved_bytes: number | null;
    saved_percent: number | null;
  };
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const number = new Intl.NumberFormat("de-DE", { maximumFractionDigits: 2 });
const filename = (path: string) => path.slice(path.lastIndexOf(sep()) + 1);
const profileNotes: Record<string, string> = {
  flac: "Für WAV, FLAC und ALAC mit ganzzahligen Samples bis 24 Bit.",
  mp3: "Für Mono und Stereo. Eine niedrigere Bitrate verringert Dateigröße und Klangqualität.",
  m4a: "AAC im M4A-Container. Eine niedrigere Bitrate verringert Dateigröße und Klangqualität.",
  opus: "Opus mit 48 kHz. Eine niedrigere Bitrate verringert Dateigröße und Klangqualität.",
  wav: "WAV speichert die dekodierten Samples als PCM und kann deutlich größer werden.",
};

export function createAudioExport() {
  const dialog = byId<HTMLDialogElement>("audio-export");
  const settings = byId<HTMLFieldSetElement>("audio-settings");
  const profile = byId<HTMLSelectElement>("audio-profile");
  const bitrate = byId<HTMLSelectElement>("audio-bitrate");
  const destination = byId<HTMLInputElement>("audio-destination");
  const browse = byId<HTMLButtonElement>("audio-browse-output");
  const close = byId<HTMLButtonElement>("audio-close");
  const action = byId<HTMLButtonElement>("audio-action");
  const cancel = byId<HTMLButtonElement>("audio-cancel");
  const status = byId("audio-status");
  const list = byId("audio-rows");
  let paths: string[] = [];
  let rows: PreviewRow[] = [];
  let planId: number | undefined;
  let phase: "idle" | "browse" | "plan" | "run" = "idle";
  const lossy = () => ["mp3", "m4a", "opus"].includes(profile.value);

  function message(text: string, error = false) {
    status.textContent = text;
    status.toggleAttribute("data-error", error);
    status.hidden = !text;
  }
  function controls() {
    const working = phase === "plan" || phase === "run";
    settings.disabled = close.disabled = phase !== "idle";
    browse.disabled = !profile.value;
    cancel.hidden = byId("audio-progress").hidden = !working;
    action.textContent = planId === undefined ? "Export prüfen" : "Export starten";
    action.disabled = phase !== "idle" || !profile.value || !destination.value.trim() ||
      (paths.length === 1 && !destination.value.toLowerCase().endsWith("." + profile.value));
  }
  function renderRows(results: ExportRow[] = [], cancelled = false) {
    const exported = new Map(results.map(row => [row.index, row]));
    const items = paths.map((path, index) => {
      const item = document.createElement("li");
      const name = document.createElement("strong");
      name.textContent = filename(path);
      name.title = path;
      item.append(name);
      const row = rows[index];
      if (!row) return item;
      const detail = (text: string, error = false) => {
        const line = document.createElement("small");
        line.textContent = text;
        if (error) line.setAttribute("data-error", "");
        item.append(line);
      };
      if (row.source) {
        const source = row.source;
        const rate = number.format(source.sample_rate) + " Hz";
        const exportRate = row.output_sample_rate && row.output_sample_rate !== source.sample_rate
          ? " → " + number.format(row.output_sample_rate) + " Hz" : "";
        detail([source.codec.toUpperCase(), rate + exportRate, source.channels === 1 ? "Mono" : source.channels + " Kanäle",
          number.format(source.duration_seconds) + " s", bytes(source.input_bytes)].join(" · "));
      }
      detail(row.destination);
      const result = exported.get(index);
      const report = result?.report;
      const error = row.error || result?.error;
      if (error) detail(error, true);
      else if (row.destination_exists || report?.status === "skipped_existing") detail("Übersprungen · Zieldatei existiert bereits.");
      else if (report?.status === "written" && report.output_bytes !== null && report.saved_bytes !== null) {
        detail(bytes(report.output_bytes) + " · " +
          sizeDifference({ delta_bytes: -report.saved_bytes, delta_percent: report.saved_percent }));
      } else if (cancelled) detail("Abgebrochen");
      else detail("Bereit zum Export");
      return item;
    });
    list.replaceChildren(...items);
  }
  function settingsChanged() {
    planId = undefined;
    rows = [];
    byId("audio-bitrate-field").hidden = !lossy();
    byId("audio-format").textContent = profile.value
      ? profileNotes[profile.value] + " Tags, Cover und Kapitel werden ausgelassen." : "";
    renderRows();
    if (paths.length === 1 && profile.value && destination.value &&
        !destination.value.toLowerCase().endsWith("." + profile.value)) {
      message("Für dieses Format muss die Zieldatei auf ." + profile.value + " enden.", true);
    } else message("");
    controls();
  }
  profile.onchange = () => {
    if (paths.length === 1 && destination.value) {
      destination.value = destination.value.replace(/\.(flac|mp3|m4a|opus|wav)$/i, "") + "." + profile.value;
    }
    settingsChanged();
  };
  bitrate.onchange = destination.oninput = settingsChanged;
  close.onclick = () => dialog.close();
  dialog.addEventListener("cancel", event => {
    if (phase !== "idle") event.preventDefault();
  });
  browse.onclick = async () => {
    phase = "browse";
    controls();
    try {
      const path = paths.length === 1
        ? await save({ title: "Audio-Zieldatei wählen", defaultPath: destination.value,
          filters: [{ name: profile.value.toUpperCase(), extensions: [profile.value] }] })
        : await open({ title: "Audio-Zielordner wählen", directory: true });
      if (path) {
        destination.value = path;
        settingsChanged();
      }
    } catch (error) { message(String(error), true); }
    finally { phase = "idle"; controls(); }
  };
  cancel.onclick = async () => {
    cancel.disabled = true;
    message("Verarbeitung wird abgebrochen …");
    try { await invoke("cancel"); }
    catch (error) { message(String(error), true); cancel.disabled = false; }
  };
  action.onclick = async () => {
    if (phase !== "idle") return;
    cancel.disabled = false;
    const id = planId;
    planId = undefined;
    phase = id === undefined ? "plan" : "run";
    controls();
    try {
      if (id === undefined) {
        message("Quellen und Ziele werden geprüft …");
        const preview = await invoke<{ id: number; ready: number; rows: PreviewRow[] }>("plan_audio", {
          paths, destination: destination.value, format: profile.value,
          bitrateKbps: lossy() ? Number(bitrate.value) : null,
        });
        rows = preview.rows;
        renderRows();
        if (preview.ready) planId = preview.id;
        message(preview.ready + " von " + paths.length + " für den Export bereit.", preview.ready === 0);
      } else {
        const progress = new Channel<number>();
        progress.onmessage = index => message("Wird exportiert · " + filename(paths[index]));
        const result = await invoke<{ rows: ExportRow[]; cancelled: boolean }>("export_audio", { id, progress });
        renderRows(result.rows, result.cancelled);
        const written = result.rows.filter(row => row.report?.status === "written").length;
        const skipped = rows.filter(row => row.destination_exists).length +
          result.rows.filter(row => row.report?.status === "skipped_existing").length;
        const errors = [...rows, ...result.rows].filter(row => row.error).length;
        message([result.cancelled ? "Abgebrochen" : "", written + " exportiert",
          skipped ? skipped + " übersprungen" : "", errors ? errors + " fehlgeschlagen" : ""].filter(Boolean).join(" · "), errors > 0);
      }
    } catch (error) { message(String(error), true); }
    finally { phase = "idle"; controls(); }
  };

  return {
    get visible() { return dialog.open; },
    open(selection: string[]) {
      paths = [...new Set(selection)];
      const single = paths.length === 1;
      profile.value = paths.every(path => /\.(flac|wav)$/i.test(path)) ? "flac" : "";
      bitrate.value = "128";
      const first = paths[0];
      destination.value = single
        ? first.replace(/\.[^.]+$/, "") + "-export" + (profile.value ? "." + profile.value : "")
        : first.slice(0, first.lastIndexOf(sep()) + 1) + "Export";
      byId("audio-destination-label").textContent = single ? "Zieldatei" : "Zielordner";
      settingsChanged();
      dialog.showModal();
    },
  };
}
