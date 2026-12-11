import { bindLanguage, diagnostic, language, localizeFragment, onLanguageChange, t, uiLocale } from "./i18n";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { bindPhotoEdit, editDescription, type PhotoEdit } from "./photo-edit";
import { bindNameTokens } from "./name-tokens";
import { addVariantHelp } from "./help";
import { bindVariantConditions, sourceFormat, type VariantConditions } from "./variant-conditions";
import "./variant-editor.css";
import edgesTemplate from "../../../examples/fotokanten.json?raw";
import pixelExactTemplate from "../../../examples/kleinste-pixelgleiche-png.json?raw";

type SizeMode = "original" | "width" | "height" | "percent" | "short_edge" | "long_edge" | "box";
export type OriginalAction = "keep" | "replace" | "trash" | "delete";
type Measure = "width" | "height" | "percent" | "length";
export const pngPresets = new Map([
  ["adaptive", "Adaptiv · verlustfreies PNG"],
  ["fast_rgba", "Schnell · RGBA beibehalten"],
  ["smallest_pixel_exact", "Kleinste Dateigröße · pixelgenau"],
  ["smallest_pixel_exact_rgba", "Kleinste Dateigröße · pixelgenau, RGBA beibehalten"],
]);
export const resamplingFilters = new Map([
  ["smooth", "Geglättet"],
  ["nearest", "Nächster Nachbar"],
  ["lanczos3", "Detailbetont (Lanczos 3)"],
]);
interface Size extends Partial<Record<Measure, number | null>> {
  mode: SizeMode;
  fit?: string;
}
interface Resize {
  photo_edit?: PhotoEdit;
  size: Size;
  resampling?: string;
  allow_upscale?: boolean;
  metadata?: object;
}
interface Variant {
  when?: VariantConditions | null;
  label?: string | null;
  copy_original?: boolean;
  skip_if_larger?: boolean | null;
  format?: string | null;
  preset?: string | null;
  folder?: string;
  name?: string | null;
  resize?: Resize | null;
  quality?: number | null;
  max_bytes?: number | null;
  min_quality?: number | null;
}
interface RecipeDraft {
  schema_version: number;
  use_input_folder?: boolean;
  skip_if_larger?: boolean;
  original_action?: OriginalAction;
  name?: string | null;
  batch_title?: string | null;
  preserve_folders?: boolean;
  series_crop?: { padding: number } | null;
  copyright?: { value: string; mode?: "fill_missing" | "replace" } | null;
  outputs: Variant[];
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const fresh = (): RecipeDraft => ({ schema_version: 1, outputs: [{ format: "png" }] });
const templates: Record<string, string> = {
  edges: edgesTemplate, smallest_pixel_exact: pixelExactTemplate,
};
function templateDraft(template: string): RecipeDraft {
  if (template === "webp") return { schema_version: 1, outputs: [{ format: "webp" }] };
  if (templates[template]) return JSON.parse(templates[template]);
  return { schema_version: 1, outputs: [{}] };
}
export function readEditorRecipe(path: string) {
  return invoke<RecipeDraft>("read_editor_recipe", { path });
}
const measures: Record<SizeMode, Measure[]> = {
  original: [], width: ["width"], height: ["height"], percent: ["percent"],
  short_edge: ["length"], long_edge: ["length"], box: ["width", "height"],
};
const captions: Record<Measure, string> = { width: "Breite", height: "Höhe", length: "Kantenlänge", percent: "Prozentangabe" };
const lossyFormats = ["", "jpg", "jpeg", "jpe", "webp", "heic", "heif", "avif", "gif"];
function isJpeg(format?: string | null) {
  return ["jpg", "jpeg", "jpe"].includes(format ?? "");
}

function supportsByteLimit(format?: string | null) {
  return !format || isJpeg(format) || format === "webp";
}

function variantTitle(variant: Variant, index: number) {
  return variant.label?.trim() || t("Variante ") + (index + 1);
}

function variantSummary(variant: Variant, inheritedFormat: string) {
  if (variant.copy_original) return t("Bytegleiche Originalkopie");
  const size = variant.resize?.size;
  const measure = (value?: number | null) => value?.toLocaleString(uiLocale) ?? "…";
  let description = t("Originalgröße");
  switch (size?.mode) {
    case "width": description = measure(size.width) + t(" px breit"); break;
    case "height": description = measure(size.height) + t(" px hoch"); break;
    case "percent": description = measure(size.percent) + " %"; break;
    case "short_edge": description = t("Kurze Kante ") + measure(size.length) + " px"; break;
    case "long_edge": description = t("Lange Kante ") + measure(size.length) + " px"; break;
    case "box": description = measure(size.width) + " × " + measure(size.height) + " px"; break;
  }
  const limit = variant.max_bytes != null && Number.isFinite(variant.max_bytes)
    ? " · max. " + measure(variant.max_bytes) + t(" Byte") : "";
  const edit = variant.resize?.photo_edit;
  if (edit) {
    const steps = editDescription(edit);
    if (steps) description = size?.mode === "original" ? steps : steps + " → " + description;
  }
  return description + " · " + (variant.format?.toUpperCase() || inheritedFormat) + limit;
}

export function createRecipeEditor(
  onChange: () => void,
  withDialog: (action: () => Promise<void>) => Promise<void>,
  selectOwnDraft: () => void,
) {
  const name = byId<HTMLInputElement>("editor-name");
  const batchTitle = byId<HTMLInputElement>("editor-batch-title");
  const batchLabel = byId("editor-batch-label");
  const cropEnabled = byId<HTMLInputElement>("editor-series-crop");
  const cropPadding = byId<HTMLInputElement>("editor-series-padding");
  const cropPaddingField = byId("editor-series-padding-field");
  const preserve = byId<HTMLInputElement>("editor-preserve");
  const useInputFolder = byId<HTMLInputElement>("editor-use-input-folder");
  const skipIfLarger = byId<HTMLInputElement>("editor-skip-if-larger");
  const originalAction = byId<HTMLSelectElement>("editor-original-action");
  const originalHint = byId("editor-original-hint");
  const replaceHint = byId("editor-replace-hint");
  const variants = byId("editor-variants");
  const template = byId<HTMLTemplateElement>("variant-template");
  const save = byId<HTMLButtonElement>("editor-save");
  const fileStatus = byId("editor-file-status");
  const issue = byId("editor-issue");
  const copyrightEnabled = byId<HTMLInputElement>("editor-copyright-enabled");
  const copyrightFields = byId("editor-copyright-fields");
  const copyrightValue = byId<HTMLTextAreaElement>("editor-copyright-value");
  const copyrightMode = byId<HTMLSelectElement>("editor-copyright-mode");
  const recipeSelect = byId<HTMLSelectElement>("recipe");
  const recipeDescription = byId("recipe-description");
  const otherDrafts = document.createElement("optgroup");
  bindLanguage(otherDrafts, () => { otherDrafts.label = t("Weitere ungespeicherte Entwürfe"); });
  const sourceFormatLabels = new Map(Array.from(byId<HTMLSelectElement>("source-format").options,
    option => [option.value, option.text] as const));
  let selectedFormats = new Set<string>();
  let templateId = "original";
  let draft = templateDraft(templateId);
  function selectedRecipeTitle() {
    const option = recipeSelect.selectedOptions[0];
    return () => option.text;
  }
  let title = selectedRecipeTitle();
  let filePath = "";
  let dirty = false;
  let ownDraft = { draft: fresh(), title: () => t("Eigenes Rezept"), filePath: "", dirty: false };
  const retained = new Map<string, typeof ownDraft>();
  let draftNumber = 0;
  const expandedVariants = new WeakMap<Variant, boolean>();
  const expandedOptions = new WeakSet<Variant>();
  const pausedResize = new WeakMap<Variant, { resize: Resize; quality?: number; format?: string | null }>();
  const pausedProcessing = new WeakMap<Variant, Pick<Variant, "format" | "preset" | "resize" | "quality" | "max_bytes" | "min_quality" | "skip_if_larger">>();

  function inheritedName() {
    return t("Wie im Rezept · ") + (draft.name || "{name}");
  }

  function showBatchTitle() {
    const usesTitle = (pattern?: string | null) => pattern?.match(/{{|}}|{[^{}]*}/g)?.includes("{batch_title}");
    batchLabel.hidden = draft.batch_title == null && document.activeElement !== batchTitle &&
      !usesTitle(draft.name) && !draft.outputs.some(variant => usesTitle(variant.name));
  }

  let fileError: { error: unknown } | undefined;
  function showFileStatus(error?: { error: unknown }) {
    fileError = error;
    fileStatus.textContent = filePath ? filePath + (dirty ? t(" · Ungespeicherte Änderungen") : "") :
      templateId === "editor" ? t("Ungespeichertes Rezept") : "";
    if (error) fileStatus.textContent += " · " + diagnostic(error.error);
    fileStatus.hidden = !fileStatus.textContent;
    fileStatus.classList.toggle("editor-file-error", !!error);
  }

  function showOriginalAction() {
    originalAction.value = draft.original_action ?? "keep";
    originalHint.hidden = originalAction.value === "keep";
    replaceHint.hidden = originalAction.value !== "replace";
  }

  function fileDialog(action: () => Promise<void>) {
    return withDialog(async () => {
      try {
        await action();
      } catch (error) {
        showFileStatus({ error });
        throw error;
      }
    });
  }

  function setVariantOpen(section: Element, variant: Variant, open: boolean) {
    section.querySelector(".variant-toggle")!.setAttribute("aria-expanded", String(open));
    section.querySelector<HTMLElement>(".variant-body")!.hidden = !open;
    expandedVariants.set(variant, open);
  }

  function validate(revealIssue = true) {
    let message = "";
    if (draft.series_crop && !cropPadding.validity.valid) {
      if (revealIssue) byId<HTMLDetailsElement>("editor-advanced").open = true;
      message = t("Der Rand benötigt eine ganze Zahl zwischen 0 und 32.767 Quellpixeln.");
    }
    if (draft.copyright && !draft.copyright.value.trim()) {
      message = t("Bitte den Copyright-Vermerk für die ausgewählten Bilder eingeben.");
      if (revealIssue) byId<HTMLDetailsElement>("editor-advanced").open = true;
    }
    for (const [i, variant] of draft.outputs.entries()) {
      if (message) break;
      const badDimension = [variant.when?.min_width, variant.when?.min_height]
        .some(value => value != null && (!Number.isInteger(value) || value < 1 || value > 4294967295));
      if (badDimension) {
        if (revealIssue) {
          setVariantOpen(variants.children[i], variant, true);
          variants.children[i].querySelector<HTMLDetailsElement>(".variant-conditions")!.open = true;
        }
        message = variantTitle(variant, i) + t(" · Mindestmaße müssen ganze Pixelwerte zwischen 1 und 4.294.967.295 sein.");
        break;
      }
      const rect = variant.resize?.photo_edit?.crop;
      if (rect && Object.entries(rect).some(([key, n]) => !Number.isInteger(n) ||
          n < (key === "x" || key === "y" ? 0 : 1) || n > (key === "x" || key === "y" ? 65534 : 65535))) {
        message = t("Bitte Position und Größe des Ausschnitts in ganzen Pixeln eingeben.");
      }
      const size = variant.resize?.size;
      const mode = size?.mode ?? "original";
      for (const key of measures[mode]) {
        const n = size?.[key];
        if (n == null || !Number.isFinite(n) || n <= 0 ||
            (key !== "percent" && (!Number.isInteger(n) || n > 65535))) {
          message = t(captions[key]) + (key === "percent" ? t(" muss größer als null sein.") : t(" benötigt eine ganze Zahl von 1 bis 65.535 Pixeln."));
          break;
        }
      }
      if (!message && pngPresets.has(variant.preset ?? "") && variant.format && variant.format !== "png")
        message = t("Für diese Komprimierung bitte PNG als Ausgabeformat oder eine andere Komprimierung wählen.");
      if (!message && variant.max_bytes != null) {
        const min = isJpeg(variant.format) ? 1 : 0;
        if (pngPresets.has(variant.preset ?? ""))
          message = t("Das Dateigrößenlimit für JPEG und WebP benötigt eine andere Komprimierung als das gewählte PNG-Preset.");
        else if (!supportsByteLimit(variant.format))
          message = t("Das Dateigrößenlimit benötigt JPEG oder WebP. Bitte das Ausgabeformat ändern oder das Limit leeren.");
        else if (!Number.isSafeInteger(variant.max_bytes) || variant.max_bytes < 1)
          message = t("Bitte das Dateigrößenlimit als positive ganze Bytezahl bis 9.007.199.254.740.991 eingeben.");
        else if (variant.min_quality != null && (!Number.isInteger(variant.min_quality) || variant.min_quality < min || variant.min_quality > 100))
          message = t("Bitte eine ganzzahlige Mindestqualität von ") + min + t(" bis 100 eingeben.");
        else if (variant.min_quality != null && variant.quality != null && variant.min_quality > variant.quality)
          message = t("Die Mindestqualität darf höchstens so hoch sein wie die Höchstqualität.");
      }
      if (!message && variant.quality != null) {
        const min = isJpeg(variant.format) ? 1 : 0;
        const field = variants.children[i].querySelector<HTMLInputElement>(".variant-quality")!;
        if (!lossyFormats.includes(variant.format ?? ""))
          message = t("Das gewählte Format wird verlustfrei geschrieben. Bitte den Qualitätswert leeren.");
        else if (field.validity.badInput || !Number.isInteger(variant.quality) || variant.quality < min || variant.quality > 100)
          message = t("Bitte eine ganzzahlige Qualität von ") + min + t(" bis 100 eingeben.");
      } else if (!message && isJpeg(variant.format) && size && variant.max_bytes == null) {
        message = t("Die JPEG-Neukodierung benötigt eine ausdrücklich gewählte Qualität von 1 bis 100.");
      }
      if (message) {
        if (revealIssue) {
          setVariantOpen(variants.children[i], variant, true);
          variants.children[i].querySelector<HTMLDetailsElement>(".variant-options")!.open = true;
        }
        message = variantTitle(variant, i) + " · " + message;
        break;
      }
    }
    issue.textContent = message;
    issue.hidden = !message;
    save.disabled = !!message;
  }

  function edited() {
    activateDraft();
    dirty = true;
    showFileStatus();
    showBatchTitle();
    validate();
    onChange();
  }

  function showFormat(section: Element, variant: Variant) {
    const allowed = variant.when?.source_formats?.map(sourceFormat);
    const formats = Array.from(selectedFormats).filter(format => !allowed?.length || allowed.includes(format));
    const source = formats.length === 1 ? formats[0] : "";
    const label = source ? sourceFormatLabels.get(source) ?? source.toUpperCase() : "";
    const convertPsd = source === "psd" && !variant.copy_original;
    const inheritedFormat = convertPsd ? t("WebP (aus PSD)") : label || t("Quellformat");
    const option = section.querySelector<HTMLOptionElement>('.variant-format option[value=""]')!;
    option.text = convertPsd ? t("Wie Quelle (PSD → WebP)") : label ? t("Wie Quelle (") + label + ")" : t("Wie Quelle");
    section.querySelector(".variant-summary")!.textContent = variantSummary(variant, inheritedFormat);
  }

  function showRecipeDescription() {
    const option = recipeSelect.selectedOptions[0];
    let description = option.dataset.description ?? "";
    if (option.value === "original" && selectedFormats.has("psd")) {
      description = selectedFormats.size === 1
        ? t("Exportiert das gespeicherte Photoshop-Gesamtbild als WebP. Breite und Höhe bleiben gleich.")
        : t("Optimiert im Quellformat und exportiert Photoshop-Dateien als WebP. Breite und Höhe bleiben gleich.");
    }
    recipeDescription.textContent = description;
    recipeDescription.hidden = !description;
  }

  function setSelectedFormats(formats: Set<string>) {
    if (formats.size === selectedFormats.size && Array.from(formats).every(format => selectedFormats.has(format))) return;
    selectedFormats = formats;
    showRecipeDescription();
    draft.outputs.forEach((variant, index) => showFormat(variants.children[index], variant));
  }

  function renderVariant(variant: Variant, index: number) {
    const fragment = template.content.cloneNode(true) as DocumentFragment;
    localizeFragment(fragment);
    const section = fragment.firstElementChild as HTMLElement;
    const options = section.querySelector<HTMLDetailsElement>(".variant-options")!;
    options.open = expandedOptions.has(variant);
    options.ontoggle = () => {
      if (options.open) expandedOptions.add(variant);
      else expandedOptions.delete(variant);
    };
    const field = <T extends HTMLElement>(cls: string) => section.querySelector<T>(".variant-" + cls)!;
    const action = field<HTMLSelectElement>("action");
    const folder = field<HTMLInputElement>("folder");
    const variantName = field<HTMLInputElement>("name");
    const format = field<HTMLSelectElement>("format");
    const preset = field<HTMLSelectElement>("preset");
    function localizedOption(label: string, value: string) {
      const option = new Option("", value);
      bindLanguage(option, () => { option.text = t(label); });
      return option;
    }
    const pngOptions = Array.from(pngPresets, ([value, label]) => localizedOption(label, value));
    preset.append(...pngOptions);
    const mode = field<HTMLSelectElement>("mode");
    const fit = field<HTMLSelectElement>("fit");
    const filter = field<HTMLSelectElement>("filter");
    filter.append(...Array.from(resamplingFilters, ([value, label]) => localizedOption(label, value)));
    const upscale = field<HTMLInputElement>("upscale");
    const quality = field<HTMLInputElement>("quality");
    const maxBytes = field<HTMLInputElement>("max-bytes");
    const minQuality = field<HTMLInputElement>("min-quality");
    const qualityCaption = field("quality-caption");
    const skip = field<HTMLSelectElement>("skip-if-larger");
    const hint = field("hint");
    const body = field("body");
    const toggle = field<HTMLButtonElement>("toggle");
    const label = field<HTMLInputElement>("label");
    const heading = field("title");
    const remove = field<HTMLButtonElement>("remove");
    body.id = "variant-settings-" + (index + 1);
    toggle.setAttribute("aria-controls", body.id);
    setVariantOpen(section, variant, expandedVariants.get(variant) ?? index === 0);
    toggle.onclick = () => setVariantOpen(section, variant, body.hidden);

    function syncTitle() {
      const title = variantTitle(variant, index);
      heading.textContent = title;
      section.setAttribute("aria-label", title);
      remove.setAttribute("aria-label", title + t(" entfernen"));
    }
    label.value = variant.label ?? "";
    label.oninput = () => {
      const title = label.value.trim();
      if (title) variant.label = title;
      else delete variant.label;
      syncTitle();
      edited();
    };
    remove.disabled = draft.outputs.length === 1;
    remove.onclick = () => {
      draft.outputs.splice(index, 1);
      render();
      edited();
      const neighbour = variants.children[Math.min(index, draft.outputs.length - 1)];
      neighbour.querySelector<HTMLButtonElement>(".variant-toggle")!.focus();
    };

    // Imported aliases keep their exact recipe spelling until the user chooses a different format.
    if (variant.format && !Array.from(format.options).some(option => option.value === variant.format))
      format.add(new Option(variant.format.toUpperCase(), variant.format));
    folder.value = variant.folder ?? "";
    variantName.value = variant.name ?? "";
    variantName.oninput = () => {
      if (variantName.value) variant.name = variantName.value;
      else delete variant.name;
      edited();
    };
    bindNameTokens(variantName, field<HTMLSelectElement>("name-token"));
    action.onchange = () => {
      if (action.value === "copy_original") {
        const { format, preset, resize, quality, max_bytes, min_quality, skip_if_larger } = variant;
        pausedProcessing.set(variant, { format, preset, resize, quality, max_bytes, min_quality, skip_if_larger });
        for (const key of ["format", "preset", "resize", "quality", "max_bytes", "min_quality", "skip_if_larger"] as const) delete variant[key];
        variant.copy_original = true;
      } else {
        delete variant.copy_original;
        Object.assign(variant, pausedProcessing.get(variant));
        pausedProcessing.delete(variant);
      }
      syncSizeFields();
      edited();
    };
    skip.onchange = () => {
      if (skip.value === "") delete variant.skip_if_larger;
      else variant.skip_if_larger = skip.value === "true";
      edited();
    };
    folder.oninput = () => {
      if (folder.value) variant.folder = folder.value;
      else delete variant.folder;
      edited();
    };
    function qualityNeedsResize() {
      return variant.max_bytes == null && lossyFormats.includes(variant.format ?? "") && variant.format !== "webp";
    }

    function applyQualityAtOriginalSize() {
      if (variant.resize || !qualityNeedsResize() || variant.quality == null ||
          !Number.isInteger(variant.quality) || variant.quality < (isJpeg(variant.format) ? 1 : 0) || variant.quality > 100)
        return false;
      variant.resize = { ...pausedResize.get(variant)?.resize, size: { mode: "percent", percent: 100 } };
      pausedResize.delete(variant);
      return true;
    }

    function syncQualityControls() {
      const limited = variant.max_bytes != null;
      const copying = !!variant.copy_original;
      const jpeg = isJpeg(variant.format);
      maxBytes.parentElement!.hidden = copying || (!supportsByteLimit(variant.format) && !limited);
      minQuality.parentElement!.hidden = copying || !limited;
      minQuality.min = jpeg ? "1" : "0";
      minQuality.placeholder = !variant.format ? t("Je nach Format") : minQuality.min;
      quality.parentElement!.hidden = copying || (!lossyFormats.includes(variant.format ?? "") && variant.quality == null);
      qualityCaption.textContent = limited ? t("Höchstqualität") : t("Qualität (verlustbehaftet)");
      quality.min = minQuality.min;
      quality.placeholder = limited ? "100" : jpeg && variant.resize ? t("1–100 erforderlich") : t("Ohne Qualitätswert");
    }

    const syncPhotoEdit = bindPhotoEdit(section, edit => {
      if (edit) {
        variant.resize ??= { size: { mode: "original" } };
        variant.resize.photo_edit = edit;
      } else if (variant.resize) {
        delete variant.resize.photo_edit;
        if (variant.resize.size.mode === "original" && Object.keys(variant.resize).length === 1)
          delete variant.resize;
      }
      syncQualityControls();
      syncHint();
      edited();
    });

    function syncSizeFields() {
      const resize = variant.resize;
      const copying = !!variant.copy_original;
      syncPhotoEdit(resize?.photo_edit, copying);
      field<HTMLFieldSetElement>("encoding").hidden = copying;
      action.value = copying ? "copy_original" : "process";
      format.value = variant.format ?? "";
      skip.value = variant.skip_if_larger == null ? "" : String(variant.skip_if_larger);
      for (const control of [mode, format, preset, skip]) control.parentElement!.hidden = copying;
      const pngOutput = !variant.format || variant.format === "png";
      for (const option of pngOptions) {
        option.disabled = !pngOutput;
        option.hidden = !pngOutput;
      }
      preset.value = variant.preset ?? "fast";
      const current = resize?.size.mode ?? "original";
      mode.value = current;
      for (const key of ["width", "height", "percent", "length"] as const) {
        const control = field<HTMLInputElement>(key);
        control.parentElement!.hidden = !measures[current].includes(key);
        const number = resize?.size[key];
        control.value = number == null ? "" : String(number);
        control.oninput = () => {
          variant.resize!.size[key] = Number.isFinite(control.valueAsNumber) ? control.valueAsNumber : null;
          syncHint();
          edited();
        };
      }
      fit.parentElement!.hidden = current !== "box";
      fit.value = resize?.size.fit ?? "contain";
      filter.parentElement!.hidden = current === "original";
      filter.value = resize?.resampling ?? "smooth";
      upscale.parentElement!.hidden = current === "original";
      upscale.checked = resize?.allow_upscale ?? false;
      syncQualityControls();
      quality.value = variant.quality == null ? "" : String(variant.quality);
      maxBytes.value = variant.max_bytes == null ? "" : String(variant.max_bytes);
      minQuality.value = variant.min_quality == null ? "" : String(variant.min_quality);
      syncHint();
    }

    function syncHint() {
      showFormat(section, variant);
      if (variant.copy_original) {
        hint.textContent = t("Die Kopie übernimmt Dateiformat und Metadaten der Quelle. Der Export prüft ihre SHA-256-Prüfsumme.");
        hint.hidden = false;
        return;
      }
      const resize = variant.resize;
      const notes = [];
      if (pngPresets.has(variant.preset ?? "") && !variant.format)
        notes.push(t("Bei „Wie Quelle“ benötigt dieser PNG-Modus PNG-Originale."));
      if (variant.preset === "adaptive")
        notes.push(t("Bei wenigen Farben kann die Ausgabe eine exakte Palette verwenden. Alle Farb- und Alphawerte bleiben erhalten."));
      if (variant.preset === "fast_rgba" || variant.preset === "smallest_pixel_exact_rgba")
        notes.push(t("Das Ausgangsbild oder das skalierte Bild muss als RGBA vorliegen."));
      if (variant.max_bytes != null)
        notes.push(t("Für das Dateigrößenlimit komprimiert die App das Bild verlustbehaftet. Sie probiert verschiedene Qualitätsstufen aus und behält die Bildmaße bei."));
      else if (isJpeg(variant.format) && !resize)
        notes.push(t("Ohne Qualitätswert optimiert die App das vorhandene JPEG. Bei einer gewählten Qualität von 1 bis 100 kodiert sie es mit denselben Bildmaßen neu."));
      if (variant.max_bytes == null && resize?.size.mode === "percent" && resize.size.percent === 100 && !resize.photo_edit && variant.quality != null)
        notes.push(t("Die gewählte Qualität kodiert das Bild in Originalmaßen neu."));
      if (!resize?.photo_edit && resize?.metadata && Object.keys(resize.metadata).length)
        notes.push(t("„Originalgröße“ schaltet die Skalierungs- und Metadatenregeln aus. Mit 100 % bleiben sie aktiv."));
      const paused = pausedResize.get(variant);
      if (paused?.resize.metadata && Object.keys(paused.resize.metadata).length)
        notes.push(t("Die Metadatenregeln der Skalierung sind ausgeschaltet. Ein Wechsel zu einem Größenmodus übernimmt sie wieder."));
      if (paused?.quality != null && paused.format === variant.format)
        notes.push(t("Für die Originaloptimierung ist die verlustbehaftete Qualität ausgeschaltet."));
      hint.textContent = notes.join(" ");
      hint.hidden = !notes.length;
    }
    format.onchange = () => {
      if (format.value) variant.format = format.value;
      else delete variant.format;
      if (pngPresets.has(variant.preset ?? "") && variant.format && variant.format !== "png")
        delete variant.preset;
      applyQualityAtOriginalSize();
      syncSizeFields();
      edited();
    };
    preset.onchange = () => {
      variant.preset = preset.value;
      syncHint();
      edited();
    };
    mode.onchange = () => {
      const next = mode.value as SizeMode;
      if (next === "original") {
        if (variant.resize?.photo_edit) {
          variant.resize.size = { mode: "original" };
        } else if (variant.resize) {
          const quality = qualityNeedsResize() ? variant.quality ?? undefined : undefined;
          pausedResize.set(variant, { resize: variant.resize, quality, format: variant.format });
          if (quality != null) delete variant.quality;
          delete variant.resize;
        }
      } else {
        const paused = pausedResize.get(variant);
        const previous = variant.resize ?? paused?.resize;
        const size: Size = previous?.size.mode === next ? previous.size : { mode: next };
        for (const key of measures[next]) size[key] ??= previous?.size[key] ?? (key === "percent" ? 100 : 512);
        variant.resize = { ...previous, size };
        if (paused?.quality != null && paused.format === variant.format && variant.quality == null)
          variant.quality = paused.quality;
        pausedResize.delete(variant);
      }
      syncSizeFields();
      edited();
    };
    fit.onchange = () => { variant.resize!.size.fit = fit.value; edited(); };
    filter.onchange = () => { variant.resize!.resampling = filter.value; edited(); };
    upscale.onchange = () => { variant.resize!.allow_upscale = upscale.checked; edited(); };
    maxBytes.oninput = () => {
      if (maxBytes.value || maxBytes.validity.badInput) {
        variant.max_bytes = maxBytes.valueAsNumber;
      } else {
        delete variant.max_bytes;
        delete variant.min_quality;
        minQuality.value = "";
      }
      if (applyQualityAtOriginalSize()) syncSizeFields();
      else { syncQualityControls(); syncHint(); }
      edited();
    };
    minQuality.oninput = () => {
      if (minQuality.value || minQuality.validity.badInput) variant.min_quality = minQuality.valueAsNumber;
      else delete variant.min_quality;
      edited();
    };
    quality.oninput = () => {
      if (!quality.value && !quality.validity.badInput) delete variant.quality;
      else variant.quality = quality.valueAsNumber;
      if (applyQualityAtOriginalSize()) syncSizeFields();
      else syncHint();
      edited();
    };
    syncSizeFields();
    bindVariantConditions(section, variant, () => {
      showFormat(section, variant);
      edited();
    });
    bindLanguage(section, () => {
      syncTitle();
      label.placeholder = t("Variante ") + (index + 1);
      variantName.placeholder = inheritedName();
      syncQualityControls();
      syncHint();
    });
    addVariantHelp(section);
    return section;
  }

  function render() {
    showRecipeDescription();
    name.value = draft.name ?? "";
    batchTitle.value = draft.batch_title ?? "";
    showBatchTitle();
    cropEnabled.checked = !!draft.series_crop;
    cropPaddingField.hidden = !draft.series_crop;
    cropPadding.value = String(draft.series_crop?.padding ?? 0);
    preserve.checked = draft.preserve_folders ?? true;
    useInputFolder.checked = draft.use_input_folder ?? false;
    skipIfLarger.checked = draft.skip_if_larger ?? false;
    showOriginalAction();
    copyrightEnabled.checked = !!draft.copyright;
    copyrightFields.hidden = !draft.copyright;
    copyrightValue.value = draft.copyright?.value ?? "";
    copyrightMode.value = draft.copyright?.mode ?? "fill_missing";
    variants.replaceChildren(...draft.outputs.map(renderVariant));
    showFileStatus();
    validate();
  }

  function rememberDraft() {
    if (!ownDraft.dirty) return;
    const number = ++draftNumber;
    const key = "draft-" + number;
    const saved = ownDraft;
    retained.set(key, saved);
    const option = new Option("", key);
    bindLanguage(option, () => {
      const label = saved.filePath.split(/[\\/]/).pop() || saved.title();
      option.text = label + t(" · Entwurf ") + number;
    });
    otherDrafts.append(option);
    if (!otherDrafts.isConnected) recipeSelect.append(otherDrafts);
  }

  function activateDraft(replacing = false) {
    if (templateId === "editor") {
      if (!replacing) return;
      ownDraft = { draft, title, filePath, dirty };
    }
    rememberDraft();
    templateId = "editor";
    selectOwnDraft();
    showRecipeDescription();
  }

  function selectTemplate(id: string) {
    if (templateId === "editor") ownDraft = { draft, title, filePath, dirty };
    const restored = retained.get(id);
    if (restored) {
      rememberDraft();
      retained.delete(id);
      otherDrafts.querySelector(`option[value="${id}"]`)!.remove();
      if (!otherDrafts.children.length) otherDrafts.remove();
      ownDraft = restored;
      id = "editor";
      selectOwnDraft();
    }
    templateId = id;
    if (id === "editor") ({ draft, title, filePath, dirty } = ownDraft);
    else {
      draft = templateDraft(id);
      title = selectedRecipeTitle();
      filePath = "";
      dirty = false;
    }
    render();
  }

  function setFile(path: string, loaded: RecipeDraft) {
    // Preview re-reads linked recipes. Keep the current panels when the file is unchanged.
    if (path && path === filePath && !dirty && JSON.stringify(draft) === JSON.stringify(loaded)) {
      showFileStatus();
      return;
    }
    draft = loaded;
    filePath = path;
    dirty = false;
    render();
  }

  copyrightEnabled.onchange = () => {
    copyrightFields.hidden = !copyrightEnabled.checked;
    if (copyrightEnabled.checked) {
      draft.copyright = { value: copyrightValue.value, mode: "fill_missing" };
      copyrightMode.value = "fill_missing";
      copyrightValue.focus();
    } else delete draft.copyright;
    edited();
  };
  copyrightValue.oninput = () => { draft.copyright!.value = copyrightValue.value; edited(); };
  copyrightMode.onchange = () => {
    draft.copyright!.mode = copyrightMode.value === "replace" ? "replace" : "fill_missing";
    edited();
  };
  name.oninput = () => {
    if (name.value) draft.name = name.value;
    else delete draft.name;
    variants.querySelectorAll<HTMLInputElement>(".variant-name").forEach(field => { field.placeholder = inheritedName(); });
    edited();
  };
  batchTitle.oninput = () => {
    if (batchTitle.value) draft.batch_title = batchTitle.value;
    else delete draft.batch_title;
    edited();
  };
  batchTitle.onblur = showBatchTitle;
  bindNameTokens(name, byId<HTMLSelectElement>("name-token"));
  cropEnabled.onchange = () => {
    cropPaddingField.hidden = !cropEnabled.checked;
    if (cropEnabled.checked) {
      draft.series_crop = { padding: cropPadding.valueAsNumber };
    } else {
      delete draft.series_crop;
    }
    edited();
  };
  cropPadding.oninput = () => {
    if (draft.series_crop) {
      draft.series_crop.padding = cropPadding.valueAsNumber;
      edited();
    }
  };
  preserve.onchange = () => { draft.preserve_folders = preserve.checked; edited(); };
  useInputFolder.onchange = () => { draft.use_input_folder = useInputFolder.checked; edited(); };
  skipIfLarger.onchange = () => { draft.skip_if_larger = skipIfLarger.checked; edited(); };
  originalAction.onchange = () => {
    draft.original_action = originalAction.value as OriginalAction;
    showOriginalAction();
    edited();
  };
  byId("editor-new").onclick = () => {
    activateDraft(true);
    title = () => t("Eigenes Rezept");
    setFile("", fresh());
    onChange();
  };
  byId("editor-add").onclick = () => {
    let number = draft.outputs.length + 1;
    const folders = new Set(draft.outputs.map(v => v.folder?.toLowerCase()));
    while (folders.has("variante-" + number)) number++;
    const format = draft.copyright ? {} : { format: "png" };
    const variant = { ...format, folder: "Variante-" + number };
    expandedVariants.set(variant, true);
    draft.outputs.push(variant);
    render();
    edited();
    variants.lastElementChild!.querySelector<HTMLSelectElement>(".variant-format")!.focus();
  };
  byId("editor-open").onclick = () => fileDialog(async () => {
    const path = await open({ title: t("Rezept zum Bearbeiten öffnen"), multiple: false,
      filters: [{ name: t("JSON-Rezept"), extensions: ["json"] }] });
    if (!path) return;
    const loaded = await readEditorRecipe(path);
    activateDraft(true);
    setFile(path, loaded);
    onChange();
  });
  save.onclick = () => fileDialog(async () => {
    const path = await invoke<string | null>("save_editor_recipe", { draft, english: language === "en" });
    if (!path) return;
    activateDraft();
    filePath = path;
    dirty = false;
    showFileStatus();
  });
  render();
  onLanguageChange(() => {
    showRecipeDescription();
    showFileStatus(fileError);
    validate(false);
  });
  return { get draft() { return draft; }, get valid() { return issue.hidden; }, selectTemplate, setFile, setSelectedFormats };
}
