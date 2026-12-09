import { t, uiLocale } from "./i18n";
export interface SizeChange {
  delta_bytes: number;
  delta_percent: number | null;
}

const integers = new Intl.NumberFormat(uiLocale);
const decimals = new Intl.NumberFormat(uiLocale, { maximumFractionDigits: 2 });

export const mib = (bytes: number) => integers.format(Math.ceil(bytes / 1048576)) + " MiB";
export const bytes = (value: number) => value === 1 ? t("1 Byte") : integers.format(value) + t(" Byte");

export function compactBytes(value: number) {
  if (value < 1024) return integers.format(value) + " B";
  if (value < 1048576) return decimals.format(value / 1024) + " KiB";
  if (value < 1073741824) return decimals.format(value / 1048576) + " MiB";
  return decimals.format(value / 1073741824) + " GiB";
}

export function sizeDifference(change: SizeChange) {
  const difference = bytes(Math.abs(change.delta_bytes));
  const percent = change.delta_percent === null ? null : Math.abs(change.delta_percent);
  const amount = percent !== null && percent > 0 && percent < 0.01 ? "< " + decimals.format(0.01) :
    percent === null ? null : decimals.format(percent);
  const comparison = amount === null ? difference : difference + " (" + amount + " %)";
  if (change.delta_bytes < 0) return comparison + t(" Ersparnis");
  if (change.delta_bytes > 0) return comparison + t(" Zuwachs");
  return comparison;
}

export function sizeDifferenceLabel(change: SizeChange) {
  const label = document.createElement("span");
  label.textContent = sizeDifference(change);
  label.toggleAttribute("data-savings", change.delta_bytes < 0);
  return label;
}
