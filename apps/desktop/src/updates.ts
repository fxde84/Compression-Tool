import { invoke } from "@tauri-apps/api/core";
import { setLocalizedText, t } from "./i18n";

const latestRelease = "https://api.github.com/repos/fxde84/FX-Compress-and-Convert/releases/latest";

export async function checkForUpdate() {
  let tag: string;
  let version: string | null;
  try {
    const response = await fetch(latestRelease, {
      credentials: "omit", referrerPolicy: "no-referrer", redirect: "error",
      signal: AbortSignal.timeout(8000),
    });
    if (!response.ok) return;
    const release = await response.json();
    if (release?.draft !== false || release.prerelease !== false || typeof release.tag_name !== "string") return;
    tag = release.tag_name;
    version = await invoke<string | null>("newer_release_version", { tag });
  } catch {
    // Release information is optional while the app is offline.
    return;
  }
  if (!version) return;
  const notice = document.getElementById("update-notice")!;
  const message = document.getElementById("update-message")!;
  const open = document.querySelector<HTMLButtonElement>("#update-open")!;
  setLocalizedText(message, () => t("Version {0} ist verfügbar.", version));
  document.getElementById("update-later")!.onclick = () => { notice.hidden = true; };
  open.onclick = async () => {
    open.disabled = true;
    const opened = await invoke<boolean>("open_release_page", { tag }).catch(() => false);
    open.disabled = false;
    if (opened) notice.hidden = true;
    else setLocalizedText(message, () => t("Die Release-Seite konnte nicht geöffnet werden."));
  };
  notice.hidden = false;
}
