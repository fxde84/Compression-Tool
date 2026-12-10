import { diagnostic, localizedText, setLocalizedText, t } from "./i18n";
import { invoke } from "@tauri-apps/api/core";
import { bytes, sizeDifferenceLabel } from "./file-size";

type Side = "before" | "after";
type Selection = { id: number; index: number } | { id: number; inputIndex: number; outputIndex: number };
interface ComparisonTarget {
  source: string;
  destination: string;
  member?: string;
  inputBytes: number;
  outputBytes?: number | null;
  orientation: number;
}
interface MeasuredLimit {
  max_bytes: number;
  selected_quality?: number | null;
  smallest_bytes: number;
  smallest_quality: number;
}
type TrialResult = (
  | { status: "ready"; before_bytes: number; after_bytes: number }
  | { status: "skipped"; reason: string }
) & { byte_limit?: MeasuredLimit | null };
type OpeningResult = TrialResult
  | { status: "measuring"; before_bytes: number; after_bytes?: number | null }
  | { status: "rendering"; before_bytes: number };
const sides: Side[] = ["before", "after"];
const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

function mimeType(bytes: ArrayBuffer) {
  const header = new Uint8Array(bytes, 0, Math.min(bytes.byteLength, 12));
  if (header[0] === 0x89 && header[1] === 0x50) return "image/png";
  if (header[0] === 0xff && header[1] === 0xd8) return "image/jpeg";
  if (String.fromCharCode(...header.slice(8)) === "WEBP") return "image/webp";
  throw new Error("Unbekanntes Bildformat für den Vergleich.");
}

// WebView2 applies EXIF when decoding. Resized originals can additionally
// have a display orientation chosen by the recipe from XMP alone.
function showBitmap(image: HTMLCanvasElement, bitmap: ImageBitmap, orientation: number) {
  const { width, height } = bitmap;
  image.width = orientation >= 5 ? height : width;
  image.height = orientation >= 5 ? width : height;
  const context = image.getContext("2d");
  if (!context) throw new Error("Die Bildfläche ist in diesem Fenster nicht verfügbar.");
  switch (orientation) {
    case 2: context.setTransform(-1, 0, 0, 1, width, 0); break;
    case 3: context.setTransform(-1, 0, 0, -1, width, height); break;
    case 4: context.setTransform(1, 0, 0, -1, 0, height); break;
    case 5: context.setTransform(0, 1, 1, 0, 0, 0); break;
    case 6: context.setTransform(0, 1, -1, 0, height, 0); break;
    case 7: context.setTransform(0, -1, -1, 0, height, width); break;
    case 8: context.setTransform(0, -1, 1, 0, 0, width); break;
  }
  context.drawImage(bitmap, 0, 0);
  context.resetTransform();
  if (context.isContextLost()) throw new Error("Der Grafikspeicher reicht für diese Bildfläche nicht aus.");
}

export function createImageComparison() {
  const dialog = byId<HTMLDialogElement>("image-comparison");
  const images = byId("compare-images");
  const status = byId("compare-status");
  const limit = byId("compare-limit");
  const difference = byId("compare-difference");
  const zoom = byId<HTMLSelectElement>("compare-zoom");
  const background = byId<HTMLSelectElement>("compare-background");
  const closeButton = byId<HTMLButtonElement>("compare-close");
  const canvas = (side: Side) => byId<HTMLCanvasElement>("compare-" + side);
  let request = 0;
  let trial: { id: number; request: number } | undefined;
  let wasPreview = false;
  let resolution: MediaQueryList | undefined;
  const sizeObserver = new ResizeObserver(() => { if (zoom.value === "fit") applyZoom(); });

  function applyZoom() {
    const fit = zoom.value === "fit";
    images.toggleAttribute("data-fit", fit);
    setLocalizedText(byId("compare-scale-note"), () => fit
      ? t("Jedes Bild wird vollständig angezeigt. Wähle 1:1, um beide Bilder im selben Maßstab zu prüfen.")
      : t("Beide Bilder haben denselben Maßstab. Bei 1:1 entspricht ein Bildpixel einem Bildschirmpixel."));
    for (const side of sides) {
      const image = canvas(side);
      if (!image.width || !image.height) continue;
      const pane = image.closest<HTMLElement>(".compare-viewport")!;
      const scale = fit
        ? Math.min(1 / window.devicePixelRatio, pane.clientWidth / image.width, pane.clientHeight / image.height)
        : Number(zoom.value) / window.devicePixelRatio;
      image.style.width = image.width * scale + "px";
      image.style.height = image.height * scale + "px";
    }
  }
  function watchResolution() {
    resolution?.removeEventListener("change", watchResolution);
    resolution = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
    resolution.addEventListener("change", watchResolution, { once: true });
    applyZoom();
  }
  zoom.onchange = applyZoom;
  background.onchange = () => { images.dataset.background = background.value; };

  function clearImages() {
    images.hidden = true;
    difference.textContent = "";
    limit.hidden = true;
    limit.textContent = "";
    for (const side of sides) {
      const image = canvas(side);
      image.width = image.height = 0;
      image.style.removeProperty("width");
      image.style.removeProperty("height");
      byId("compare-" + side + "-size").textContent = "";
      byId("compare-" + side + "-bytes").textContent = "";
    }
  }
  function releaseTrial(current: number) {
    if (trial?.request !== current) return;
    void invoke("release_variant_preview", { ...trial }).catch(() => {});
    trial = undefined;
  }
  function setStatus(state: "loading" | "measuring" | "loading-after" | "ready" | "closed" | "error" | "skipped", message?: () => string) {
    status.dataset.state = state;
    status.classList.toggle("preview-loading", state === "loading" || state === "measuring" || state === "loading-after");
    if (message) setLocalizedText(status, message);
    else status.textContent = "";
    status.hidden = !message;
  }
  function close() {
    if (!dialog.open) return;
    releaseTrial(request);
    request++;
    sizeObserver.disconnect();
    resolution?.removeEventListener("change", watchResolution);
    resolution = undefined;
    clearImages();
    setStatus("closed");
    dialog.close();
  }
  closeButton.onclick = close;
  dialog.oncancel = event => {
    event.preventDefault();
    close();
  };

  function showImages() {
    const firstDisplay = images.hidden;
    images.hidden = false;
    applyZoom();
    if (firstDisplay) {
      for (const pane of images.querySelectorAll(".compare-viewport")) pane.scrollTo(0, 0);
    }
  }

  function showOriginal(beforeBytes: number, pending: () => string) {
    setLocalizedText(byId("compare-before-bytes"), () => bytes(beforeBytes));
    setStatus("loading-after", pending);
    showImages();
  }

  async function loadSide(
    selection: Selection, side: Side, current: number, orientation: number, targets: readonly Side[] = [side],
  ) {
    const contents = "index" in selection
      ? await invoke<ArrayBuffer>("comparison_image", { ...selection, side })
      : await invoke<ArrayBuffer>("preview_variant_image", { id: selection.id, request: current, side });
    if (current !== request) return;
    const bitmap = await createImageBitmap(new Blob([contents], { type: mimeType(contents) }), { imageOrientation: "from-image" });
    try {
      if (current !== request) return;
      for (const target of targets) {
        const image = canvas(target);
        showBitmap(image, bitmap, orientation);
        byId("compare-" + target + "-size").textContent = `${image.width} × ${image.height} px`;
      }
      return contents.byteLength;
    } finally {
      bitmap.close();
    }
  }

  function showLimit(measured?: MeasuredLimit | null) {
    if (!measured) return;
    setLocalizedText(limit, () => {
      const quality = measured.selected_quality != null
        ? t("Gewählte Qualität ") + measured.selected_quality
        : t("Kleinster Versuch ") + bytes(measured.smallest_bytes) + t(" bei Qualität ") + measured.smallest_quality;
      return t("Dateigrößenlimit ") + bytes(measured.max_bytes) + " · " + quality;
    });
    limit.hidden = false;
  }
  async function open({ source, destination, member, orientation, inputBytes, outputBytes }: ComparisonTarget, selection: Selection) {
    releaseTrial(request);
    const current = ++request;
    const preview = "inputIndex" in selection;
    clearImages();
    if (preview !== wasPreview) zoom.value = preview ? "fit" : "1";
    wasPreview = preview;
    setLocalizedText(byId("compare-title"), () => preview ? t("Bildvorschau") : t("Vorher / Nachher"));
    const afterLabel = () => preview ? t("Variante") : "Export";
    setLocalizedText(byId("compare-after-label"), afterLabel);
    for (const side of sides) {
      const path = side === "before" ? member ?? source : destination;
      const name = byId("compare-" + side + "-name");
      name.textContent = path.split(/[\\/]/).pop() || path;
      name.title = side === "before" && member ? source + "\n" + member : path;
    }
    const variantName = byId("compare-after-name").textContent;
    setStatus("loading", () => preview ? t("Variante „") + variantName + t("“ wird im Arbeitsspeicher erzeugt …")
      : t("Bildvergleich für „") + variantName + t("“ wird geladen …"));
    if (!dialog.open) dialog.showModal();
    closeButton.focus();
    for (const pane of images.querySelectorAll(".compare-viewport")) sizeObserver.observe(pane);
    watchResolution();
    let subject = () => t("Bildvorschau");
    let measured: Extract<TrialResult, { status: "ready" }> | undefined;
    let unreadSides: readonly Side[] = sides;
    let after = 0;
    try {
      if (preview) {
        trial = { id: selection.id, request: current };
        const args = { ...selection, request: current };
        let result = await invoke<OpeningResult>("preview_variant", args);
        if (current !== request) return;
        if (result.status === "measuring" || result.status === "rendering") {
          // Only the native pixel-preserving path can share a source decode across both canvases.
          const samePixels = result.status === "measuring";
          unreadSides = samePixels ? [] : ["after"];
          const beforeBytes = result.before_bytes;
          const cachedSize = result.status === "measuring" ? result.after_bytes : undefined;
          const drawing = loadSide(selection, "before", current, orientation, samePixels ? sides : ["before"]).then(length => {
            if (current !== request || length === undefined) return;
            if (samePixels) {
              setLocalizedText(byId("compare-before-bytes"), () => bytes(beforeBytes));
              if (cachedSize == null) {
                setStatus("measuring", () => t("Die exakte PNG-Dateigröße wird berechnet …"));
              }
              showImages();
            } else {
              showOriginal(beforeBytes, () => t("Die Ausgabevariante wird erzeugt …"));
            }
          });
          const measurement = cachedSize == null
            ? invoke<TrialResult>("measure_preview_variant", args)
            : Promise.resolve({ status: "ready" as const, before_bytes: beforeBytes, after_bytes: cachedSize });
          [, result] = await Promise.all([drawing, measurement]);
          if (current !== request) return;
        }
        if (result.status === "skipped") {
          clearImages();
          const { byte_limit, reason } = result;
          setStatus("skipped", () => byte_limit && byte_limit.selected_quality == null
            ? t("Der Export würde diese Variante überspringen, weil keine getestete Qualitätsstufe ins Limit passt.")
            : diagnostic(reason));
          showLimit(result.byte_limit);
          return;
        }
        measured = result;
        after = measured.after_bytes;
      }
      for (const side of unreadSides) {
        const name = byId("compare-" + side + "-name").textContent;
        subject = () => (side === "before" ? "Original" : afterLabel()) + " „" + name + "“";
        const length = await loadSide(selection, side, current, side === "before" ? orientation : 1);
        if (current !== request || length === undefined) return;
        if (side === "after") {
          after = measured?.after_bytes ?? outputBytes ?? length;
        } else if (canvas(side).width * canvas(side).height * 4 > 128 * 1024 * 1024) {
          showOriginal(measured?.before_bytes ?? inputBytes, () => t("Das Ausgabebild wird geladen …"));
        }
      }
    } catch (error) {
      if (current !== request) return;
      // A failed measurement can race a pending bitmap decode.
      request++;
      clearImages();
      setStatus("error", () => subject() + t(" kann nicht angezeigt werden. ") +
        (error instanceof Error ? t(error.message) : diagnostic(error)));
      return;
    } finally {
      releaseTrial(current);
    }
    // A PSD is drawn from a PNG of its composite. Show the original file size.
    const before = measured?.before_bytes ?? inputBytes;
    setLocalizedText(byId("compare-before-bytes"), () => bytes(before));
    setLocalizedText(byId("compare-after-bytes"), () => bytes(after));
    difference.replaceChildren(after === before ? localizedText(() => t("Gleiche Dateigröße"))
      : sizeDifferenceLabel({ delta_bytes: after - before, delta_percent: before ? 100 * (after - before) / before : null }));
    showLimit(measured?.byte_limit);
    setStatus("ready");
    showImages();
  }

  return { open, close, get visible() { return dialog.open; } };
}
