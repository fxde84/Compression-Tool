import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { bytes, compactBytes, sizeDifference } from "./file-size";

interface AudioTrack {
  index: number;
  codec: string;
  language: string | null;
  title: string | null;
}
interface VideoSource {
  path: string;
  input_bytes: number;
  width: number;
  height: number;
  frame_rate: string;
  duration_seconds: number;
  audio_tracks: AudioTrack[];
  omitted_streams: string[];
}
interface VideoReport {
  status: "written" | "cancelled" | "skipped_existing";
  input_bytes: number;
  output_bytes: number | null;
  saved_bytes: number | null;
  saved_percent: number | null;
  destination: string;
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const number = new Intl.NumberFormat("de-DE", { maximumFractionDigits: 2 });

function trackName(track: AudioTrack, position: number) {
  return [
    "Tonspur " + (position + 1), track.title,
    track.language === "und" ? null : track.language, track.codec.toUpperCase(),
  ].filter(Boolean).join(" · ");
}

function durationLabel(seconds: number) {
  const whole = Math.floor(seconds);
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  return (hours ? hours + ":" + String(minutes).padStart(2, "0") : String(minutes))
    + ":" + String(whole % 60).padStart(2, "0");
}

export function createVideoExport() {
  const dialog = byId<HTMLDialogElement>("video-export");
  const settings = byId<HTMLFieldSetElement>("video-settings");
  const track = byId<HTMLSelectElement>("video-track");
  const destination = byId<HTMLInputElement>("video-destination");
  const action = byId<HTMLButtonElement>("video-action");
  const close = byId<HTMLButtonElement>("video-close");
  const cancel = byId<HTMLButtonElement>("video-cancel");
  const status = byId("video-status");
  let source: VideoSource | undefined;
  let planId: number | undefined;
  let phase: "idle" | "inspect" | "browse" | "plan" | "run" = "idle";
  let written = false;

  function message(text = "", error = false) {
    status.textContent = text;
    status.hidden = !text;
    status.toggleAttribute("data-error", error);
  }
  function controls() {
    const busy = phase !== "idle";
    settings.disabled = busy;
    close.disabled = busy;
    cancel.hidden = !["inspect", "plan", "run"].includes(phase);
    byId("video-progress").hidden = !["inspect", "plan", "run"].includes(phase);
    action.textContent = written ? "MP4 exportiert" : planId === undefined ? "Export prüfen" : "MP4 exportieren";
    action.disabled = busy || !source || written || !destination.value.trim() ||
      (source.audio_tracks.length > 0 && !track.value);
  }
  function settingsChanged() {
    planId = undefined;
    written = false;
    byId("video-sizes").hidden = true;
    message();
    if (source) {
      const omitted = source.audio_tracks.flatMap((item, index) =>
        String(item.index) !== track.value ? [trackName(item, index)] : []);
      // Other audio tracks can be listed only after the user has chosen one.
      const streams = [...source.omitted_streams, ...(track.value ? omitted : [])];
      byId("video-omitted").hidden = !streams.length;
      byId("video-omitted").textContent = "Beim Export ausgelassen: " + streams.join(", ");
    }
    controls();
  }
  track.addEventListener("change", settingsChanged);
  destination.addEventListener("input", settingsChanged);
  close.onclick = () => dialog.close();
  dialog.addEventListener("cancel", event => {
    if (phase !== "idle") event.preventDefault();
  });
  byId<HTMLButtonElement>("video-browse-output").onclick = async () => {
    phase = "browse";
    controls();
    try {
      const path = await save({ title: "MP4-Zieldatei wählen", defaultPath: destination.value,
        filters: [{ name: "MP4-Video", extensions: ["mp4"] }] });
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
    message("Verarbeitung wird abgebrochen …");
    try { await invoke("cancel"); }
    catch (error) { message(String(error), true); cancel.disabled = false; }
  };
  action.onclick = async () => {
    if (!source || phase !== "idle") return;
    try {
      if (planId === undefined) {
        phase = "plan";
        cancel.disabled = false;
        controls();
        message("Quelle, Tonspur und Ziel werden geprüft …");
        const preview = await invoke<{ id: number; destination_exists: boolean }>("plan_video", {
          source, destination: destination.value, audioStreamIndex: track.value ? Number(track.value) : null,
        });
        if (preview.destination_exists) {
          message("Die Zieldatei existiert bereits. Bitte eine andere Zieldatei wählen.", true);
        } else {
          planId = preview.id;
          message("Export bereit · " + track.selectedOptions[0].textContent);
        }
      } else {
        phase = "run";
        cancel.disabled = false;
        controls();
        message("MP4 wird kodiert …");
        const id = planId;
        planId = undefined;
        const report = await invoke<VideoReport>("export_video", { id });
        if (report.status === "written" && report.output_bytes !== null && report.saved_bytes !== null) {
          written = true;
          byId("video-before").textContent = bytes(report.input_bytes);
          byId("video-after").textContent = bytes(report.output_bytes);
          byId("video-difference").textContent = sizeDifference({
            delta_bytes: -report.saved_bytes, delta_percent: report.saved_percent,
          });
          byId("video-sizes").hidden = false;
          message("Gespeichert unter " + report.destination);
        } else if (report.status === "cancelled") {
          message("Videoexport abgebrochen.");
        } else {
          message("Die Zieldatei ist bereits belegt. Bitte ein anderes Ziel wählen.", true);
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
    get visible() { return dialog.open; },
    async open(path: string) {
      source = undefined;
      phase = "inspect";
      cancel.disabled = false;
      settings.hidden = true;
      byId("video-name").textContent = path.split(/[\\/]/).pop() || path;
      byId("video-info").textContent = "";
      settingsChanged();
      message("Aufnahme wird untersucht …");
      dialog.showModal();
      try {
        source = await invoke<VideoSource>("inspect_video", { path });
        const [numerator, denominator = "1"] = source.frame_rate.split("/");
        const fps = Number(numerator) / Number(denominator);
        byId("video-info").textContent = [
          durationLabel(source.duration_seconds) + " Laufzeit", source.width + " × " + source.height + " px",
          Number.isFinite(fps) && fps > 0 ? number.format(fps) + " fps" : "", compactBytes(source.input_bytes),
        ].filter(Boolean).join(" · ");
        track.replaceChildren();
        for (const [position, item] of source.audio_tracks.entries()) {
          const option = new Option(trackName(item, position), String(item.index));
          option.disabled = item.codec !== "aac";
          track.add(option);
        }
        if (!source.audio_tracks.length) track.add(new Option("Ohne Ton", ""));
        else if (source.audio_tracks.length > 1 || track.options[0].disabled) {
          track.add(new Option("Tonspur wählen …", "", true, true), 0);
        }
        track.disabled = !source.audio_tracks.length;
        byId("video-format").textContent = "Verlustbehafteter Export mit H.264" +
          (source.audio_tracks.length ? " und AAC" : "") + " in Originalauflösung.";
        destination.value = path.replace(/\.(mkv|mp4)$/i, "") + "-web.mp4";
        settings.hidden = false;
        settingsChanged();
        if (source.audio_tracks.length && source.audio_tracks.every(item => item.codec !== "aac")) {
          message("Für den MP4-Export wird eine AAC-Tonspur benötigt.", true);
        }
      } catch (error) {
        message(String(error), true);
      } finally {
        phase = "idle";
        controls();
      }
    },
  };
}
