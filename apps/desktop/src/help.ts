import { bindLanguage, t } from "./i18n";
import "./help.css";

type Topic = readonly [key: string, title: string, text: string];
let serial = 0;

function position(panel: HTMLElement, button: HTMLButtonElement) {
  const { left, bottom, top } = button.getBoundingClientRect();
  const margin = 8;
  const x = Math.min(left, document.documentElement.clientWidth - panel.offsetWidth - margin);
  const below = bottom + margin;
  const y = below + panel.offsetHeight <= window.innerHeight - margin ? below : top - panel.offsetHeight - margin;
  panel.style.left = Math.max(margin, x) + "px";
  panel.style.top = Math.max(margin, y) + "px";
}

function addHelp(anchor: HTMLElement, [key, title, text]: Topic, controls: Element[], field = false) {
  const wrap = document.createElement("div");
  wrap.className = field ? "help-field" : "help-line";
  anchor.replaceWith(wrap);
  wrap.append(anchor);
  if (field) {
    for (const node of Array.from(anchor.childNodes)) {
      if (node.nodeType !== Node.TEXT_NODE || !node.textContent?.trim()) continue;
      const caption = document.createElement("span");
      caption.className = "help-caption";
      node.replaceWith(caption);
      caption.append(node);
    }
  }

  const panel = document.createElement("div");
  panel.popover = "auto";
  panel.className = "help-popover";
  panel.id = "help-" + ++serial;
  const heading = document.createElement("strong");
  const description = document.createElement("p");
  description.id = panel.id + "-text";
  panel.append(heading, description);
  const button = document.createElement("button");
  button.type = "button";
  button.className = "help-trigger";
  button.dataset.help = key;
  button.textContent = "i";
  bindLanguage(wrap, () => {
    heading.textContent = t(title);
    description.textContent = t(text);
    button.setAttribute("aria-label", t("Info zu ") + t(title));
    if (panel.matches(":popover-open")) position(panel, button);
  });
  button.setAttribute("aria-controls", panel.id);
  button.setAttribute("aria-expanded", "false");
  button.setAttribute("popovertarget", panel.id);
  for (const control of [button, ...controls]) {
    const previous = control.getAttribute("aria-describedby");
    control.setAttribute("aria-describedby", previous ? previous + " " + description.id : description.id);
  }
  wrap.append(button, panel);
  panel.addEventListener("beforetoggle", event => {
    const opening = (event as ToggleEvent).newState === "open";
    button.setAttribute("aria-expanded", String(opening));
    if (opening) requestAnimationFrame(() => position(panel, button));
  });
}

function fieldHelp(root: ParentNode, selector: string, topic: Topic, related = "") {
  const control = root.querySelector<HTMLElement>(selector)!;
  const label = control.closest("label")!;
  const links = related ? Array.from(root.querySelectorAll(related)) : [];
  addHelp(label, topic, [control, ...links], true);
}

export function addVariantHelp(section: HTMLElement) {
  const field = (key: string, title: string, text: string, related = "") =>
    fieldHelp(section, ".variant-" + key, ["variant-" + key, title, text], related);
  field("label", "Variantenname", "Dieser Name erscheint in der Übersicht, z. B. „Shop-Vorschau“. Für den Namen der exportierten Datei gibt es unter „Weitere Variantenoptionen“ ein eigenes Feld.");
  field("action", "Ausgabe", "„Bild verarbeiten“ wendet die Einstellungen dieser Variante an. „Original bytegleich mitliefern“ kopiert die Quelldatei mitsamt ihren Metadaten. Dateiname und Zielunterordner lassen sich für die Kopie wählen.");
  field("mode", "Größenmodus", "„Originalgröße“ übernimmt die Maße nach Drehung und Zuschnitt. Breite, Höhe, Kantenlänge und Prozent skalieren proportional. In der „Begrenzungsbox“ gibst du beide Maße vor und wählst danach die Einpassung.", ".variant-width, .variant-height, .variant-length, .variant-percent");
  field("crop-enabled", "Drehen und Zuschneiden", "Gib den Abstand von links und oben sowie Breite und Höhe in Pixeln ein. Der Ursprung liegt links oben im aufrecht angezeigten Foto. Bei „Erst drehen“ verwendest du die Koordinaten des gedrehten Bildes. Anschließend gilt die Ausgabegröße.", ".variant-rotation, .variant-edit-order, .variant-crop-x, .variant-crop-y, .variant-crop-width, .variant-crop-height");
  field("fit", "Einpassung", "„Proportional einpassen“ zeigt das ganze Bild innerhalb der Box und kann eine kleinere Ausgabe ergeben. „Mit Rand auffüllen“ ergänzt die freien Ränder bis zur gewünschten Größe. „Zuschneiden“ füllt die Box und schneidet Überstände ab. „Strecken“ passt Breite und Höhe unabhängig an.");
  field("name", "Dateiname der Variante", "Lässt du das Feld leer, gilt das Namensmuster des Rezepts. Mit {name}_{width} wird beispielsweise aus logo.png bei 64 Pixeln Breite logo_64.png. Die passende Dateiendung ergänzt die App.", ".variant-name-token");
  field("folder", "Zielunterordner", "Gib einen Ordner unterhalb des Exportziels ein, etwa Vorschauen/klein. Ein leeres Feld legt diese Variante direkt im Zielordner oder in der übernommenen Quellstruktur ab.");
  field("format", "Ausgabeformat", "„Wie Quelle“ übernimmt das Format jedes Eingabebildes. Bei Photoshop-Dateien (PSD) wird das gespeicherte Gesamtbild als WebP ausgegeben. Ein fest gewähltes Ausgabeformat gilt für alle Bilder dieser Variante. Die Vorschau meldet nicht unterstützte Kombinationen.");
  field("preset", "Komprimierung", "Die Einstellung steuert den Rechenaufwand. „Adaptiv“ wählt je nach Bildinhalt weitere verlustfreie Kompressionsversuche. Gründliche PNG-Verfahren probieren mehr Möglichkeiten aus und brauchen länger. Die RGBA-Modi bewahren den PNG-Farbtyp mit Rot, Grün, Blau und Alpha.");
  field("filter", "Skalierungsfilter", "Der Filter bestimmt, wie beim Ändern der Größe neue Pixel berechnet werden. Glatte Filter erzeugen weiche Übergänge. Lanczos erhält bei kleinen Symbolen mehr Kantendetails. Nächster Nachbar eignet sich für Pixelgrafik.");
  field("upscale", "Hochskalieren", "Aktiviere die Option, wenn ein Motiv für die gewünschte Ausgabe größer als seine Quelle werden darf. Beim Vergrößern werden zusätzliche Pixel berechnet.");
  field("max-bytes", "Dateigrößenlimit", "Gib die maximale Größe der fertigen JPEG- oder WebP-Datei in Byte ein, z. B. 500000 für 500 kB. Die App probiert verlustbehaftete Qualitätsstufen aus und wählt die höchste geprüfte Stufe, die ins Limit passt. Die Bildmaße richten sich weiterhin nach dem Größenmodus.");
  field("min-quality", "Mindestqualität", "Die App darf die Qualität bis zu diesem Wert senken, um das Dateigrößenlimit einzuhalten. Bei leerem Feld gilt für JPEG die Untergrenze 1 und für WebP 0. Ist jeder Versuch zu groß, zeigt die App die kleinste gemessene Dateigröße und überspringt die Ausgabe.");
  field("quality", "Qualität", "Ein Qualitätswert schaltet bei unterstützten Zielformaten die verlustbehaftete Kodierung ein. Mit Dateigrößenlimit legt er die höchste erlaubte Qualität fest. Ein leeres Feld erlaubt dann Werte bis 100.");
  field("skip-if-larger", "Größenregel der Variante", "Lege für diese Variante fest, ob eine Ausgabe geschrieben wird, wenn sie mehr Byte als ihre Quelle benötigt. „Rezeptregel übernehmen“ verwendet die gemeinsame Einstellung.");
  addHelp(section.querySelector<HTMLElement>(".condition-formats-title")!,
    ["variant-source-formats", "Quellformate", "Mehrere Häkchen erlauben jedes der gewählten Formate. Eine leere Auswahl erlaubt alle Quellformate. Zusätzlich müssen die gewählte Transparenz und beide Mindestmaße zutreffen."],
    Array.from(section.querySelectorAll(".variant-source-format")));
  field("transparency", "Transparenz des Quellbildes", "Für „Mit transparenten Pixeln“ genügt ein einzelner teilweise oder vollständig durchsichtiger Pixel. „Vollständig deckend“ gilt für Bilder, bei denen alle Pixel deckend sind, auch wenn sie einen Alphakanal haben.");
  field("min-width", "Mindestbreite des Quellbildes", "Die Variante gilt erst ab dieser Bildbreite in Pixeln. Die App berücksichtigt dabei die in der Datei gespeicherte Drehung. Bei leerem Feld sind alle Breiten zulässig.");
  field("min-height", "Mindesthöhe des Quellbildes", "Die Variante gilt erst ab dieser Bildhöhe in Pixeln. Die App berücksichtigt dabei die in der Datei gespeicherte Drehung. Bei leerem Feld sind alle Höhen zulässig.");
}

export function addAppHelp() {
  const group = (selector: string, controls: string, key: string, title: string, text: string) =>
    addHelp(document.querySelector<HTMLElement>(selector)!, [key, title, text], Array.from(document.querySelectorAll(controls)));
  const field = (id: string, title: string, text: string, related = "") =>
    fieldHelp(document, "#" + id, [id, title, text], related);

  group("#settings-title", "#add-files, #folder, #source, #clear-files", "source", "Bildquellen öffnen", "Einzelne Bilder kannst du nach und nach öffnen, ins Fenster ziehen oder aus dem Explorer mit Strg+V einfügen. Ein Ordner oder ein ZIP-Archiv wird als eigener Stapel geöffnet und ersetzt die bisherige Bildauswahl.");
  group(".source-filter", "#source-format, #sort-name, #sort-path, #sort-size", "selection", "Bildauswahl", "Vorschau und Export verwenden die angehakten Bilder des gewählten Dateiformats. Beim Wechsel zu „Alle Formate“ erscheinen die übrigen Bilder wieder mit ihren bisherigen Häkchen. Ein Klick auf eine Spaltenüberschrift sortiert die Liste.");
  group("#recipe-title", "#recipe, #editor-new, #editor-open, #editor-save, #file", "recipe", "Rezeptauswahl", "Voreingestellt ist „Dateigröße optimieren · Auflösung behalten“ mit „Wie Quelle“ und „Originalgröße“. Bei PSD-Dateien liefert „Wie Quelle“ das gespeicherte Gesamtbild als WebP. Mit „Neu“ erstellst du ein Rezept. „Öffnen …“ und „Speichern unter …“ laden und speichern einen Entwurf. Eine verknüpfte JSON-Datei liest die App vor jeder Vorschau erneut ein.");
  group("#editor-title", "#editor-add", "variants", "Ausgabevarianten", "Jede Variante legt eine Ausgabe fest. Unter „Bedingungen für das Quellbild“ bestimmst du, für welche Originale sie gilt. Über die Überschrift kannst du ihre Einstellungen ein- und ausklappen.");
  field("editor-series-crop", "Gemeinsamer Zuschnitt", "Wähle gleich große, ausgerichtete PNG-Master. Die App umschließt alle sichtbaren Pixel der ausgewählten Bilder mit einem gemeinsamen Rahmen. Selbst sehr schwache Schatten zählen. Der Rand gilt je Seite in Pixeln des Masters, vor dem Skalieren. Vollständig transparente Quellbilder behalten denselben Rahmen wie die übrigen Bilder.", "#editor-series-padding");
  field("editor-copyright-enabled", "Copyright-Vermerk", "Trage den gewünschten Vermerk für bearbeitete JPEG-, statische PNG- und statische WebP-Dateien ein. Du kannst vorhandene Angaben bewahren und nur Lücken füllen oder vorhandene Vermerke ersetzen.", "#editor-copyright-value, #editor-copyright-mode");
  field("editor-name", "Standard-Dateiname", "Dieses Muster gilt für alle Varianten mit leerem Dateinamensfeld. {name} steht für den ursprünglichen Namen ohne Endung, {width} für die Ausgabebreite. Weitere Platzhalter findest du bei den Namensbausteinen.", "#name-token");
  field("editor-batch-title", "Stapeltitel", "Mit dem Baustein {batch_title} fügst du diesen gemeinsamen Text in die Dateinamen des Auftrags ein.");
  field("editor-preserve", "Ordnerstruktur", "Übernimmt die relativen Unterordner einer Ordner- oder ZIP-Quelle unter das Exportziel. So bleiben gleichnamige Bilder aus verschiedenen Unterordnern unterscheidbar.");
  field("editor-use-input-folder", "Eingabeordner als Ziel", "Ist diese Option aktiv und das Feld „Zielordner“ leer, speichert die App im gewählten Quellordner, neben dem ZIP-Archiv oder bei Einzeldateien neben dem ersten ausgewählten Bild. Ein ausdrücklich gewählter Zielordner hat Vorrang.");
  field("delivery-save", "Lieferprüfung", "„Prüfliste beim Export speichern“ legt nach einem vollständig erfolgreichen Export mit der Originalaktion „Behalten“ bildlieferung.json im Zielordner an. Wähle später dieselben Quellen und denselben Zielordner. „Lieferung prüfen“ vergleicht die Dateien mit der Prüfliste und dem aktuellen Rezept. „Dateien neu erzeugen“ startet die angezeigte Reparatur.", "#delivery-check");
  field("editor-skip-if-larger", "Größenregel im Rezept", "Ist diese Option aktiv, überspringt die App Ausgaben, die größer als ihre Quelldatei sind. Gleich große und kleinere Ausgaben werden gespeichert. Unter „Weitere Variantenoptionen“ kannst du die Regel pro Variante ändern.");
  field("editor-original-action", "Umgang mit Originalen", "„Behalten“ bewahrt die Quelldateien. Für „Durch eine Ausgabe ersetzen“ muss genau eine Variante denselben Pfad wie das Original haben. Ersetzen, Papierkorb und Löschen erfolgen pro Quelle nach erfolgreicher Prüfung aller zugehörigen Ausgaben. Für ZIP-Quellen gilt „Behalten“.");
  group("label[for=completion-end]", "#completion-end, #completion-sound, #completion-clear-list, #completion-open-folder", "completion", "Abschlussaktionen", "Diese Auswahl gilt für den nächsten Export. Die App führt die Aktionen aus, wenn alle geplanten Ausgaben erfolgreich geschrieben und geprüft wurden. „Eingabeliste leeren“ leert die Auswahl. Vor dem Beenden der App oder dem Herunterfahren des PCs speichert die App den Abschlussbericht.");
  group("label[for=output]", "#output, #browse-output", "output", "Zielordner", "Ein gewählter Zielordner hat Vorrang. Bleibt das Feld leer, ist der Unterordner „Export“ das Ziel. Er liegt im Quellordner, neben dem ZIP oder neben dem ersten ausgewählten Einzelbild. Mit „Eingabeordner als Standardziel verwenden“ speichert die App direkt im jeweiligen Ordner. Die Vorschau zeigt die Zielpfade.");
  group("label[for=thread-limit]", "#thread-limit", "threads", "Maximale Threads", "Begrenzt die parallele Verarbeitung. Weniger Threads lassen anderen Programmen mehr Rechenzeit. Bei leerem Feld wählt die App das Limit passend zum Rechner.");
  group("label[for=ram-limit]", "#ram-limit", "ram", "RAM-Budget", "Die App schätzt den Speicherbedarf anhand der Bildmaße und Arbeitsschritte. Das Budget begrenzt, wie viele Quellen sie gleichzeitig bearbeitet und ob besonders große Bilder verarbeitet werden können. Für die Bildvorschau zählt auch der Speicher für die Anzeige. Bei leerem Feld wählt die App das Budget automatisch.");
  group("#view-title", "#preview, #run, #cancel", "preview", "Vorschau und Export", "„Vorschau erstellen“ prüft Zielnamen, Bildmaße und mögliche Konflikte. Öffne bei einer geplanten Variante die „Bildvorschau“, um das Original mit der Probeausgabe zu vergleichen und ihre genaue Dateigröße zu sehen. „Export starten“ schreibt die Ausgaben.");
  group("#estimate", "#estimate", "estimate", "Dateigröße schätzen", "Die App erzeugt Probeausgaben für bis zu drei Quellen im Arbeitsspeicher. Bei größeren, vergleichbaren Stapeln kann sie daraus die Gesamtgröße hochrechnen. Die Anzeige nennt die Zahl gemessener Quellen und kennzeichnet Stichproben und Hochrechnungen.");
  group("#size-title", "#total-input, #total-output, #total-change", "totals", "Größenvergleich", "Zur Eingangsgröße zählt jede Quelldatei einmal, sobald mindestens eine Variante gespeichert wurde. Die Ausgangsgröße ist die Summe aller gespeicherten Varianten. Die Differenz zeigt Ersparnis oder Mehrbedarf des gesamten Auftrags.");
  group("#compare-title", "#compare-zoom, #compare-background", "comparison", "Bildvergleich", "Im Exportplan zeigt „Bildvorschau“ eine mit den aktuellen Einstellungen erzeugte Probe. Nach dem Export zeigt „Bilder vergleichen“ die gespeicherte Ausgabe. Unter den Dateinamen stehen die Dateigrößen einschließlich Metadaten. Bei 1:1 kannst du einzelne Pixel prüfen. Ein anderer Hintergrund hilft bei transparenten Kanten.");
  group("#proof-title", "#proof-open, #proof-variant, #proof-filter, #proof-background, #proof-refresh", "proof", "Prüfbogen", "Der Prüfbogen zeigt Exporte in tatsächlicher Größe. Wähle eine Variante, um zum Beispiel alle Icons mit 64 Pixeln Breite zusammen zu sehen. Der Statusfilter sucht im ganzen Stapel nach fehlenden Dateien oder bewusst ausgelassenen Varianten. „Dateien erneut prüfen“ aktualisiert die Auswahl.");
  group("#open-log", "#open-log", "log", "Protokoll", "Öffnet den Ordner mit den lokalen Protokolldateien der App. Dort kannst du nach einem Fehler den Ablauf und die gemeldeten Dateipfade nachlesen.");

  function repositionVisibleHelp() {
    const panel = document.querySelector<HTMLElement>(".help-popover:popover-open");
    const trigger = panel?.previousElementSibling;
    if (panel && trigger instanceof HTMLButtonElement) position(panel, trigger);
  }
  document.addEventListener("scroll", repositionVisibleHelp, true);
  window.addEventListener("resize", repositionVisibleHelp);
}
