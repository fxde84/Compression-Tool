import { bindLanguage, t, uiLocale } from "./i18n";
export interface VariantConditions {
  source_formats?: string[];
  transparency?: "transparent" | "opaque";
  min_width?: number;
  min_height?: number;
}

const aliases: Record<string, string> = { jpg: "jpeg", jpe: "jpeg", tif: "tiff", heif: "heic" };
export function sourceFormat(value: string) {
  value = value.toLowerCase();
  return aliases[value] ?? value;
}

const openConditions = new WeakSet<object>();

export function bindVariantConditions(
  section: HTMLElement, variant: { when?: VariantConditions | null }, edited: () => void,
) {
  const panel = section.querySelector<HTMLDetailsElement>(".variant-conditions")!;
  const choices = panel.querySelector<HTMLElement>(".condition-format-choices")!;
  const transparency = panel.querySelector<HTMLSelectElement>(".variant-transparency")!;
  const summary = panel.querySelector<HTMLElement>(".variant-conditions-summary")!;
  const width = panel.querySelector<HTMLInputElement>(".variant-min-width")!;
  const height = panel.querySelector<HTMLInputElement>(".variant-min-height")!;
  const formats = document.querySelector<HTMLSelectElement>("#source-format")!.options;

  function summarize() {
    const when = variant.when;
    const allowed = when?.source_formats?.map(sourceFormat) ?? [];
    const labels = Array.from(formats).filter(option => allowed.includes(option.value)).map(option => option.text);
    const parts = [
      labels.join(" / "),
      when?.transparency && transparency.selectedOptions[0].text,
      when?.min_width && t("Breite ab ") + when.min_width.toLocaleString(uiLocale) + " px",
      when?.min_height && t("Höhe ab ") + when.min_height.toLocaleString(uiLocale) + " px",
    ].filter(Boolean);
    summary.textContent = parts.length ? " · " + parts.join(" · ") : "";
  }

  function save<K extends keyof VariantConditions>(key: K, value: VariantConditions[K]) {
    const when = variant.when ?? {};
    if (value === undefined) delete when[key];
    else when[key] = value;
    if (Object.keys(when).length) variant.when = when;
    else delete variant.when;
    summarize();
    edited();
  }

  const selected = new Set(variant.when?.source_formats?.map(sourceFormat));
  for (const { value, text } of formats) {
    if (!value) continue;
    const label = document.createElement("label");
    label.className = "editor-check";
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.value = value;
    checkbox.className = "variant-source-format";
    checkbox.checked = selected.has(value);
    label.append(checkbox, text);
    choices.append(label);
  }
  choices.onchange = () => {
    const values = Array.from(choices.querySelectorAll<HTMLInputElement>("input:checked"), item => item.value);
    save("source_formats", values.length ? values : undefined);
  };
  transparency.value = variant.when?.transparency ?? "";
  transparency.onchange = () => save("transparency", transparency.value as VariantConditions["transparency"] || undefined);
  function bindDimension(control: HTMLInputElement, key: "min_width" | "min_height") {
    control.value = String(variant.when?.[key] ?? "");
    control.oninput = () => save(key, control.value || control.validity.badInput ? control.valueAsNumber : undefined);
  }
  bindDimension(width, "min_width");
  bindDimension(height, "min_height");
  panel.open = openConditions.has(variant);
  panel.ontoggle = () => {
    if (panel.open) openConditions.add(variant);
    else openConditions.delete(variant);
  };
  bindLanguage(summary, summarize);
}
