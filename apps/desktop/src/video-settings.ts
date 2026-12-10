import { setLocalizedText, t } from "./i18n";
interface AudioTrack {
  index: number;
  codec: string;
  language: string | null;
  title: string | null;
}
export interface VideoSource {
  path: string;
  input_bytes: number;
  width: number;
  height: number;
  frame_rate: string;
  duration_seconds: number;
  audio_tracks: AudioTrack[];
  omitted_streams: string[];
}
export interface VideoReport {
  status: "written" | "cancelled" | "skipped_existing" | "byte_limit_unmet";
  max_bytes?: number | null;
  smallest_tested_bytes?: number | null;
  input_bytes: number;
  output_bytes: number | null;
  saved_bytes: number | null;
  saved_percent: number | null;
  destination: string;
}

export const profiles = {
  mp4: { name: "MP4", video: "H.264", audio: "AAC" },
  webm: { name: "WebM", video: "VP9", audio: "Opus" },
};

// Return null for an unlimited export and undefined for an invalid MB entry.
export function uploadBytes(input: string): number | null | undefined {
  const value = input.trim();
  if (!value) return null;
  if (!/^(?:\d+(?:[.,]\d{1,6})?|[.,]\d{1,6})$/.test(value)) return undefined;
  const [whole, fraction = ""] = value.split(/[.,]/);
  const count = Number(whole + fraction.padEnd(6, "0"));
  return Number.isSafeInteger(count) && count > 0 ? count : undefined;
}

export function trackName(track: AudioTrack, position: number) {
  return [
    t("Tonspur ") + (position + 1), track.title,
    track.language === "und" ? null : track.language, track.codec.toUpperCase(),
  ].filter(Boolean).join(" · ");
}

export function selectedTrackName(source: VideoSource, value: string) {
  const position = source.audio_tracks.findIndex(item => String(item.index) === value);
  return position < 0 ? t("Ohne Ton") : trackName(source.audio_tracks[position], position);
}

export function durationLabel(seconds: number) {
  const whole = Math.floor(seconds);
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  return (hours ? hours + ":" + String(minutes).padStart(2, "0") : String(minutes))
    + ":" + String(whole % 60).padStart(2, "0");
}

export function fillAudioTracks(track: HTMLSelectElement, source: VideoSource) {
  track.replaceChildren();
  for (const [position, item] of source.audio_tracks.entries()) {
    const option = new Option("", String(item.index));
    setLocalizedText(option, () => trackName(item, position));
    option.disabled = item.codec !== "aac";
    track.add(option);
  }
  if (!source.audio_tracks.length || source.audio_tracks.length > 1 || track.options[0].disabled) {
    const prompt = new Option("", "", true, true);
    setLocalizedText(prompt, () => source.audio_tracks.length ? t("Tonspur wählen …") : t("Ohne Ton"));
    track.add(prompt, 0);
  }
  track.disabled = !source.audio_tracks.length;
}
