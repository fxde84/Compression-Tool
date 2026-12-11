import { englishDiagnostics } from "./locales/en-diagnostics";
import { englishHelp } from "./locales/en-help";
import { englishImages } from "./locales/en-images";
import { englishMedia } from "./locales/en-media";
import { englishUi } from "./locales/en-ui";

type Language = "de" | "en";
type LanguagePreference = Language | "system";

declare global {
  interface Window { __FX_SYSTEM_LANGUAGE__?: string }
}
const preferenceKey = "compression-tool.language";
const english = new Map(Object.entries({ ...englishUi, ...englishImages, ...englishMedia, ...englishHelp }));
const diagnostics = new Map(Object.entries(englishDiagnostics));
const formattedDiagnostics: readonly [RegExp, string][] = [
  [/^Die Quelle ist (\d+) px breit\. Mindestbreite: (\d+) px\.$/, "The source is $1 px wide. Minimum width: $2 px."],
  [/^Die Quelle ist (\d+) px hoch\. Mindesthöhe: (\d+) px\.$/, "The source is $1 px high. Minimum height: $2 px."],
  [/^Quellformat ([A-Z0-9]+)\. Erlaubt: ([A-Z0-9, ]+)\.$/, "Source format $1. Allowed: $2."],
  [/^Die Zieldatei benötigt die Endung (\.[a-z0-9]+)\.$/, "The output file must have the $1 extension."],
  [/Ausschnitt liegt außerhalb des Bildes \((\d+) × (\d+) px\)/, "Crop rectangle is outside the image ($1 × $2 px)"],
  [/^FFmpeg-Encoder ([\w-]+) fehlt$/, "FFmpeg encoder $1 is missing"],
];

function savedPreference(): LanguagePreference {
  try {
    const saved = localStorage.getItem(preferenceKey);
    if (saved === "de" || saved === "en") return saved;
  } catch { /* Use the system language if local storage is unavailable. */ }
  return "system";
}

function resolveLanguage(preference: LanguagePreference): Language {
  if (preference !== "system") return preference;
  const primary = window.__FX_SYSTEM_LANGUAGE__ || navigator.languages?.[0] || navigator.language || "";
  return /^de(?:[-_]|$)/i.test(primary) ? "de" : "en";
}

let preference = savedPreference();
export let language = resolveLanguage(preference);
export let uiLocale = language === "en" ? "en-US" : "de-DE";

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

// Bind only known interface labels. File names, recipe names and other user data
// can look exactly like a translation key and must stay untouched.
const textBindings = new WeakMap<Node, () => void>();
const markupAttributes = new WeakMap<Element, () => void>();
const elementBindings = new WeakMap<Element, () => void>();
const languageListeners = new Set<() => void>();

export function onLanguageChange(callback: () => void) {
  languageListeners.add(callback);
}

export function bindLanguage(element: Element, render: () => void) {
  elementBindings.set(element, render);
  render();
}

export function localizedText(render: () => string): Text {
  const node = document.createTextNode(render());
  textBindings.set(node, () => { node.data = render(); });
  return node;
}

export function setLocalizedText(element: Element, render: () => string) {
  element.replaceChildren(localizedText(render));
}

const labelAttributes = ["aria-label", "title", "placeholder", "label", "data-description"];

function captureMarkup(root: Element | DocumentFragment) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const original = node.textContent ?? "";
    const trimmed = original.trim();
    const key = trimmed.replace(/\s+/g, " ");
    const translated = english.get(original) ?? (english.has(key)
      ? original.replace(trimmed, () => english.get(key)!) : original);
    if (translated === original) continue;
    const label = node as Text;
    const render = () => { label.data = language === "en" ? translated : original; };
    textBindings.set(label, render);
    render();
  }

  for (const element of root.querySelectorAll(labelAttributes.map(attr => "[" + attr + "]").join(","))) {
    const labels = labelAttributes.flatMap(name => {
      const original = element.getAttribute(name);
      if (original === null) return [];
      const translated = english.get(original.replace(/\s+/g, " "));
      return translated !== undefined && translated !== original ? [{ name, original, translated }] : [];
    });
    if (labels.length) {
      const render = () => {
        for (const { name, original, translated } of labels) {
          const current = element.getAttribute(name);
          if (current === original || current === translated) {
            element.setAttribute(name, language === "en" ? translated : original);
          }
        }
      };
      markupAttributes.set(element, render);
      render();
    }
  }
}

export function localizeFragment(fragment: DocumentFragment) {
  captureMarkup(fragment);
}

export function refreshLanguage(root: Element | DocumentFragment) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  const elements: Element[] = [];
  for (let node: Node | null = root; node; node = walker.nextNode()) {
    textBindings.get(node)?.();
    if (node instanceof Element) {
      markupAttributes.get(node)?.();
      if (elementBindings.has(node)) elements.push(node);
    }
  }
  for (const element of elements) {
    if (root.contains(element)) elementBindings.get(element)?.();
  }
}

function applyLanguage() {
  const next = resolveLanguage(preference);
  if (next === language) return;
  language = next;
  uiLocale = language === "en" ? "en-US" : "de-DE";
  document.documentElement.lang = language;
  refreshLanguage(document.body);
  for (const callback of languageListeners) callback();
}

export function initializeLanguage() {
  document.documentElement.lang = language;
  captureMarkup(document.body);
  const select = document.querySelector<HTMLSelectElement>("#language")!;
  const status = document.getElementById("language-status")!;
  select.value = preference;
  select.addEventListener("change", () => {
    preference = select.value === "de" || select.value === "en" ? select.value : "system";
    applyLanguage();
    try {
      localStorage.setItem(preferenceKey, preference);
      status.hidden = true;
    } catch {
      setLocalizedText(status, () => t("Die Sprachwahl konnte nicht gespeichert werden."));
      status.hidden = false;
    }
  });
  window.addEventListener("languagechange", applyLanguage);
}
