import { diagnostic, localizeFragment, refreshLanguage, setLocalizedText, t } from "./i18n";
import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { additionalMediaPaths, mediaFolder, mediaPathKey } from "./media-paths";
import type { SingleVideoSelection } from "./video-export";
import { bytes, sizeDifferenceLabel } from "./file-size";
import { fillAudioTracks, profiles, selectedTrackName, uploadBytes, type VideoReport, type VideoSource } from "./video-settings";

interface Row {
  path: string;
  controls: HTMLElement;
  source?: VideoSource;
  cancelled: boolean;
  issue?: () => string;
  include: HTMLInputElement;
  track: HTMLSelectElement;
  limit: HTMLInputElement;
  destination: HTMLElement;
  result: HTMLElement;
}

interface Inspection {
  source: VideoSource | null;
  error: string | null;
  cancelled: boolean;
}

interface Preview {
  id: number;
  items: { destination: string | null; status: "ready" | "skipped_existing" | "error"; error: string | null }[];
}

interface Outcome {
  status: VideoReport["status"] | "failed";
  report: VideoReport | null;
  error: string | null;
}

interface Progress {
  index: number;
  status: "running" | "finished";
  report?: VideoReport | null;
  error?: string | null;
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

function rowResult(row: Row, text: () => string, error = false) {
  setLocalizedText(row.result, text);
  row.result.toggleAttribute("data-error", error);
}

function showOutcome(row: Row, outcome: Outcome) {
  const { report } = outcome;
  switch (outcome.status) {
    case "written":
      if (report && report.output_bytes !== null && report.saved_bytes !== null) {
        const outputBytes = report.output_bytes;
        rowResult(row, () => t("Gespeichert · ") + bytes(report.input_bytes) + " → " + bytes(outputBytes) + " · ");
        row.result.append(sizeDifferenceLabel({ delta_bytes: -report.saved_bytes, delta_percent: report.saved_percent }));
      }
      break;
    case "byte_limit_unmet": {
      const smallest = report?.smallest_tested_bytes;
      const requested = report?.max_bytes;
      rowResult(row, () => t("Uploadlimit") + (requested == null ? "" : t(" von ") + bytes(requested)) + t(" verfehlt.") +
        (smallest == null ? "" : t(" Kleinste getestete Datei: ") + bytes(smallest) + "."), true);
      break;
    }
    case "cancelled": rowResult(row, () => t("Abgebrochen")); break;
    case "skipped_existing": rowResult(row, () => t("Übersprungen · Zieldatei bereits belegt.")); break;
    case "failed": rowResult(row, () => outcome.error ? diagnostic(outcome.error) : t("Export fehlgeschlagen."), true); break;
  }
}

export function createVideoBatch(onStateChange: () => void) {
  const editRow = byId<HTMLSelectElement>("video-batch-edit-row");
  const editor = byId("video-batch-editor");
  const panel = byId("video-batch");
  const template = byId<HTMLTemplateElement>("video-batch-row");
  const resultTemplate = byId<HTMLTemplateElement>("video-batch-result-row");
  const list = byId("video-batch-rows");
  const results = byId("video-batch-results");
  const settings = byId<HTMLFieldSetElement>("video-batch-settings");
  const profile = byId<HTMLSelectElement>("video-batch-profile");
  const output = byId<HTMLInputElement>("video-batch-output");
  const commonLimit = byId<HTMLInputElement>("video-batch-limit");
  const applyLimit = byId<HTMLButtonElement>("video-batch-apply-limit");
  const status = byId("video-batch-status");
  const action = byId<HTMLButtonElement>("video-batch-action");
  const cancel = byId<HTMLButtonElement>("video-batch-cancel");
  const progress = byId<HTMLProgressElement>("video-batch-progress");
  const rows: Row[] = [];
  let phase: "idle" | "inspect" | "browse" | "plan" | "run" = "idle";
  let stopped = false;
  let finished = false;
  let plan: { id: number; rows: Row[] } | undefined;

  function message(text: () => string = () => "", error = false) {
    setLocalizedText(status, text);
    status.toggleAttribute("data-error", error);
  }
  function selected() {
    return rows.filter(row => row.source && !row.issue && row.include.checked);
  }
  function controls() {
    const busy = phase !== "idle";
    settings.disabled = busy;
    byId<HTMLFieldSetElement>("video-batch-destination-settings").disabled = busy;
    editRow.disabled = busy || !rows.length;
    for (const row of rows) {
      const editable = !busy && !!row.source && !row.issue;
      row.include.disabled = !editable;
      row.track.disabled = !editable || !row.include.checked || !row.source!.audio_tracks.length;
      row.limit.disabled = !editable || !row.include.checked;
    }
    cancel.hidden = !busy || phase === "browse";
    cancel.disabled = stopped;
    status.classList.toggle("preview-loading", phase === "plan");
    progress.hidden = phase !== "inspect" && phase !== "run";
    const active = selected();
    const name = profiles[profile.value as keyof typeof profiles].name;
    setLocalizedText(action, () => plan ? t("{0} exportieren", name) : finished ? t("Erneut prüfen") : t("Stapel prüfen"));
    action.disabled = busy || !output.value.trim() || !active.length ||
      active.some(row => uploadBytes(row.limit.value) === undefined || (row.source!.audio_tracks.length && !row.track.value));
    applyLimit.disabled = uploadBytes(commonLimit.value) === undefined;
    commonLimit.setAttribute("aria-invalid", String(applyLimit.disabled));
    byId("video-batch-limit-error").hidden = !applyLimit.disabled;
    onStateChange();
  }

  function settingsChanged() {
    plan = undefined;
    finished = false;
    let chosen = 0;
    for (const row of rows) {
      const eligible = !!row.source && !row.issue;
      const enabled = eligible && row.include.checked;
      row.destination.textContent = "";
      const invalid = uploadBytes(row.limit.value) === undefined;
      row.limit.setAttribute("aria-invalid", String(enabled && invalid));
      if (enabled) chosen++;
      if (row.cancelled) rowResult(row, () => t("Prüfung abgebrochen."));
      else if (row.issue) rowResult(row, row.issue, true);
      else if (!row.include.checked) rowResult(row, () => t("Ausgelassen"));
      else if (invalid) rowResult(row, () => t("Bitte ein positives Limit in MB mit höchstens sechs Nachkommastellen eingeben."), true);
      else if (row.source?.audio_tracks.length && !row.track.value) rowResult(row, () => t("Bitte eine Tonspur wählen."));
      else rowResult(row, () => "");
    }
    message(() => chosen + t(" von ") + rows.length + t(" Aufnahmen ausgewählt."));
    controls();
  }

  function showEditor() {
    const row = rows[editRow.selectedIndex];
    editor.replaceChildren(...(row ? [row.controls] : []));
    if (row) refreshLanguage(row.controls);
  }
  editRow.onchange = showEditor;

  function addRow(path: string) {
    const fragment = template.content.cloneNode(true) as DocumentFragment;
    localizeFragment(fragment);
    const li = fragment.firstElementChild as HTMLLIElement;
    const outputRow = resultTemplate.content.firstElementChild!.cloneNode(true) as HTMLLIElement;
    const row: Row = {
      path,
      controls: li.querySelector(".batch-controls")!,
      cancelled: false,
      include: li.querySelector(".batch-include")!,
      track: li.querySelector(".batch-track")!,
      limit: li.querySelector(".batch-limit")!,
      result: outputRow.querySelector(".batch-result")!,
      destination: outputRow.querySelector(".batch-destination")!,
    };
    const name = li.querySelector<HTMLElement>(".batch-name")!;
    name.id = "batch-name-" + rows.length;
    row.controls.setAttribute("aria-labelledby", name.id);
    row.controls.remove();
    name.textContent = path.split(/[\\/]/).pop() || path;
    const resultName = outputRow.querySelector<HTMLElement>(".batch-result-name")!;
    resultName.textContent = name.textContent;
    resultName.title = path;
    li.querySelector(".batch-source")!.textContent = path;
    row.include.onchange = row.track.onchange = row.limit.oninput = settingsChanged;
    rowResult(row, () => t("Wartet auf Prüfung"));
    editRow.add(new Option(name.textContent, String(rows.length)));
    list.append(li);
    results.append(outputRow);
    rows.push(row);
    return row;
  }

  profile.onchange = output.oninput = settingsChanged;
  commonLimit.oninput = controls;
  applyLimit.onclick = () => {
    for (const row of rows) if (row.source && !row.issue) row.limit.value = commonLimit.value;
    settingsChanged();
  };
  byId<HTMLButtonElement>("video-batch-browse").onclick = async () => {
    phase = "browse";
    controls();
    try {
      const path = await open({ directory: true, multiple: false, title: t("Zielordner für den Video-Stapel wählen"), defaultPath: output.value || undefined });
      if (path) {
        output.value = path;
        settingsChanged();
      }
    } catch (error) {
      message(() => diagnostic(error), true);
    } finally {
      phase = "idle";
      controls();
    }
  };

  cancel.onclick = async () => {
    stopped = true;
    controls();
    message(() => t("Stapel wird abgebrochen …"));
    try { await invoke("cancel"); }
    catch (error) {
      stopped = false;
      controls();
      message(() => diagnostic(error), true);
    }
  };

  async function prepare() {
    const active = selected();
    phase = "plan";
    controls();
    message(() => t("Quellen, Tonspuren und Zieldateien werden geprüft …"));
    const preview = await invoke<Preview>("plan_video_batch", {
      outputRoot: output.value.trim(),
      format: profile.value,
      items: active.map(row => ({
        source: row.source, audio_stream_index: row.track.value ? Number(row.track.value) : null,
        max_bytes: uploadBytes(row.limit.value),
      })),
    });
    let ready = 0;
    for (const [index, item] of preview.items.entries()) {
      const row = active[index];
      setLocalizedText(row.destination, () => item.destination ? t("Ziel · ") + item.destination : "");
      if (item.status === "ready") {
        ready++;
        rowResult(row, () => t("Bereit · ") + selectedTrackName(row.source!, row.track.value) +
          (row.limit.value.trim() ? t(" · Uploadlimit ") + bytes(uploadBytes(row.limit.value)!) : ""));
      } else {
        rowResult(row, () => item.error ? diagnostic(item.error) : t("Zieldatei bereits belegt."), item.status === "error");
      }
    }
    if (ready && !stopped) plan = { id: preview.id, rows: active };
    message(() => stopped ? t("Prüfung abgebrochen.") : ready + t(" von ") + rows.length + t(" Aufnahmen bereit."));
  }

  async function run(approved: { id: number; rows: Row[] }) {
    phase = "run";
    plan = undefined;
    progress.value = 0;
    progress.max = approved.rows.length;
    controls();
    message(() => t("Export wird gestartet …"));
    const onProgress = new Channel<Progress>();
    onProgress.onmessage = event => {
      if (phase !== "run") return;
      const row = approved.rows[event.index];
      if (!row) return;
      if (event.status === "running") {
        rowResult(row, () => t("Wird kodiert …"));
        if (!stopped) message(() => t("Aufnahme ") + (event.index + 1) + t(" von ") + approved.rows.length + t(" wird exportiert."));
      } else {
        progress.value++;
        if (event.report) showOutcome(row, { status: event.report.status, report: event.report, error: event.error ?? null });
        else if (event.error) rowResult(row, () => diagnostic(event.error), true);
      }
    };
    const result = await invoke<{ items: Outcome[] }>("export_video_batch", { id: approved.id, onProgress });
    let written = 0;
    let skipped = rows.filter(row => !row.issue && !row.cancelled && !row.include.checked).length;
    let failed = rows.filter(row => row.issue).length;
    let cancelled = rows.filter(row => row.cancelled).length;
    for (const [index, item] of result.items.entries()) {
      showOutcome(approved.rows[index], item);
      if (item.status === "written") written++;
      else if (item.status === "skipped_existing") skipped++;
      else if (item.status === "cancelled") cancelled++;
      else failed++;
    }
    finished = true;
    message(() => [written + t(" gespeichert"), skipped && skipped + t(" übersprungen"),
      failed && failed + t(" fehlgeschlagen"), cancelled && cancelled + t(" abgebrochen")].filter(Boolean).join(" · "));
  }

  action.onclick = async () => {
    if (action.disabled) return;
    stopped = false;
    try {
      if (plan) await run(plan);
      else await prepare();
    } catch (error) {
      plan = undefined;
      message(() => stopped ? t("Stapel abgebrochen.") : diagnostic(error), !stopped);
    } finally {
      phase = "idle";
      controls();
    }
  };

  return {
    get busy() { return phase !== "idle"; },
    get metadataSources() { return rows.map(row => ({ source: row.path, included: row.include.checked })); },
    get hasSources() { return rows.length > 0; },
    reset() {
      if (phase !== "idle") return;
      panel.hidden = true;
      rows.length = 0;
      list.replaceChildren();
      results.replaceChildren();
      editRow.replaceChildren();
      editor.replaceChildren();
      profile.value = "mp4";
      output.value = commonLimit.value = "";
      stopped = finished = false;
      plan = undefined;
      message();
      controls();
    },
    async open(picked: string[], previous?: SingleVideoSelection) {
      if (phase !== "idle") return;
      // Picking a failed or cancelled file again retries that row without discarding the other recordings.
      const retryRows = new Map(rows.filter(row => row.issue || row.cancelled).map(row => [mediaPathKey(row.path), row]));
      const retained = rows.filter(row => !row.issue && !row.cancelled).map(row => row.path);
      const paths = additionalMediaPaths(retained, previous ? [previous.path, ...picked] : picked);
      if (!paths.length) return;
      panel.hidden = false;
      if (!rows.length) {
        profile.value = previous?.profile ?? "mp4";
        output.value = mediaFolder(previous?.destination || paths[0]);
      }
      phase = "inspect";
      stopped = finished = false;
      plan = undefined;
      const inspecting = paths.map(path => {
        const row = retryRows.get(mediaPathKey(path));
        if (!row) return addRow(path);
        row.source = undefined;
        row.issue = undefined;
        row.cancelled = false;
        row.include.checked = true;
        rowResult(row, () => t("Wartet auf Prüfung"));
        return row;
      });
      showEditor();
      progress.max = inspecting.length;
      progress.value = 0;
      controls();
      message(() => t("Aufnahmen werden untersucht …"));
      const onProgress = new Channel<number>();
      onProgress.onmessage = index => {
        if (phase !== "inspect" || stopped) return;
        progress.value = index;
        if (index > 0) rowResult(inspecting[index - 1], () => t("Prüfung beendet"));
        rowResult(inspecting[index], () => t("Wird untersucht …"));
        message(() => t("Aufnahme ") + (index + 1) + t(" von ") + inspecting.length + t(" wird untersucht."));
      };
      let failure: string | undefined;
      try {
        const inspected = await invoke<Inspection[]>("inspect_video_batch", { paths, onProgress });
        for (const [index, item] of inspected.entries()) {
          const row = inspecting[index];
          row.cancelled = item.cancelled;
          if (!item.cancelled) {
            if (item.source) {
              row.source = item.source;
              fillAudioTracks(row.track, item.source);
              if (previous && mediaPathKey(row.path) === mediaPathKey(previous.path)) {
                if (Array.from(row.track.options).some(option => option.value === previous.track && !option.disabled))
                  row.track.value = previous.track;
                row.limit.value = previous.limit;
              }
              if (item.source.audio_tracks.length && !item.source.audio_tracks.some(track => track.codec === "aac")) {
                row.issue = () => t("Die Aufnahme enthält keine unterstützte AAC-Tonspur.");
              }
            } else {
              row.issue = () => item.error ? diagnostic(item.error) : t("Die Aufnahme konnte nicht untersucht werden.");
            }
          }
        }
      } catch (error) {
        failure = stopped ? undefined : String(error);
        for (const row of inspecting) {
          row.cancelled = stopped;
          row.issue = failure ? () => diagnostic(error) : undefined;
        }
      } finally {
        for (const row of inspecting) if (row.cancelled || row.issue) row.include.checked = false;
        phase = "idle";
        settingsChanged();
      }
      if (failure) message(() => diagnostic(failure), true);
      else if (stopped || inspecting.some(row => row.cancelled)) {
        message(() => t("Prüfung abgebrochen. ") + selected().length + t(" von ") + rows.length + t(" Aufnahmen auswählbar."));
      }
    },
  };
}
