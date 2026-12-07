import { invoke } from "@tauri-apps/api/core";
import { bytes, sizeDifference } from "./file-size";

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
    byId("compare-scale-note").textContent = fit
      ? "Jedes Bild wird vollständig angezeigt. Wähle 1:1, um beide Bilder im selben Maßstab zu prüfen."
      : "Beide Bilder haben denselben Maßstab. Bei 1:1 entspricht ein Bildpixel einem Bildschirmpixel.";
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
      byId("compare-" + side + "-size").textContent = "";
      byId("compare-" + side + "-bytes").textContent = "";
    }
  }
  function releaseTrial(current: number) {
    if (trial?.request !== current) return;
    void invoke("release_variant_preview", { ...trial }).catch(() => {});
    trial = undefined;
  }
  function close() {
    if (!dialog.open) return;
    releaseTrial(request);
    request++;
    sizeObserver.disconnect();
    resolution?.removeEventListener("change", watchResolution);
    resolution = undefined;
    clearImages();
    status.dataset.state = "closed";
    status.textContent = "";
    status.hidden = true;
    dialog.close();
  }
  closeButton.onclick = close;
  dialog.oncancel = event => {
    event.preventDefault();
    close();
  };

  async function loadSide(selection: Selection, side: Side, current: number, orientation: number) {
    const contents = "index" in selection
      ? await invoke<ArrayBuffer>("comparison_image", { ...selection, side })
      : await invoke<ArrayBuffer>("preview_variant_image", { id: selection.id, request: current, side });
    if (current !== request) return;
    const bitmap = await createImageBitmap(new Blob([contents], { type: mimeType(contents) }), { imageOrientation: "from-image" });
    try {
      if (current !== request) return;
      const image = canvas(side);
      showBitmap(image, bitmap, orientation);
      byId("compare-" + side + "-size").textContent = `${image.width} × ${image.height} px`;
      return contents.byteLength;
    } finally {
      bitmap.close();
    }
  }

  function showLimit(measured?: MeasuredLimit | null) {
    if (!measured) return;
    const quality = measured.selected_quality != null
      ? "Gewählte Qualität " + measured.selected_quality
      : "Kleinster Versuch " + bytes(measured.smallest_bytes) + " bei Qualität " + measured.smallest_quality;
    limit.textContent = "Dateigrößenlimit " + bytes(measured.max_bytes) + " · " + quality;
    limit.hidden = false;
  }
  async function open({ source, destination, member, orientation, inputBytes, outputBytes }: ComparisonTarget, selection: Selection) {
    releaseTrial(request);
    const current = ++request;
    const preview = "inputIndex" in selection;
    clearImages();
    if (preview !== wasPreview) zoom.value = preview ? "fit" : "1";
    wasPreview = preview;
    byId("compare-title").textContent = preview ? "Bildvorschau" : "Vorher / Nachher";
    byId("compare-after-label").textContent = preview ? "Variante" : "Export";
    for (const side of sides) {
      const path = side === "before" ? member ?? source : destination;
      const name = byId("compare-" + side + "-name");
      name.textContent = path.split(/[\\/]/).pop() || path;
      name.title = side === "before" && member ? source + "\n" + member : path;
    }
    status.dataset.state = "loading";
    const variantName = byId("compare-after-name").textContent;
    status.textContent = preview ? "Variante „" + variantName + "“ wird im Arbeitsspeicher erzeugt …"
      : "Bildvergleich für „" + variantName + "“ wird geladen …";
    status.hidden = false;
    if (!dialog.open) dialog.showModal();
    closeButton.focus();
    for (const pane of images.querySelectorAll(".compare-viewport")) sizeObserver.observe(pane);
    watchResolution();
    let subject = "Bildvorschau";
    let measured: Extract<TrialResult, { status: "ready" }> | undefined;
    let after = 0;
    try {
      if (preview) {
        trial = { id: selection.id, request: current };
        const result = await invoke<TrialResult>("preview_variant", { ...selection, request: current });
        if (current !== request) return;
        if (result.status === "skipped") {
          status.dataset.state = "skipped";
          status.textContent = result.byte_limit && result.byte_limit.selected_quality == null
            ? "Der Export würde diese Variante überspringen, weil keine getestete Qualitätsstufe ins Limit passt."
            : result.reason;
          showLimit(result.byte_limit);
          return;
        }
        measured = result;
      }
      for (const side of sides) {
        const label = side === "before" ? "Original" : byId("compare-after-label").textContent;
        subject = label + " „" + byId("compare-" + side + "-name").textContent + "“";
        const length = await loadSide(selection, side, current, side === "before" ? orientation : 1);
        if (current !== request || length === undefined) return;
        if (side === "after") after = measured?.after_bytes ?? outputBytes ?? length;
      }
    } catch (error) {
      if (current !== request) return;
      clearImages();
      status.dataset.state = "error";
      const detail = error instanceof Error ? error.message : String(error);
      status.textContent = subject + " kann nicht angezeigt werden. " + detail;
      return;
    } finally {
      releaseTrial(current);
    }
    // A PSD is drawn from a PNG of its composite. Show the original file size.
    const before = measured?.before_bytes ?? inputBytes;
    byId("compare-before-bytes").textContent = bytes(before);
    byId("compare-after-bytes").textContent = bytes(after);
    difference.textContent = after === before ? "Gleiche Dateigröße"
      : sizeDifference({ delta_bytes: after - before, delta_percent: before ? 100 * (after - before) / before : null });
    showLimit(measured?.byte_limit);
    status.dataset.state = "ready";
    status.textContent = "";
    status.hidden = true;
    images.hidden = false;
    applyZoom();
    for (const pane of images.querySelectorAll(".compare-viewport")) pane.scrollTo(0, 0);
  }

  return { open, close, get visible() { return dialog.open; } };
}
