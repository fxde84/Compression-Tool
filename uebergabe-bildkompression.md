# Projektübergabe für ein universelles Werkzeug zur Bildkompression und Stapelverarbeitung

**Deutsch** · [English](docs/en/technical-notes.md#project-scope-and-contributions)

Ursprünglicher Entwicklungsauftrag vom 27. November 2026. Die folgenden Abschnitte halten die Ziele, Vergleichskriterien und Freigaberegeln fest. Der [Funktionskatalog](docs/funktionskatalog.md) und das [Windows-Handbuch](docs/handbuch.md) beschreiben den umgesetzten Stand.

**Veröffentlicht am 9. Dezember 2026.** FX Compress & Convert 0.1.0 steht für Windows x64 als Setup und portables ZIP mit je einer SHA-256-Prüfsumme bereit. Die Oberfläche bietet die drei Bereiche Bilder, Video und Audio. Der eigene Programmcode steht unter der MIT-Lizenz. Eine grafische Linux-Ausgabe bleibt ein Ausbauziel. [Downloads für 0.1.0](https://github.com/fxde84/FX-Compress-and-Convert/releases/tag/v0.1.0) · [Projektlizenz](LICENSE)

## 1. Ziel

Entwickle eine installierbare Desktop-App, mit der jeder Bilder lokal komprimieren, in andere Formate umwandeln, in frei wählbare Größen bringen und in Stapeln bearbeiten kann. **Verlustfreie Kompression ist der Standard.** Windows ist das erste Desktop-Ziel. Linux soll von Anfang an mitgedacht und mit einer getesteten Version angeboten werden. Die fertige App soll kostenlos über meine Website erhältlich sein, der Quellcode öffentlich.

Ein Anwender soll den gesamten Funktionsumfang in der Desktop-Oberfläche aufrufen können, auch ohne KI und ohne Kommandozeilenkenntnisse. Eine eigenständig nutzbare Kommandozeile bietet dieselben Verarbeitungsschritte für Skripte, wiederkehrende Aufträge und Assistenten mit lokalem Zugriff. Eine dokumentierte, offene Schnittstelle macht das Werkzeug für unterschiedliche KI-Clients nutzbar. Die Bildverarbeitung selbst läuft lokal.

Der Icon Katalog ist ein Anwendungsbeispiel unter mehreren. Ebenso typische Aufträge sind das verlustfreie Optimieren großer Photoshop-Exporte, das Erzeugen von Shop-Bildern in mehreren Maßen, das Konvertieren ganzer Fotoordner und das Bereitstellen von Bildern mit einer vorgegebenen Dateigröße für ein Upload-Portal.

## 2. Welchen Umfang die drei Vorbilder abdecken

| Vorbild | Funktionen, die das neue Werkzeug abdecken soll |
| --- | --- |
| Caesium | Einzelne Dateien und Stapel komprimieren, Originalmaße erhalten oder frei skalieren, Ausgabeformate wählen, Vorschau und Ersparnis anzeigen sowie auf Wunsch Qualität oder eine Ziel-Dateigröße vorgeben. |
| PNGGauntlet | Einen eigenen Modus für tiefere verlustfreie PNG-Optimierung anbieten. Schnelle und gründliche Einstellungen mit denselben Quelldateien vergleichen. Dateigrößen und Laufzeit ausweisen. |
| XnConvert | Frei zusammenstellbare Verarbeitungsschritte, gespeicherte Profile, mehrere Ausgabegrößen und Formate, Umbenennungsregeln, Metadatenoptionen und wiederverwendbare Stapelaufträge anbieten. Zum Ausbau gehören u. a. Drehung, Spiegelung, Zuschneiden, Einpassen, Farbkorrekturen, Filter und Wasserzeichen. |

Diese Programme sind Funktionsreferenzen. Das neue Projekt führt einen Funktionskatalog mit den für den eigenen Workflow wichtigen Aktionen und der Unterstützung je Eingabe- und Ausgabeformat. Er legt fest, was in der ersten Version vorhanden ist und welche weiteren Funktionen zum Ausbau gehören. Die integrierten Funktionen werden mit eigenen Komponenten oder geeigneten Bibliotheken umgesetzt und sollen ohne zusätzliche Installation der drei Vorbilder nutzbar sein. [Caesium](https://saerasoft.com/caesium/) · [PNGGauntlet](https://pnggauntlet.com/) · [XnConvert](https://www.xnview.com/en/xnconvert/)

## 3. Kompression, Formate und frei wählbare Größen

### Was der gewählte Modus mit dem Bild macht

| Modus | Wirkung |
| --- | --- |
| Verlustfrei in Originalgröße optimieren | Pixelmaße, Bildinformationen und unterstützte Transparenz bleiben erhalten. Die Datei kann kleiner werden. Ist bei gleicher Funktion und gleichem Format keine Ersparnis erreichbar, meldet die App das und kann die Originalbytes für die Ausgabe übernehmen. |
| Größe oder Bildinhalt ändern | Skalieren, Zuschneiden, Filtern und ähnliche Aktionen berechnen neue Bilddaten. Die fertige Ausgabe lässt sich anschließend verlustfrei komprimieren. Der Bericht zeigt beide Schritte getrennt. |
| Format konvertieren | Die App zeigt, ob das Zielformat die erforderlichen Eigenschaften wie Alpha, Farbtiefe oder alle Frames unterstützt. Bei gewünschter verlustfreier Konvertierung bricht sie eine Kombination ab, wenn diese Eigenschaften verloren gingen. |
| Mit gewünschter Qualität oder Ziel-Dateigröße komprimieren | Der verlustbehaftete Modus muss bewusst gewählt werden. Wenn eine Ziel-Dateigröße mit den gewählten Grenzen unerreichbar ist, zeigt die App das erreichbare Ergebnis an. Automatische Änderungen an Abmessungen benötigen eine ausdrücklich aktivierte Option. |

Für die Ausgabe sollen sich Originalgröße, Prozentwert, Breite, Höhe oder beide Zielmaße angeben lassen. Bei einer festen Begrenzungsbox wählt der Anwender, ob die App das Motiv einpasst, mit einem Rand auffüllt, zuschneidet oder streckt. Standardmäßig bleibt das Seitenverhältnis erhalten. Das Hochskalieren ist wählbar.

Werte wie **4000 × 4000**, 4032 × 3024, 1600 Pixel Breite, 73 Prozent oder 512/256/128/64 sind normale Eingaben. Ein 4000 × 4000 Pixel großes Bild kann in Originalgröße komprimiert werden. Ein größerer Export kann ebenso auf 4000 × 4000 gebracht werden. Das sind zwei verschiedene Aufträge. Ein Lauf kann pro Quelle mehrere frei definierte Größen und Formate liefern. Jede Ausgabe entsteht aus der Quelle und ihren gewählten Arbeitsschritten. Eine vorher verkleinerte Ausgabe dient dabei nicht als Ersatz für die Quelle. Technische Grenzen für Einzelbilder und parallelen Speicherbedarf dokumentieren und Aufträge mit vielen großen Dateien entsprechend einteilen.

### Formate und Bedeutung von „verlustfrei“

| Format | Aufgabe für die Entwicklung |
| --- | --- |
| PNG | Verlustfreie Optimierung mit mehreren Aufwandsstufen. Oxipng als Kandidat prüfen. Unterstützte PNG-Farbtiefen, Farbprofile und Alpha erhalten. RGBA oder andere konkrete Ausgabeeigenschaften lassen sich als Profilvorgabe fixieren. |
| JPEG | Für vorhandene JPEGs eine Optimierung prüfen, die die codierten Bildkoeffizienten erhält, etwa über `jpegtran`. Das macht frühere JPEG-Verluste nicht rückgängig. Skalierung mit anschließendem JPEG-Export wird als erneute JPEG-Kodierung ausgewiesen. Bei gewünschten verlustfreien neuen Pixelwerten ein passendes Zielformat anbieten. |
| WebP | Verlustfreien und ausdrücklich gewählten verlustbehafteten Modus anbieten. Bei transparenten Dateien prüfen, ob Farbwerte in vollständig transparenten Bereichen erhalten werden müssen. Die eingesetzte Encoder-Einstellung und deren Wirkung dokumentieren. |
| Weitere Formate und Spezialfälle | TIFF, GIF, AVIF oder weitere Formate über eine überprüfbare Unterstützungsmatrix ausbauen. Dabei Eingabe, Ausgabe, Farbtiefe, Farbprofile, Animation, mehrere Seiten und Metadaten einzeln ausweisen. Für Photoshop zuerst mit Exporten wie PNG und TIFF arbeiten. PSD-Import, falls später angeboten, mit klar dokumentiertem Umgang mit Ebenen oder zusammengesetzter Vorschau. |

Für verlustfreie Modi die Erhaltung der Bilddaten beim jeweiligen Verfahren automatisch testen. Bei direkter PNG-Optimierung gehören dazu die dekodierten Pixel inklusive Alpha. Bei JPEG-Optimierung gehört dazu die Erhaltung der Bildkoeffizienten. Farbprofile und Darstellungsorientierung berücksichtigen. Eine explizite Option zur Entfernung von EXIF, XMP oder anderen Metadaten wirkt getrennt von der Bildkompression. Der Bericht nennt bei Bedarf entfernte Metadaten. Für Farbprofil und Ausrichtung muss festgelegt sein, wie die Darstellung erhalten bleibt. [Oxipng](https://github.com/oxipng/oxipng) · [libjpeg-turbo-Werkzeuge](https://github.com/libjpeg-turbo/libjpeg-turbo/blob/main/doc/usage.txt) · [WebP-Encoder](https://developers.google.com/speed/webp/docs/cwebp)

## 4. Stapelaufträge und Desktop-Bedienung

1. **Quellen wählen.** Einzeldateien, mehrere Dateien und Ordner per Dateiauswahl oder Drag-and-drop annehmen. Unterordner auf Wunsch einbeziehen und relative Pfade erhalten. Dateien nach Formaten filtern oder einzelne Einträge abwählen.
2. **Rezept festlegen.** Kompressionsmodus, Ausgabeformate, mehrere Größen und ihre Optionen einstellen. Zusätzliche Aktionen in sichtbarer Reihenfolge verwalten. Eigenschaften für einzelne Quellen überschreiben können. Rezepte speichern und zwischen Desktop und Kommandozeile austauschen.
3. **Ordner und Namen planen.** Zielpfad, flache oder erhaltene Ordnerstruktur und Namensmuster einstellen. Variablen für Originalname, Größe und Format vorsehen. Vorab Ausgaben, Namenskollisionen, fehlende Leserechte und nicht unterstützte Kombinationen zeigen.
4. **Verarbeiten.** Fortschritt pro Datei und Ausgabe anzeigen, einen Abbruch ermöglichen und erfolgreiche Ausgaben bei einem Teilfehler behalten. Die Quelldateien bleiben im normalen Ablauf unverändert. Bei vorhandenen Zieldateien standardmäßig überspringen und melden. Ersatz von Zieldateien ausdrücklich im jeweiligen Auftrag erlauben. Temporäre Dateien erst nach erfolgreicher Validierung als fertige Ausgabe ablegen.
5. **Ergebnisse prüfen.** Pro Ausgabe Status, Abmessungen, Format und Größe anzeigen. Bei gleichartigen Dateien die Byte-Ersparnis ausweisen. Bei Größen- oder Formatänderungen beide Dateigrößen zusammen mit den ausgeführten Änderungen anzeigen. Vorher-nachher-Vorschau, Ergebnisordner und exportierbaren Bericht bereitstellen. Einen Lauf mit denselben Einstellungen fortsetzen oder wiederholen können.

Der ursprüngliche Entwurf schlug als Einstieg drei Bildaufträge vor, etwa `Verlustfrei optimieren`, `Größen ändern` und `In anderes Format umwandeln`. Erweiterte Einstellungen sollten im selben Fenster zugänglich sein. Zum Zielumfang gehörten außerdem eine lokale Installation, verständliche Meldungen sowie Hilfetexte auf Deutsch und Englisch. Die Windows-Version 0.1.0 bietet eine deutschsprachige Oberfläche mit Rezeptauswahl im Bereich **Bilder**.

## 5. Transparenz und Qualitätsprüfung

Bei der Größenänderung transparenter Bilder die Farbwerte alpha-gewichtet verarbeiten, damit vollständig transparente Pixel keine sichtbaren Farbsäume verursachen. Die Verarbeitung im passenden Farbraum definieren. Für weiche Konturen und fotografische Motive eignet sich geglättete Skalierung, für harte Pixelgrafik kann nächster Nachbar gewählt werden. Geeignete Implementierungen anhand echter und künstlicher Testbilder vergleichen. Für einen Rust-Entwurf ist `fast_image_resize` ein Kandidat. [fast_image_resize](https://docs.rs/fast_image_resize/latest/fast_image_resize/)

Die App prüft vor und nach der Verarbeitung die unterstützten Eigenschaften und markiert mögliche Probleme wie unerwartet verlorenen Alpha-Kanal, neu auftretende Randpixel oder Farbabweichungen. Für gewollten Glow, Schatten, Aquarellränder und geglättete Kanten sind teiltransparente Pixel normal. Das Prüfprofil und gegebenenfalls passende Referenzen bestimmen, wann eine Warnung ausgelöst wird. Halbtransparenz wird durch die Prüfung allein nie gelöscht. Die Vorschau zeigt Bilder auf hellen, dunklen und karierten Hintergründen sowie in tatsächlicher Zielgröße und vergrößert.

Wenn die Verarbeitung einen bestätigten Saum erzeugt, soll der Anwender aus der Quelle mit passenden Einstellungen neu ausgeben können. Ist ein sichtbarer Fehler bereits im Original vorhanden, dient der Bericht als Hinweis zur Bearbeitung der Originalgrafik. Geometrie und künstlerische Absichten beurteilt der Anwender anhand der Vorschau und seiner Referenzen.

## 6. Technische Basis, Konsole und KI-Schnittstelle

Zu Projektbeginn standen Rust mit Tauri 2 und C#/.NET mit Avalonia zur Wahl. Die Entscheidung fiel auf Rust für den gemeinsamen Verarbeitungskern und Tauri 2 mit TypeScript für die Windows-Oberfläche. Tauri nutzt die WebView des Systems. Avalonia bietet eine plattformübergreifende .NET-Oberfläche. [Technikentscheidung](docs/technikempfehlung.md) · [Tauri-Voraussetzungen](https://v2.tauri.app/start/prerequisites/) · [Avalonia-Plattformen](https://docs.avaloniaui.net/docs/supported-platforms)

Vergleiche zuerst die verfügbaren Codecs und ihre Fähigkeit, PNG, JPEG und WebP wie beschrieben zu verarbeiten. Prüfe insbesondere verlustfreie Optimierung, Alpha, Farbtiefe, Farbprofile und Metadaten. Bewerte außerdem Installationsaufwand unter Windows und Linux, Abhängigkeiten, Wartbarkeit und die Anbindung von CLI und MCP. Nutze für entscheidende offene Punkte einen kleinen Versuch mit denselben Referenzbildern. Miss bei Bedarf Laufzeit und Speicherbedarf eines Stapels. Der verwendete Codec und seine Einstellungen gehören zum Vergleich. Dokumentiere die Empfehlung und ihre Gründe im Repository und stimme sie vor dem Ausbau der App mit mir ab.

Desktop, CLI und MCP greifen auf denselben Bild- und Auftragskern zu. Profile und Aufträge haben über alle Zugänge dieselbe Bedeutung. Die Verarbeitung benötigt kein Benutzerkonto und keinen API-Schlüssel.

### Öffentliche Kommandozeile

Plane eine CLI mit Befehlen zum Anzeigen der unterstützten Funktionen, zum Planen, Ausführen, Prüfen und Anzeigen von Auftragsstatus. Eingaben und Ergebnisse sind als versioniertes JSON dokumentiert, Programmausgaben und Fortschritt werden sauber getrennt und Fehler haben dokumentierte Rückgabecodes. Der Auftragsplan zeigt die vorgesehenen Änderungen und prüft beim Start, ob die zugrunde liegenden Quellen und Ziele weiterhin passen. Berichte enthalten Status und Warnungen pro Datei sowie die tatsächlich gewählten Aktionen und Ausgabeeinstellungen.

Die folgende Skizze aus dem ursprünglichen Auftrag zeigt zwei Ausgaben für dasselbe Bild. Die Feldnamen waren ein Entwurf. Ein ausführbares Beispiel für zwei Größen und Formate steht unter [Webfotos als JPEG und WebP](examples/webfotos-jpeg-webp.json).

```json
{
  "schema_version": 1,
  "input_root": "Bilder",
  "output_root": "Ausgaben",
  "inputs": ["studio/produkt.png"],
  "outputs": [
    {"format": "png", "compression": "lossless", "size": "original"},
    {"format": "webp", "compression": "lossless", "width": 4000, "height": 4000, "fit": "contain"}
  ],
  "preserve_relative_paths": true,
  "on_conflict": "skip"
}
```

### Offene Anbindung für KI und andere Programme

Eine KI mit lokalem Befehlszugriff kann die CLI direkt verwenden. Für Clients mit Model Context Protocol (MCP) zusätzlich einen lokalen Server über `stdio` vorsehen. Er stellt dieselben öffentlichen Funktionen bereit, etwa `get_capabilities`, `plan_job`, `run_job`, `check_images`, `get_job_status`, `get_report` und `cancel_job`. Eingabeschemata und maschinenlesbare Ergebnisse veröffentlichen. Der Anwender legt die lokalen Quell- und Zielordner fest, auf die der Server zugreifen darf. Die Schnittstelle führt die dokumentierten Bildaufträge aus. Die App selbst sendet keine Bilder an einen KI-Anbieter. [MCP-Transporte](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

Codex und Claude Code sind erste Integrationskandidaten für einen lokal gestarteten MCP-Server. Bei ChatGPT, Claude, Grok oder anderen Assistenten im Browser hängt der Zugriff von der genutzten Oberfläche, dem Connector und dem lokalen Ausführungszugriff ab. Für jeden getesteten Client eine kurze Anleitung bereitstellen. Ein späterer Fernzugriff wäre eine eigene, optionale Erweiterung. [Codex MCP](https://developers.openai.com/codex/mcp/) · [Claude Code MCP](https://code.claude.com/docs/en/mcp) · [xAI Remote MCP](https://docs.x.ai/developers/tools/remote-mcp)

### Hilfsmittel bei der Entwicklung

- **Context7** kann Dokumentation und Beispiele zu den konkret verwendeten Bibliotheksversionen abrufen. Offizielle Dokumentation ergänzt die Recherche bei Bedarf.
- **Computer Use** kann bei der Entwicklung zum Prüfen der laufenden App dienen, etwa für Dateidialoge oder Stapelaufträge. Die dafür nötigen Berechtigungen und verfügbaren Oberflächen hängen von der jeweiligen Entwicklungsumgebung ab. Wiederholbare Prüfungen gehören in die automatisierten Tests.
- **MCP Inspector** ist ein lokales Entwicklungswerkzeug für den MCP-Server dieser App. Sobald der Server startbar ist, die unterstützte Node.js-Version prüfen und `npx @modelcontextprotocol/inspector` ausführen. Im Browser `STDIO` wählen und den dokumentierten lokalen Startbefehl samt Argumenten eingeben. Mit erlaubten Testordnern beispielsweise `get_capabilities` und `plan_job` prüfen. Den tatsächlichen Startbefehl und einen wiederholbaren Prüfablauf im Repository dokumentieren. [MCP Inspector](https://modelcontextprotocol.io/docs/tools/inspector)

## 7. Beispielprofil für den Icon Katalog

Das optionale Profil verwendet die freigegebenen 512 × 512 RGBA-Master des Projekts und eine frei zusammengestellte Auswahl der Ausgaben 512, 256, 128 und 64. Ganze Packs, einzelne Motive, Varianten oder gezielte Korrekturen bleiben möglich. Ein Auftragsplan kann die erwarteten Ausgaben über Motiv-ID, Variante und Zielgröße identifizieren. Der Kern braucht diese Angaben für allgemeine Bildaufträge nicht.

Für das Profil kann der Zielordner nach diesem Schema konfiguriert werden. Ohne Kachel, Kachelvariante und farbiges Solo bleiben getrennte Varianten.

```text
<Stilname>/PNG-<Größe>/<Bereich>/<Motiv>.png
<Stilname>/PNG-<Größe>/<Bereich>/<Motiv>__<Farbe>.png
<Stilname>/PNG-<Größe>/<Bereich>/<Motiv>__solo-<Farbe>.png
```

Geplant ist auch ein ZIP, das den fertigen Stilordner enthält. Die Designfreigabe und der Website-Import erfolgen im separaten Projekt Icon Katalog. Für die spätere Integration den CLI-Vertrag und die Beispielberichte mit den dortigen Dateien `04_dokumentation/icon_pruefer.md` und `04_dokumentation/werkzeuge/icon_alpha_rueckimport.py` abgleichen. Website- und Pack-Pfade bleiben im Profil konfigurierbar.

## 8. GitHub ab dem ersten Entwicklungsschritt

- Prüfe beim Start, ob der lokale Projektordner bereits ein Git-Repository und ein für dieses Projekt vorgesehenes GitHub-Remote besitzt. Verwende ein vorhandenes passendes Repository weiter. Andernfalls initialisiere Git und lege über das angemeldete GitHub-Konto ein eigenes Repository an. Für ein neues Repository gilt zunächst private Sichtbarkeit. Verwende den Projektordnernamen als Arbeitsnamen, sofern kein Name vorgegeben ist.
- Lege mit dem ersten Projektstand eine kurze `README.md` und eine zum Projekt passende `.gitignore` an. Halte bestätigte Entscheidungen, Befehle für Build und Tests sowie die CLI- und MCP-Dokumentation im Repository aktuell. Versionsdaten umfassen Code, reproduzierbare Testdaten und zugehörige Dokumentation. Lokale Zugangsdaten, private Testbilder und erzeugte Build-Ausgaben werden vom Commit ausgeschlossen.
- Fasse zusammengehörige Änderungen in nachvollziehbaren Commits zusammen. Führe die passenden lokalen Prüfungen aus und übertrage abgeschlossene Änderungen ins zugehörige GitHub-Repository. Richte mit den ersten ausführbaren Tests GitHub Actions für Windows und Linux ein. Zeige fehlgeschlagene Prüfungen im jeweiligen Arbeitsstand auf und korrigiere sie, soweit sie zum aktuellen Auftrag gehören. Falls GitHub-Zugang oder Schreibrechte fehlen, arbeite mit lokalen Commits weiter und nenne konkret, welcher Zugriff für das Übertragen fehlt. [GitHub CLI](https://cli.github.com/manual/gh_repo_create) · [GitHub Actions für mehrere Testumgebungen](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/run-job-variations)
- Für die Veröffentlichung des Repositorys und neuer Releases ist meine Freigabe erforderlich. Für Version 0.1.0 sind der öffentliche Name **FX Compress & Convert** und die [MIT-Lizenz für den eigenen Code](LICENSE) bestätigt.

## 9. Entwicklungsreihenfolge, Veröffentlichung und Abnahme

| Schritt | Abnahmekriterium |
| --- | --- |
| 0. Repository und Technikwahl | Git und das zugehörige GitHub-Repository sind eingerichtet oder ein fehlender Zugriff ist konkret benannt. Die Technikwahl ist anhand der Anforderungen dokumentiert. |
| 1. Allgemeiner Bildkern und CLI | PNG, JPEG und WebP mit dokumentierten Modi bearbeiten. Einen 4000 × 4000 PNG-Export in Originalgröße optimieren, einen rechteckigen Fotoordner in einem Lauf auf mehrere frei definierte Größen bringen und einen gemischten Auftrag mit einzelnen Einstellungen ausführen. |
| 2. Qualität und Stapelzuverlässigkeit | Testbilder für 16-Bit-PNG, EXIF-Orientierung, Farbprofile, scharfe und weiche Transparenz sowie große Dateien aufnehmen. Teilerfolge, Kollisionen, Abbruch, Wiederholung und beschädigte Eingaben prüfen. Schnelle und gründliche PNG-Optimierung messbar vergleichen. |
| 3. Desktop-App | Alle freigegebenen Bildfunktionen in der Oberfläche anbieten und dieselben Beispielaufträge ohne Konsole ausführen. Vorschau, frei wählbare Größen, Ordnerregeln und speicherbare Rezepte testen. |
| 4. KI-Anbindung | Mit MCP Inspector und einem lokalen MCP-Client einen Auftrag planen, ausführen und auswerten. Ergebnisse mit der CLI vergleichen. Verfügbare Funktionen, lokale Ordnerfreigaben und Einrichtung dokumentieren. |
| 5. Öffentlicher Release und Ausbau | Windows x64 mit Installer und eine getestete Linux-x64-Ausgabe bereitstellen. Unterstützte Systemversionen, Formate und Funktionen transparent dokumentieren. Den Funktionskatalog für zusätzliche Formate, Filter und Aktionen weiterführen. |

Das vorhandene GitHub-Repository dient zur Veröffentlichung. Zum Zielumfang gehören eine nachvollziehbare Build-Anleitung, Tests, Bedienungsanleitung, Schnittstellenreferenz, Versionshinweise und Lizenzhinweise. Die freigegebenen Downloads für Version 0.1.0 sind das Windows-x64-Setup und das portable Windows-x64-ZIP, jeweils mit SHA-256-Prüfsumme. Für die Website sind Links auf die geprüften Downloads vorgesehen. Für Linux bleibt zu prüfen, ob sich ein AppImage oder ein Distributionspaket eignet. Für die spätere Integration in den Icon Katalog ein geprüftes Profil, einen Beispielauftrag und einen passenden Ergebnisbericht übergeben.

## Startanweisung aus dem ursprünglichen Auftrag

> Verwende diese Übergabe als Entwicklungsauftrag für ein universelles Open-Source-Werkzeug für Bildkompression und Stapelverarbeitung. Arbeite im neuen Projekt. Richte Git und GitHub nach Abschnitt 8 ein. Prüfe, welche Technik die Anforderungen an Bildqualität, Desktop-App und Installation am besten erfüllt, und lege mir die Empfehlung mit Begründung vor. Beginne den Funktionskatalog für Caesium, PNGGauntlet und XnConvert. Entwickle auf Basis der abgestimmten Technikwahl einen allgemeinen Bildkern mit Kommandozeile. Zeige die erste Verarbeitung mit einem großen Photoshop-Export in Originalgröße und einem Stapel mit mehreren frei gewählten Größen und Formaten. Prüfe Transparenz und verlustfreie Ergebnisse mit eigenen Testbildern. Entwickle darauf die Windows-Oberfläche, die Linux-Ausgabe und eine dokumentierte, lokal nutzbare KI-Schnittstelle. Der Icon Katalog ist eines der Beispielprofile für die fertige App.
