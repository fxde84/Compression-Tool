import { language, setLocalizedText, t } from "./i18n";
export interface SizeChange {
  delta_bytes: number;
  delta_percent: number | null;
}

const numberFormats = {
  de: new Intl.NumberFormat("de-DE", { maximumFractionDigits: 2 }),
  en: new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 }),
};

export const formatNumber = (value: number) => numberFormats[language].format(value);

export const mib = (bytes: number) => formatNumber(Math.ceil(bytes / 1048576)) + " MiB";
export const bytes = (value: number) => value === 1 ? t("1 Byte") : formatNumber(value) + t(" Byte");

export function compactBytes(value: number) {
  if (value < 1024) return formatNumber(value) + " B";
  if (value < 1048576) return formatNumber(value / 1024) + " KiB";
  if (value < 1073741824) return formatNumber(value / 1048576) + " MiB";
  return formatNumber(value / 1073741824) + " GiB";
}

export function sizeDifference(change: SizeChange) {
  const difference = bytes(Math.abs(change.delta_bytes));
  const percent = change.delta_percent === null ? null : Math.abs(change.delta_percent);
  const amount = percent !== null && percent > 0 && percent < 0.01 ? "< " + formatNumber(0.01) :
    percent === null ? null : formatNumber(percent);
  const comparison = amount === null ? difference : difference + " (" + amount + " %)";
  if (change.delta_bytes < 0) return comparison + t(" Ersparnis");
  if (change.delta_bytes > 0) return comparison + t(" Zuwachs");
  return comparison;
}

export function sizeDifferenceLabel(change: SizeChange) {
  const label = document.createElement("span");
  setLocalizedText(label, () => sizeDifference(change));
  label.toggleAttribute("data-savings", change.delta_bytes < 0);
  return label;
}
