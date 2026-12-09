import { englishDiagnostics } from "./locales/en-diagnostics";
import { englishHelp } from "./locales/en-help";
import { englishImages } from "./locales/en-images";
import { englishMedia } from "./locales/en-media";
import { englishUi } from "./locales/en-ui";

type Language = "de" | "en";
const preferenceKey = "compression-tool.language";
const english = new Map(Object.entries({ ...englishUi, ...englishImages, ...englishMedia, ...englishHelp }));
const diagnostics = new Map(Object.entries(englishDiagnostics));
const formattedDiagnostics: readonly [RegExp, string][] = [
  [/^Die Quelle ist (\d+) px breit\. Mindestbreite: (\d+) px\.$/, "The source is $1 px wide. Minimum width: $2 px."],
  [/^Die Quelle ist (\d+) px hoch\. Mindesthöhe: (\d+) px\.$/, "The source is $1 px high. Minimum height: $2 px."],
  [/^Quellformat ([A-Z0-9]+)\. Erlaubt: ([A-Z0-9, ]+)\.$/, "Source format $1. Allowed: $2."],
  [/^Die Zieldatei benötigt die Endung (\.[a-z0-9]+)\.$/, "The output file must have the $1 extension."],
  [/^FFmpeg-Encoder ([\w-]+) fehlt$/, "FFmpeg encoder $1 is missing"],
];

function savedLanguage(): Language {
  try { return localStorage.getItem(preferenceKey) === "en" ? "en" : "de"; }
  catch { return "de"; }
}

export const language = savedLanguage();
export const uiLocale = language === "en" ? "en-US" : "de-DE";

export function t(source: string, ...values: unknown[]): string {
  const message = language === "en" ? english.get(source) ?? source : source;
  return values.length ? message.replace(/\{(\d+)\}/g, (token, index: string) =>
    Number(index) < values.length ? String(values[Number(index)]) : token
  ) : message;
}

export function diagnostic(error: unknown): string {
  const message = error !== null && typeof error === "object" && "message" in error
    ? String(error.message) : String(error);
  if (language === "de") return message;
  return message.split("\n").map(line => {
    const exact = diagnostics.get(line);
    if (exact !== undefined) return exact;
    for (const [pattern, translation] of formattedDiagnostics) {
      if (pattern.test(line)) return line.replace(pattern, translation);
    }
    const parts = line.split(": ");
    for (let index = 0; index < parts.length; index++) {
      const translated = diagnostics.get(parts[index]);
      if (!translated) break;
      parts[index] = translated;
    }
    return parts.join(": ");
  }).join("\n");
}

// Localize the original markup before it contains job data, paths or user-entered text.
function translateMarkup(root: Document | DocumentFragment) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node.nodeValue ?? "";
    const source = text.trim();
    const localized = english.get(source.replace(/\s+/g, " "));
    node.nodeValue = english.get(text) ?? (localized === undefined ? text : text.replace(source, () => localized));
  }
  const attributes = ["aria-label", "title", "placeholder", "label", "data-description"];
  for (const element of root.querySelectorAll(attributes.map(name => "[" + name + "]").join(","))) {
    for (const name of attributes) {
      const source = element.getAttribute(name);
      if (source !== null) element.setAttribute(name, english.get(source.replace(/\s+/g, " ")) ?? source);
    }
  }
  for (const template of root.querySelectorAll("template")) translateMarkup(template.content);
}

export function initializeLanguage() {
  document.documentElement.lang = language;
  if (language === "en") translateMarkup(document);

  const select = document.querySelector<HTMLSelectElement>("#language")!;
  const status = document.getElementById("language-status")!;
  select.value = language;
  select.addEventListener("change", () => {
    try {
      localStorage.setItem(preferenceKey, select.value);
      status.textContent = t("Die Sprache wechselt beim nächsten App-Start.");
      status.hidden = select.value === language;
    } catch {
      select.value = language;
      status.textContent = t("Die Sprachwahl konnte nicht gespeichert werden.");
      status.hidden = false;
    }
  });
}
