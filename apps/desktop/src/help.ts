import { t } from "./i18n";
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
  heading.textContent = title;
  const description = document.createElement("p");
  description.id = panel.id + "-text";
  description.textContent = text;
  panel.append(heading, description);
  const button = document.createElement("button");
  button.type = "button";
  button.className = "help-trigger";
  button.dataset.help = key;
  button.textContent = "i";
  button.setAttribute("aria-label", t("Info zu ") + title);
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
  field("label", t("Variantenname"), t("Dieser Name erscheint in der Übersicht, z. B. „Shop-Vorschau“. Für den Namen der exportierten Datei gibt es unter „Weitere Variantenoptionen“ ein eigenes Feld."));
  field("action", t("Ausgabe"), t("„Bild verarbeiten“ wendet die Einstellungen dieser Variante an. „Original bytegleich mitliefern“ kopiert die Quelldatei mitsamt ihren Metadaten. Dateiname und Zielunterordner lassen sich für die Kopie wählen."));
  field("mode", t("Größenmodus"), t("Bei Breite, Höhe und Kantenlänge bleibt das Seitenverhältnis erhalten. Bei 50 % wird aus einem Bild mit 800 × 600 Pixeln eines mit 400 × 300 Pixeln. Für eine vorgegebene Breite und Höhe wähle „Begrenzungsbox“."), ".variant-width, .variant-height, .variant-length, .variant-percent");
  field("fit", t("Einpassung"), t("Einpassen zeigt das ganze Motiv innerhalb der Box. Auffüllen ergänzt die freien Ränder. Zuschneiden füllt die Box bis zum Rand und entfernt überstehende Bildteile. Strecken passt beide Achsen getrennt an."));
  field("name", t("Dateiname der Variante"), t("Lässt du das Feld leer, gilt das Namensmuster des Rezepts. Mit {name}_{width} wird beispielsweise aus logo.png bei 64 Pixeln Breite logo_64.png. Die passende Dateiendung ergänzt die App."), ".variant-name-token");
  field("folder", t("Zielunterordner"), t("Gib einen Ordner unterhalb des Exportziels ein, etwa Vorschauen/klein. Ein leeres Feld legt diese Variante direkt im Zielordner oder in der übernommenen Quellstruktur ab."));
  field("format", t("Ausgabeformat"), t("„Wie Quelle“ übernimmt das Eingabeformat. Bei PSD wird das gespeicherte Gesamtbild als WebP ausgegeben. Wähle ein Zielformat, wenn alle Bilder dieser Variante dasselbe Format brauchen. Die Vorschau prüft die Kombination mit den übrigen Einstellungen."));
  field("preset", t("Komprimierung"), t("Die Einstellung steuert den Rechenaufwand. „Adaptiv“ wählt je nach Bildinhalt weitere verlustfreie Kompressionsversuche. Gründliche PNG-Verfahren probieren mehr Möglichkeiten aus und brauchen länger. Die RGBA-Modi bewahren den PNG-Farbtyp mit Rot, Grün, Blau und Alpha."));
  field("filter", t("Skalierungsfilter"), t("Der Filter bestimmt, wie beim Ändern der Größe neue Pixel berechnet werden. Glatte Filter erzeugen weiche Übergänge. Lanczos erhält bei kleinen Symbolen mehr Kantendetails. Nächster Nachbar eignet sich für Pixelgrafik."));
  field("upscale", t("Hochskalieren"), t("Aktiviere die Option, wenn ein Motiv für die gewünschte Ausgabe größer als seine Quelle werden darf. Beim Vergrößern werden zusätzliche Pixel berechnet."));
  field("max-bytes", t("Dateigrößenlimit"), t("Gib die maximale Größe der fertigen JPEG- oder WebP-Datei in Byte ein, z. B. 500000 für 500 kB. Die App probiert verschiedene Stufen der verlustbehafteten Kompression aus. Die Bildmaße bleiben dabei gleich. Sie verwendet die höchste geprüfte Stufe, die das Limit einhält."));
  field("min-quality", t("Mindestqualität"), t("Die App darf die Qualität bis zu diesem Wert senken, um das Dateigrößenlimit einzuhalten. Bei leerem Feld gilt für JPEG die Untergrenze 1 und für WebP 0. Ist jeder Versuch zu groß, zeigt die App die kleinste gemessene Dateigröße und überspringt die Ausgabe."));
  field("quality", t("Qualität"), t("Ein Qualitätswert schaltet bei unterstützten Zielformaten die verlustbehaftete Kodierung ein. Mit Dateigrößenlimit legt er die höchste erlaubte Qualität fest. Ein leeres Feld erlaubt dann Werte bis 100."));
  field("skip-if-larger", t("Größenregel der Variante"), t("Lege für diese Variante fest, ob eine Ausgabe geschrieben wird, wenn sie mehr Byte als ihre Quelle benötigt. „Rezeptregel übernehmen“ verwendet die gemeinsame Einstellung."));
  addHelp(section.querySelector<HTMLElement>(".condition-formats-title")!,
    ["variant-source-formats", t("Quellformate"), t("Mehrere Häkchen erlauben jedes der gewählten Formate. Eine leere Auswahl erlaubt alle Quellformate. Zusätzlich müssen die gewählte Transparenz und beide Mindestmaße zutreffen.")],
    Array.from(section.querySelectorAll(".variant-source-format")));
  field("transparency", t("Transparenz des Quellbildes"), t("„Mit transparenten Pixeln“ trifft bereits bei einem teilweise durchsichtigen Pixel zu. Bei „Vollständig deckend“ müssen alle Pixel deckend sein, auch bei Bildern mit Alphakanal."));
  field("min-width", t("Mindestbreite des Quellbildes"), t("Die Variante gilt erst ab dieser Bildbreite in Pixeln. Die App berücksichtigt dabei die in der Datei gespeicherte Drehung. Bei leerem Feld sind alle Breiten zulässig."));
  field("min-height", t("Mindesthöhe des Quellbildes"), t("Die Variante gilt erst ab dieser Bildhöhe in Pixeln. Die App berücksichtigt dabei die in der Datei gespeicherte Drehung. Bei leerem Feld sind alle Höhen zulässig."));
}

export function addAppHelp() {
  const group = (selector: string, controls: string, key: string, title: string, text: string) =>
    addHelp(document.querySelector<HTMLElement>(selector)!, [key, title, text], Array.from(document.querySelectorAll(controls)));
  const field = (id: string, title: string, text: string, related = "") =>
    fieldHelp(document, "#" + id, [id, title, text], related);

  group("#settings-title", "#add-files, #folder, #source, #clear-files", "source", t("Bildquellen öffnen"), t("Einzelne Bilder kannst du nach und nach öffnen, hierher ziehen oder aus dem Explorer mit Strg+V einfügen. Ein Ordner oder ZIP bildet einen eigenen Bildstapel und ersetzt die bisherige Auswahl. Das Standardrezept exportiert das gespeicherte Gesamtbild einer Photoshop-Datei als WebP."));
  group(".source-filter", "#source-format, #sort-name, #sort-path, #sort-size", "selection", t("Bildauswahl"), t("Der Export berücksichtigt die angehakten Bilder des gewählten Dateiformats. Mit „Alle Formate“ siehst du die übrigen Bilder wieder. Ein Klick auf eine Spaltenüberschrift sortiert die Liste."));
  group("#recipe-title", "#recipe, #editor-new, #editor-open, #editor-save, #file", "recipe", t("Rezeptauswahl"), t("Wähle eine Vorlage oder beginne mit „Neu“. „Öffnen“ lädt ein Rezept zum Bearbeiten. Mit „Speichern unter“ sicherst du den Entwurf als JSON-Datei. Eine verknüpfte JSON-Datei liest die App zur Vorschau erneut ein."));
  group("#editor-title", "#editor-add", "variants", t("Ausgabevarianten"), t("Jede Variante legt eine Ausgabe fest. Unter „Bedingungen für das Quellbild“ bestimmst du, für welche Originale sie gilt. Über die Überschrift kannst du ihre Einstellungen ein- und ausklappen."));
  field("editor-series-crop", t("Gemeinsamer Zuschnitt"), t("Wähle gleich große, ausgerichtete PNG-Master. Die App umschließt alle sichtbaren Pixel der ausgewählten Bilder mit einem gemeinsamen Rahmen. Selbst sehr schwache Schatten zählen. Der Rand gilt je Seite in Pixeln des Masters, vor dem Skalieren. Vollständig transparente Quellbilder behalten denselben Rahmen wie die übrigen Bilder."), "#editor-series-padding");
  field("editor-copyright-enabled", t("Copyright-Vermerk"), t("Trage den gewünschten Vermerk für bearbeitete JPEG-, statische PNG- und statische WebP-Dateien ein. Du kannst vorhandene Angaben bewahren und nur Lücken füllen oder vorhandene Vermerke ersetzen."), "#editor-copyright-value, #editor-copyright-mode");
  field("editor-name", t("Standard-Dateiname"), t("Dieses Muster gilt für alle Varianten mit leerem Dateinamensfeld. {name} steht für den ursprünglichen Namen ohne Endung, {width} für die Ausgabebreite. Weitere Platzhalter findest du bei den Namensbausteinen."), "#name-token");
  field("editor-batch-title", t("Stapeltitel"), t("Mit dem Baustein {batch_title} fügst du diesen gemeinsamen Text in die Dateinamen des Auftrags ein."));
  field("editor-preserve", t("Ordnerstruktur"), t("Übernimmt die relativen Unterordner einer Ordner- oder ZIP-Quelle unter das Exportziel. So bleiben gleichnamige Bilder aus verschiedenen Unterordnern unterscheidbar."));
  field("editor-use-input-folder", t("Eingabeordner als Ziel"), t("Verwendet den Ordner der Quelle als Standardziel. Ein ausdrücklich gewählter Zielordner hat Vorrang. Prüfe die Zielpfade in der Vorschau."));
  field("delivery-save", t("Lieferprüfung"), t("Beim Export speichert die App bildlieferung.json im Zielordner. Wähle später dieselben Quellen, den Zielordner und das gewünschte Rezept. „Lieferung prüfen“ zeigt, welche Dateien fehlen oder sich geändert haben. Erst „Dateien neu erzeugen“ führt den Reparaturplan aus."), "#delivery-check");
  field("editor-skip-if-larger", t("Größenregel im Rezept"), t("Die App vergleicht jede fertige Ausgabe mit der Größe ihrer Quelldatei. Ist die Ausgabe größer, wird sie übersprungen. Einzelne Varianten können eine eigene Regel verwenden."));
  field("editor-original-action", t("Umgang mit Originalen"), t("„Behalten“ bewahrt die Quelldateien. Ersetzen, Papierkorb und dauerhaftes Löschen greifen erst nach erfolgreicher Prüfung der zugehörigen Ausgaben. Für Bilder aus ZIP-Dateien ist „Behalten“ vorgesehen."));
  group("label[for=completion-end]", "#completion-end, #completion-sound, #completion-clear-list, #completion-open-folder", "completion", t("Abschlussaktionen"), t("Diese Aktionen gelten für den nächsten Export und werden ausgeführt, wenn alle Ausgaben erfolgreich waren. „Eingabeliste leeren“ entfernt die Einträge aus der Auswahl. Die Originaldateien bleiben dabei erhalten. Vor dem Beenden der App oder dem Herunterfahren des PCs speichert die App den Abschlussbericht."));
  group("label[for=output]", "#output, #browse-output", "output", t("Zielordner"), t("Hier wählst du den gemeinsamen Ordner für die Ausgaben. Bleibt das Feld leer, gilt das Standardziel des Rezepts. In der Vorschau siehst du den vollständigen Zielpfad jeder Variante."));
  group("label[for=thread-limit]", "#thread-limit", "threads", t("Maximale Threads"), t("Begrenzt die parallele Verarbeitung. Weniger Threads lassen anderen Programmen mehr Rechenzeit. Bei leerem Feld wählt die App das Limit passend zum Rechner."));
  group("label[for=ram-limit]", "#ram-limit", "ram", t("RAM-Budget"), t("Die App schätzt den Speicherbedarf aus den Bildmaßen und den Arbeitsschritten. Das Budget bestimmt, ob ein großes PNG verarbeitet werden kann und wie viele Bilder gleichzeitig Platz haben. Die Bildvorschau berücksichtigt zusätzlich die Anzeigeflächen. 1.024 MiB entsprechen 1 GiB. Ein leeres Feld wählt das Budget automatisch."));
  group("#view-title", "#preview, #run, #cancel", "preview", t("Vorschau und Export"), t("„Vorschau erstellen“ prüft Zielnamen, Bildmaße und mögliche Konflikte. Öffne bei einer geplanten Variante die „Bildvorschau“, um das Original mit der Probeausgabe zu vergleichen und ihre genaue Dateigröße zu sehen. „Export starten“ schreibt die Ausgaben."));
  group("#estimate", "#estimate", "estimate", t("Dateigröße schätzen"), t("Die App erzeugt Probeausgaben im Arbeitsspeicher. Bei großen Stapeln zeigt sie an, wie viele Quellen gemessen wurden und ob die Zahlen eine Stichprobe oder eine Hochrechnung sind."));
  group("#size-title", "#total-input, #total-output, #total-change", "totals", t("Größenvergleich"), t("Zur Eingangsgröße zählt jede Quelldatei einmal, sobald mindestens eine Variante gespeichert wurde. Die Ausgangsgröße ist die Summe aller gespeicherten Varianten. Die Differenz zeigt Ersparnis oder Mehrbedarf des gesamten Auftrags."));
  group("#compare-title", "#compare-zoom, #compare-background", "comparison", t("Bildvergleich"), t("Die Bildvorschau erzeugt die gewählte Variante mit den aktuellen Exporteinstellungen im Arbeitsspeicher. Unter jedem Dateinamen steht die gemessene Größe einschließlich Metadaten. Wähle 1:1 für einzelne Pixel oder einen anderen Hintergrund, um transparente Kanten zu prüfen."));
  group("#proof-title", "#proof-open, #proof-variant, #proof-filter, #proof-background, #proof-refresh", "proof", t("Prüfbogen"), t("Der Prüfbogen zeigt Exporte in tatsächlicher Größe. Wähle eine Variante, um zum Beispiel alle Icons mit 64 Pixeln Breite zusammen zu sehen. Der Statusfilter sucht im ganzen Stapel nach fehlenden Dateien oder bewusst ausgelassenen Varianten. „Dateien erneut prüfen“ aktualisiert die Auswahl."));
  group("#open-log", "#open-log", "log", t("Protokoll"), t("Öffnet den Ordner mit den lokalen Protokolldateien der App. Dort kannst du nach einem Fehler den Ablauf und die gemeldeten Dateipfade nachlesen."));

  function repositionVisibleHelp() {
    const panel = document.querySelector<HTMLElement>(".help-popover:popover-open");
    const trigger = panel?.previousElementSibling;
    if (panel && trigger instanceof HTMLButtonElement) position(panel, trigger);
  }
  document.addEventListener("scroll", repositionVisibleHelp, true);
  window.addEventListener("resize", repositionVisibleHelp);
}
