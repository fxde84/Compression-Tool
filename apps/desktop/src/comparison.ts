import { invoke } from "@tauri-apps/api/core";

type Side = "before" | "after";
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
  const zoom = byId<HTMLSelectElement>("compare-zoom");
  const background = byId<HTMLSelectElement>("compare-background");
  const closeButton = byId<HTMLButtonElement>("compare-close");
  const canvas = (side: Side) => byId<HTMLCanvasElement>("compare-" + side);
  let request = 0;
  let resolution: MediaQueryList | undefined;

  function applyZoom() {
    const scale = Number(zoom.value) / window.devicePixelRatio;
    for (const side of sides) {
      const image = canvas(side);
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
    for (const side of sides) {
      const image = canvas(side);
      image.width = image.height = 0;
      byId("compare-" + side + "-size").textContent = "";
    }
  }
  function close() {
    if (!dialog.open) return;
    request++;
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

  async function loadSide(id: number, index: number, side: Side, current: number, orientation: number) {
    const bytes = await invoke<ArrayBuffer>("comparison_image", { id, index, side });
    if (current !== request) return;
    const bitmap = await createImageBitmap(new Blob([bytes], { type: mimeType(bytes) }), { imageOrientation: "from-image" });
    try {
      if (current !== request) return;
      const image = canvas(side);
      showBitmap(image, bitmap, orientation);
      byId("compare-" + side + "-size").textContent = `${image.width} × ${image.height} px`;
    } finally {
      bitmap.close();
    }
  }

  async function open(id: number, index: number, source: string, destination: string, orientation: number, member?: string) {
    const current = ++request;
    clearImages();
    for (const side of sides) {
      const path = side === "before" ? member ?? source : destination;
      const name = byId("compare-" + side + "-name");
      name.textContent = path.split(/[\\/]/).pop() || path;
      name.title = side === "before" && member ? source + "\n" + member : path;
    }
    status.dataset.state = "loading";
    status.textContent = "Bildvergleich für „" + byId("compare-after-name").textContent + "“ wird geladen …";
    status.hidden = false;
    if (!dialog.open) dialog.showModal();
    closeButton.focus();
    watchResolution();
    for (const side of sides) {
      try {
        await loadSide(id, index, side, current, side === "before" ? orientation : 1);
      } catch (error) {
        if (current !== request) return;
        clearImages();
        const detail = error instanceof Error ? error.message : String(error);
        status.dataset.state = "error";
        const name = byId("compare-" + side + "-name").textContent;
        status.textContent = `${side === "before" ? "Original" : "Export"} „${name}“ kann nicht angezeigt werden. ${detail}`;
        return;
      }
      if (current !== request) return;
    }
    applyZoom();
    status.dataset.state = "ready";
    status.textContent = "";
    status.hidden = true;
    images.hidden = false;
    for (const pane of images.querySelectorAll(".compare-viewport")) pane.scrollTo(0, 0);
  }

  return { open, close, get visible() { return dialog.open; } };
}
