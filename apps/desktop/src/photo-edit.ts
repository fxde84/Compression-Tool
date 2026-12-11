import { t } from "./i18n";

export interface PhotoEdit {
  rotation?: number;
  order?: "crop_then_rotate" | "rotate_then_crop";
  crop?: { x: number; y: number; width: number; height: number } | null;
}

export function editDescription(edit: PhotoEdit) {
  const turn = edit.rotation ? t("Drehung um {0}° im Uhrzeigersinn", edit.rotation) : "";
  const rect = edit.crop;
  const pixel = (n: number) => Number.isInteger(n) ? String(n) : "…";
  const crop = rect ? t("Ausschnitt {0} × {1} px ab x={2}, y={3}",
    pixel(rect.width), pixel(rect.height), pixel(rect.x), pixel(rect.y)) : "";
  return (edit.order === "crop_then_rotate" ? [crop, turn] : [turn, crop]).filter(Boolean).join(" → ");
}

export function bindPhotoEdit(section: HTMLElement, change: (edit?: PhotoEdit) => void) {
  const field = <T extends HTMLElement>(name: string) => section.querySelector<T>(".variant-" + name)!;
  const rotation = field<HTMLSelectElement>("rotation");
  const order = field<HTMLSelectElement>("edit-order");
  const enabled = field<HTMLInputElement>("crop-enabled");
  const fields = field("crop-fields");
  const keys = ["x", "y", "width", "height"] as const;
  const input = (key: typeof keys[number]) => field<HTMLInputElement>("crop-" + key);

  function visibility() {
    fields.hidden = !enabled.checked;
    order.parentElement!.hidden = !enabled.checked || rotation.value === "0";
  }
  function update() {
    visibility();
    const degrees = Number(rotation.value);
    const crop = enabled.checked ? {
      x: input("x").valueAsNumber, y: input("y").valueAsNumber,
      width: input("width").valueAsNumber, height: input("height").valueAsNumber,
    } : undefined;
    change(degrees || crop ? { rotation: degrees, crop, order: order.value as PhotoEdit["order"] } : undefined);
  }
  rotation.onchange = order.onchange = enabled.onchange = update;
  for (const key of keys) input(key).oninput = update;

  return (edit: PhotoEdit | undefined, copying: boolean) => {
    field("photo-edit").hidden = copying;
    rotation.value = String(edit?.rotation ?? 0);
    order.value = edit?.order ?? "rotate_then_crop";
    enabled.checked = !!edit?.crop;
    for (const key of keys) {
      const value = edit?.crop?.[key] ?? (key === "x" || key === "y" ? 0 : undefined);
      input(key).value = value != null && Number.isFinite(value) ? String(value) : "";
    }
    visibility();
  };
}
