import { t } from "./i18n";
const groups = {
  Datei: {
    name: t("Originalname"), folder: t("Quellordner"), index: t("Laufende Nummer"), format: t("Zielformat"),
    size_bytes: t("Originalgröße in Byte"), size_kb: t("Originalgröße in kB"), size_auto: t("Originalgröße mit Einheit"),
  },
  Bildmaße: {
    original_width: t("Originalbreite"), original_height: t("Originalhöhe"),
    width: t("Zielbreite"), height: t("Zielhöhe"),
  },
  Foto: {
    batch_title: t("Stapeltitel"), title: t("Bildtitel"), capture_date: t("Aufnahmedatum"), capture_time: t("Aufnahmezeit"),
  },
  Zeitpunkt: {
    date: t("Exportdatum"), time: t("Exportzeit"), created_date: t("Erstellungsdatum"), accessed_date: t("Letzter Zugriff"),
  },
};

export function bindNameTokens(field: HTMLInputElement, select: HTMLSelectElement) {
  select.add(new Option(t("Namensbaustein einfügen …"), ""));
  for (const [label, tokens] of Object.entries(groups)) {
    const group = document.createElement("optgroup");
    group.label = t(label);
    for (const [token, title] of Object.entries(tokens)) {
      group.append(new Option(title, `{${token}}`));
    }
    select.append(group);
  }
  select.addEventListener("change", () => {
    if (!select.value) return;
    const start = field.selectionStart ?? field.value.length;
    const end = field.selectionEnd ?? start;
    field.setRangeText(select.value, start, end, "end");
    select.value = "";
    field.focus();
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
