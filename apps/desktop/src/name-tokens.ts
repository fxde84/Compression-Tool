import { bindLanguage, t } from "./i18n";
const groups = {
  Datei: {
    name: "Originalname", folder: "Quellordner", index: "Laufende Nummer", format: "Zielformat",
    size_bytes: "Originalgröße in Byte", size_kb: "Originalgröße in kB", size_auto: "Originalgröße mit Einheit",
  },
  Bildmaße: {
    original_width: "Originalbreite", original_height: "Originalhöhe",
    width: "Zielbreite", height: "Zielhöhe",
  },
  Foto: {
    batch_title: "Stapeltitel", title: "Bildtitel", capture_date: "Aufnahmedatum", capture_time: "Aufnahmezeit",
  },
  Zeitpunkt: {
    date: "Exportdatum", time: "Exportzeit", created_date: "Erstellungsdatum", accessed_date: "Letzter Zugriff",
  },
};

export function bindNameTokens(field: HTMLInputElement, select: HTMLSelectElement) {
  const prompt = new Option("", "");
  bindLanguage(prompt, () => { prompt.text = t("Namensbaustein einfügen …"); });
  select.add(prompt);
  for (const [label, tokens] of Object.entries(groups)) {
    const group = document.createElement("optgroup");
    bindLanguage(group, () => { group.label = t(label); });
    for (const [token, title] of Object.entries(tokens)) {
      const option = new Option("", `{${token}}`);
      bindLanguage(option, () => { option.text = t(title); });
      group.append(option);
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
