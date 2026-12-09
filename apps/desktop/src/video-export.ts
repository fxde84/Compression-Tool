import { diagnostic, t, uiLocale } from "./i18n";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { mediaPathKey } from "./media-paths";
import { bytes, compactBytes, sizeDifferenceLabel } from "./file-size";
import { durationLabel, fillAudioTracks, profiles, trackName, uploadBytes, type VideoReport, type VideoSource } from "./video-settings";

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const number = new Intl.NumberFormat(uiLocale, { maximumFractionDigits: 2 });

function withExtension(path: string, extension: string) {
  if (!path || /[\\/]$/.test(path)) return path;
  return path.replace(/\.(mp4|webm)$/i, "") + "." + extension;
}

export interface SingleVideoSelection {
  path: string;
  profile: string;
  track: string;
  limit: string;
  destination: string;
}

export function createVideoExport(onStateChange: () => void) {
  const panel = byId("video-export");
  const settings = byId<HTMLFieldSetElement>("video-settings");
  const profile = byId<HTMLSelectElement>("video-profile");
  const selectedProfile = () => profiles[profile.value as keyof typeof profiles];
  const track = byId<HTMLSelectElement>("video-track");
  const limit = byId<HTMLInputElement>("video-max-mb");
  const destination = byId<HTMLInputElement>("video-destination");
  const action = byId<HTMLButtonElement>("video-action");
  const cancel = byId<HTMLButtonElement>("video-cancel");
  const status = byId("video-status");
  let path = "";
  let source: VideoSource | undefined;
  let planId: number | undefined;
  let maxBytes: number | null | undefined;
  let phase: "idle" | "inspect" | "browse" | "plan" | "run" = "idle";
  let written = false;

  function message(text = "", error = false) {
    status.textContent = error ? diagnostic(text) : text;
    status.hidden = !text;
    status.toggleAttribute("data-error", error);
  }
  function controls() {
    const busy = phase !== "idle";
    settings.disabled = busy;
    byId<HTMLFieldSetElement>("video-destination-settings").disabled = busy || !source;
    cancel.hidden = !["inspect", "plan", "run"].includes(phase);
    status.classList.toggle("preview-loading", phase === "plan");
    byId("video-progress").hidden = phase !== "inspect" && phase !== "run";
    const { name } = selectedProfile();
    action.textContent = written ? name + t(" exportiert") : planId === undefined ? t("Export prüfen") : t("{0} exportieren", name);
    action.disabled = busy || !source || written || maxBytes === undefined || !destination.value.toLowerCase().endsWith("." + profile.value) ||
      (source.audio_tracks.length > 0 && !track.value);
    onStateChange();
  }
  function settingsChanged() {
    planId = undefined;
    written = false;
    maxBytes = uploadBytes(limit.value);
    limit.setAttribute("aria-invalid", String(maxBytes === undefined));
    byId("video-sizes").hidden = true;
    message();
    if (source) {
      const { name, video, audio } = selectedProfile();
      byId("video-destination-label").textContent = name + t("-Zieldatei");
      byId("video-output-label").textContent = name + t("-Export");
      byId("video-format").textContent = t("Verlustbehafteter Export mit ") + video +
        (source.audio_tracks.length ? t(" und ") + audio : "") + t(" in Originalauflösung.");
      if (maxBytes === undefined) {
        message(t("Bitte ein positives Uploadlimit in MB mit höchstens sechs Nachkommastellen eingeben (z. B. 2,5)."), true);
      } else if (destination.value && !destination.value.toLowerCase().endsWith("." + profile.value)) {
        message(t("Für ") + name + t(" muss die Zieldatei auf .") + profile.value + t(" enden."), true);
      } else if (source.audio_tracks.length && source.audio_tracks.every(item => item.codec !== "aac")) {
        message(t("Für dieses Profil wird eine AAC-Eingangstonspur benötigt."), true);
      }
      const omitted = source.audio_tracks.flatMap((item, index) =>
        String(item.index) !== track.value ? [trackName(item, index)] : []);
      // Other audio tracks can be listed only after the user has chosen one.
      const streams = [...source.omitted_streams, ...(track.value ? omitted : [])];
      byId("video-omitted").hidden = !streams.length;
      byId("video-omitted").textContent = t("Beim Export ausgelassen: ") + streams.join(", ");
    }
    controls();
  }
  profile.addEventListener("change", () => {
    destination.value = withExtension(destination.value, profile.value);
    settingsChanged();
  });
  track.addEventListener("change", settingsChanged);
  destination.addEventListener("input", settingsChanged);
  limit.addEventListener("input", settingsChanged);
  byId<HTMLButtonElement>("video-browse-output").onclick = async () => {
    phase = "browse";
    controls();
    try {
      const { name } = selectedProfile();
      const path = await save({ title: t("{0}-Zieldatei wählen", name), defaultPath: destination.value,
        filters: [{ name: name + t("-Video"), extensions: [profile.value] }] });
      if (path) {
        destination.value = path;
        settingsChanged();
      }
    } catch (error) {
      message(String(error), true);
    } finally {
      phase = "idle";
      controls();
    }
  };
  cancel.onclick = async () => {
    cancel.disabled = true;
    message(t("Verarbeitung wird abgebrochen …"));
    try { await invoke("cancel"); }
    catch (error) { message(String(error), true); cancel.disabled = false; }
  };
  action.onclick = async () => {
    if (!source || phase !== "idle" || maxBytes === undefined) return;
    try {
      if (planId === undefined) {
        phase = "plan";
        cancel.disabled = false;
        controls();
        message(t("Quelle, Tonspur und Ziel werden geprüft …"));
        const preview = await invoke<{ id: number; destination_exists: boolean }>("plan_video", {
          source, destination: destination.value, audioStreamIndex: track.value ? Number(track.value) : null, maxBytes,
        });
        if (preview.destination_exists) {
          message(t("Die Zieldatei existiert bereits. Bitte eine andere Zieldatei wählen."), true);
        } else {
          planId = preview.id;
          const limitLabel = maxBytes == null ? "" : t(" · Uploadlimit ") + bytes(maxBytes);
          message(selectedProfile().name + t("-Export bereit · ") + track.selectedOptions[0].textContent + limitLabel +
            t(" · Ziel ") + destination.value);
        }
      } else {
        phase = "run";
        cancel.disabled = false;
        controls();
        message(maxBytes == null ? selectedProfile().name + t(" wird kodiert …") :
          selectedProfile().name + t(" wird für das Uploadlimit von ") + bytes(maxBytes) + t(" kodiert …"));
        const id = planId;
        planId = undefined;
        const report = await invoke<VideoReport>("export_video", { id });
        if (report.status === "written" && report.output_bytes !== null && report.saved_bytes !== null) {
          written = true;
          byId("video-before").textContent = bytes(report.input_bytes);
          byId("video-after").textContent = bytes(report.output_bytes);
          byId("video-difference").replaceChildren(sizeDifferenceLabel({
            delta_bytes: -report.saved_bytes, delta_percent: report.saved_percent,
          }));
          byId("video-sizes").hidden = false;
          message(t("Gespeichert unter ") + report.destination);
        } else if (report.status === "byte_limit_unmet") {
          const requested = report.max_bytes ?? maxBytes;
          const smallest = report.smallest_tested_bytes;
          const detail = smallest == null ? "" : t(" Die kleinste getestete Datei hatte ") + bytes(smallest) + ".";
          message(t("Uploadlimit") + (requested == null ? "" : t(" von ") + bytes(requested)) +
            t(" verfehlt. Es wurde keine Datei gespeichert.") + detail, true);
        } else if (report.status === "cancelled") {
          message(t("Videoexport abgebrochen."));
        } else {
          message(t("Die Zieldatei ist bereits belegt. Bitte ein anderes Ziel wählen."), true);
        }
      }
    } catch (error) {
      planId = undefined;
      message(String(error), true);
    } finally {
      phase = "idle";
      controls();
    }
  };
  return {
    get busy() { return phase !== "idle"; },
    get hasSources() { return Boolean(path); },
    get selection(): SingleVideoSelection | undefined {
      return path ? { path, profile: profile.value, track: track.value, limit: limit.value, destination: destination.value } : undefined;
    },
    matches(other: string) { return Boolean(path) && mediaPathKey(path) === mediaPathKey(other); },
    reset() {
      if (phase !== "idle") return;
      panel.hidden = true;
      path = "";
      source = undefined;
      profile.value = "mp4";
      track.replaceChildren();
      limit.value = destination.value = "";
      settings.hidden = true;
      byId("video-name").textContent = "";
      byId("video-info").textContent = "";
      settingsChanged();
    },
    async open(picked: string) {
      if (phase !== "idle" || (source && mediaPathKey(picked) === mediaPathKey(path))) return;
      panel.hidden = false;
      path = picked;
      source = undefined;
      track.replaceChildren();
      destination.value = "";
      profile.value = "mp4";
      limit.value = "";
      phase = "inspect";
      cancel.disabled = false;
      settings.hidden = true;
      byId("video-name").textContent = path.split(/[\\/]/).pop() || path;
      byId("video-info").textContent = "";
      settingsChanged();
      message(t("Aufnahme wird untersucht …"));
      try {
        source = await invoke<VideoSource>("inspect_video", { path });
        const [numerator, denominator = "1"] = source.frame_rate.split("/");
        const fps = Number(numerator) / Number(denominator);
        byId("video-info").textContent = [
          durationLabel(source.duration_seconds) + t(" Laufzeit"), source.width + " × " + source.height + " px",
          Number.isFinite(fps) && fps > 0 ? number.format(fps) + " fps" : "", compactBytes(source.input_bytes),
        ].filter(Boolean).join(" · ");
        fillAudioTracks(track, source);
        destination.value = path.replace(/\.(mkv|mp4)$/i, "") + "-web.mp4";
        settings.hidden = false;
        settingsChanged();
      } catch (error) {
        message(String(error), true);
      } finally {
        phase = "idle";
        controls();
      }
    },
  };
}
