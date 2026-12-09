# Handbuch für FX Compress & Convert

Die Windows-App führt dich von der Dateiauswahl über die Einstellungen bis zur Exportvorschau. Hier findest du die einzelnen Arbeitsschritte sowie die Anleitungen für die Kommandozeile, den Build und die lokalen Tests.

- [Windows-App starten und Bilder verarbeiten](#windows-oberfläche-starten) · [Photoshop-Dateien als WebP](#photoshop-datei-als-webp-exportieren) · [Eigene Rezepte](#eigene-ausgabegrößen-im-rezepteditor)
- [Eine OBS-Aufnahme exportieren](#eine-obs-aufnahme-als-mp4-oder-webm-exportieren) · [Mehrere Aufnahmen exportieren](#mehrere-obs-aufnahmen-auf-einmal-exportieren) · [Audio umwandeln](#audiodateien-umwandeln-oder-verkleinern)
- [Windows-App bauen](#windows-app-bauen-und-prüfen) · [Kommandozeile verwenden](#cli-bauen-und-verwenden) · [Lokal testen](#lokal-testen)

[Zur Projektübersicht](../README.md)

## Windows-Oberfläche starten

**Windows-Setup (x64).** Die Datei mit der Endung `Windows-x64-Setup.exe` ausführen. Die App wird für das aktuelle Windows-Konto installiert und ist über **FX Compress & Convert** im Startmenü erreichbar. Die Deinstallation unter **Einstellungen → Apps** entfernt die Programmdateien. Exporte, Einstellungen und Protokolle im Benutzerprofil bleiben erhalten.

**Portable Windows-Version (x64).** Das ZIP vollständig in einen beschreibbaren Ordner auf dem PC oder USB-Stick entpacken und `compression-desktop.exe` öffnen. FFmpeg und FFprobe liegen mit ihren DLLs in `tools/ffmpeg`. Die Datei `portable.flag` neben der EXE aktiviert den portablen Modus. Einstellungen und WebView2-Profil liegen unter `Daten/WebView2`, die Anwendungsprotokolle unter `Daten/Logs`. Die App vor dem Umzug schließen und den ganzen Ordner mitnehmen.

Die Oberfläche nutzt die auf dem Rechner installierte **Microsoft Edge WebView2 Runtime**. Beim Start prüft die App deren Verfügbarkeit. Fehlt sie, lässt sich direkt aus dem Windows-Hinweis die offizielle Downloadseite öffnen. [WebView2 von Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/#download)

Das reguläre Artefakt `compression-desktop-Windows-x64` aus „Build und Abnahme“ lässt sich ebenfalls entpacken und über `compression-desktop.exe` starten. Es verwendet das Windows-Benutzerprofil.

In den Reitern **Bilder**, **Video** und **Audio** arbeitest du von links nach rechts. Links wählst du die Quelldateien. In der Mitte stellst du den Export und sein Ziel ein. Rechts prüfst du die geplanten Ausgaben, startest den Export und siehst anschließend das Ergebnis pro Datei.

Die drei Spalten nutzen die verfügbare Fensterhöhe. Lange Listen und geöffnete Optionen lassen sich in ihrer Spalte scrollen. Das Exportziel bleibt unten in der Mitte erreichbar.

Beim Reiterwechsel bleiben Dateiauswahl, Einstellungen und geprüfte Exportpläne während der Sitzung erhalten. **Neuer Auftrag** leert nur den aktuellen Bereich. Beim Ablegen oder Einfügen einer Dateiauswahl öffnet die App den passenden Reiter.

Unter **Darstellung** folgt **System** dem Windows-Farbschema auch bei laufender App. **Hell** und **Dunkel** legen das Farbschema unabhängig davon fest. Die App merkt sich die Auswahl für den nächsten Start. Die Medienbereiche, Dialoge, das FX-Monogramm und die Windows-Titelleiste wechseln gemeinsam. Ab Windows 11 übernimmt die native Titelleiste die exakten Graphit-Farben. Unter Windows 10 verwendet sie die native Hell- oder Dunkeldarstellung. Iris kennzeichnet primäre Aktionen, die aktive Auswahl und den Tastaturfokus.

1. Im Reiter **Bilder** unter **Quelldateien** Bilder per Drag-and-drop, mit Strg+V aus dem Explorer oder über **Dateien oder ZIP öffnen** sammeln. Derselbe Dialog öffnet auch ein einzelnes ZIP. Über **Ordner wählen** oder per Drag-and-drop lässt sich ein kompletter Ordner öffnen. Ein Ordner oder ein Archiv ersetzt die bisherige Quelle.
2. Die Karte listet die Bilder sofort auf. Ein Klick auf **Dateiname**, **Pfad** oder **Größe** sortiert die Anzeige, ein weiterer kehrt die Reihenfolge um. Bei einem ZIP beziehen sich die Größen auf die einzelnen Bilddateien im Archiv. Die Sortierung ändert die Reihenfolge der Verarbeitung nicht.
   Alle Bilder sind zunächst angehakt. Entferne den Haken bei einzelnen Bildern oder wähle unter „Dateiformat“ beispielsweise PNG. Vorschau und Export verwenden die angehakten Bilder des angezeigten Formats. Bei „Alle Formate“ erscheinen auch die übrigen Bilder wieder, mit ihren bisherigen Häkchen. Der Formatfilter richtet sich nach der Dateiendung. JPG und JPEG gehören zur selben Auswahl.
3. In der Mitte unter **Bildeinstellungen** eine Vorlage aus **Mitgelieferte Rezepte** wählen oder über **Öffnen …** ein eigenes JSON-Rezept laden. **Jedes Bild als zwei PNGs exportieren** speichert im Ordner `Kurze Kante` eine Version mit höchstens 1200 Pixeln an der kürzeren Seite und im Ordner `Lange Kante` eine mit höchstens 1200 Pixeln an der längeren Seite. Aus 2400 × 1600 Pixeln entstehen so 1800 × 1200 und 1200 × 800 Pixel. Das Seitenverhältnis bleibt erhalten. Kleinere Bilder werden nicht vergrößert. Hier lassen sich Ausgabevarianten, Zielordner und die Grenzen für Threads und Arbeitsspeicher einstellen. Ohne Zielauswahl legt die App `Export` neben dem ersten ausgewählten Bild, im Quellordner oder neben dem ZIP an. Rezepte mit `use_input_folder` verwenden den Quellordner unmittelbar. Liegen die ausgewählten Bilder dafür in verschiedenen Ordnern, einen gemeinsamen Zielordner wählen.
4. **Vorschau erstellen** zeigt rechts die geplanten Zielpfade, Bildmaße und Aktionen an Originaldateien. Während der Berechnung erscheint ein Ladekreis in der Vorschauspalte. Bei reduzierter Bewegung bleibt der Kreis neben der Statusmeldung stehen. Über **Dateigröße schätzen** kodiert die App bis zu drei Quellen mit allen Varianten im Arbeitsspeicher. Bei maximal drei Quellen siehst du die gemessene Gesamtgröße. Für größere, vergleichbare Stapel rechnet die App die Stichprobe hoch. Bei gemischten Formaten oder bedingten Ausgaben zeigt sie nur die gemessene Stichprobe. Doppelte Zielpfade blockieren den Export. Änderungen an der Auswahl erfordern eine neue Vorschau.
5. „Export starten“ führt genau diesen Plan aus. Im Ergebnis siehst du für jede geschriebene Variante die ursprüngliche und die fertige Dateigröße sowie die Differenz in Byte und Prozent. Bei Skalierung oder Formatwechsel steht die ausgeführte Änderung dabei. Übersprungene und fehlgeschlagene Ausgaben behalten ihren Status. Der Bericht zeigt auch, welche angeforderten Aktionen an Originaldateien ausgeführt wurden. „Abbrechen“ beendet den Lauf nach der aktiven Ausgabe.

Über die **Infosymbole** neben den Einstellungen kannst du nachlesen, was eine Auswahl bewirkt. Klicke auf das Symbol oder erreiche es mit der Tabulatortaste und drücke die Eingabetaste. Mit Esc schließt du die Erklärung.

Für den gesamten Auftrag zählt jedes Original, von dem mindestens eine Ausgabe geschrieben wurde, genau einmal. Bei ZIPs zählt die unkomprimierte Dateigröße des jeweiligen Bildes im Archiv. Werden aus einem Original von 1.000 Byte zwei Varianten mit je 600 Byte, ist jede Variante 40 % kleiner als das Original. Zusammen belegen sie 1.200 Byte, also 200 Byte bzw. 20 % mehr.

Große PNGs lassen sich bei ausreichendem Arbeitsspeicher in Originalgröße verlustfrei optimieren. Die Vorschau schätzt den RAM-Bedarf aus den Bildmaßen und berücksichtigt die zusätzlichen Puffer für die Verarbeitung. Bei einer knappen manuellen RAM-Grenze zeigt die App den benötigten und den verfügbaren Betrag an. Die komprimierte PNG-Quelldatei darf bis zu 128 MiB groß sein.

### Photoshop-Datei als WebP exportieren

Ziehe die PSD ins Fenster. **Dateigröße optimieren · Auflösung behalten** schlägt für die PSD ein verlustfreies WebP vor. Wähle **In WebP umwandeln · Auflösung behalten**, wenn alle unterstützten Quellen im Stapel als WebP ausgegeben werden sollen. Breite und Höhe bleiben dabei in Pixeln erhalten. PNGs und Photoshop-Gesamtbilder werden verlustfrei kodiert. Wie viele Bytes das WebP belegt, hängt vom Motiv und der Quelldatei ab. Klicke auf **Vorschau erstellen**, prüfe das Motiv im Bildvergleich und klicke auf **Export starten**. Für eine kleinere Webdatei kannst du im Rezepteditor die Breite, WebP-Qualität oder eine maximale Dateigröße festlegen.

Grundlage ist das in der PSD gespeicherte Gesamtbild mit sichtbaren Ebenen, Effekten und Transparenz. Unterstützt werden RGB-Dateien mit 8 Bit pro Kanal. Meldet die App ein fehlendes Gesamtbild, speichere die Datei in Photoshop erneut mit maximierter PSD-Kompatibilität. [Unterstützte PSD-Dateien und Größenlimits](cli.md#photoshop-dateien-als-webp)

### Original und Variante vor dem Export vergleichen

Klicke auf **Vorschau erstellen** und dann rechts unter **Exportvorschau** bei der gewünschten Datei und Variante auf **Bildvorschau**. Die App kodiert diese eine Variante im Arbeitsspeicher. Links siehst du das Original, rechts die Variante mit den aktuellen Rezepteinstellungen. Bei beiden stehen die Maße und die genaue Dateigröße in Byte, einschließlich der eingebetteten Metadaten. Die Differenz zeigt auch, wenn die Variante größer wird.

Bei großen PNGs ab acht Megapixeln, die du in Originalgröße verlustfrei optimierst, kannst du beide Bilder prüfen und zoomen, während die App die genaue Dateigröße berechnet. Dafür prüft sie die Quelldatei und verwendet ihre Pixel für beide Ansichten. Der Größenvergleich erscheint, sobald der Encoder die Messung abgeschlossen hat. Öffnest du dieselbe Variante im selben Plan erneut, kann die App den letzten Messwert nach erneuter Prüfung übernehmen. Bei einer großen PNG-, JPEG- oder WebP-Quelle mit Größenänderung oder Formatwechsel erscheint zuerst das Original. Rechts siehst du die Variante, sobald ihre tatsächlichen Ausgabedaten vorliegen. Für die gleichzeitige Anzeige und Berechnung muss das RAM-Budget ausreichen.

Mit **Ganzes Bild einpassen** siehst du das ganze Motiv. Für Details kannst du auf **1:1** oder eine Vergrößerung wechseln. Ist eine feste Byteobergrenze unerreichbar, zeigt die App die kleinste getestete Dateigröße und die zugehörige Qualität. Du kannst den Dialog schließen, das Rezept ändern und erneut **Vorschau erstellen**. Erst **Export starten** schreibt die Ausgaben und führt gewählte Aktionen an Originaldateien aus.

### Original und Export ansehen

Nach dem Export öffnet **Bilder vergleichen** an der jeweiligen Ergebniszeile das Original und die geschriebene Variante nebeneinander. Bei einem ZIP liest die App den zugehörigen Eintrag im Archiv. Der Vergleich unterstützt statische PNG-, JPEG- und WebP-Bilder, auch beim Wechsel zwischen diesen Formaten, sowie den Vergleich einer PSD mit ihrem WebP.

Wähle für transparente Motive einen weißen, schwarzen oder karierten Hintergrund. Bei **1:1** entspricht ein Bildpixel einem Bildschirmpixel. Die Vergrößerung gilt für beide Seiten. So siehst du ein 64er-Icon in seiner tatsächlichen Größe oder kannst einzelne Pixel an der Kontur untersuchen. Die App prüft beim Öffnen die Dateien anhand ihrer Prüfsummen. Fehlt das Original oder wurde eine Datei inzwischen geändert, nennt der Dialog den Grund. [Abnahme des Bildvergleichs](funktionskatalog.md#visueller-bildvergleich)

So sieht der Vergleich bei einem verlustfreien WebP-Export aus. [Beispiel in Hell](screenshots/vergleich-hell.png) · [Beispiel in Dunkel](screenshots/vergleich-dunkel.png)

### Einen ganzen Stapel im Prüfbogen ansehen

Klicke nach dem Export rechts auf **Prüfbogen öffnen**. Die Karten zeigen die am Ziel gespeicherten Bilder. Auf hellem und dunklem Grund entspricht ein Bildpixel einem Bildschirmpixel. Ein 64er-Icon bleibt so auch neben einem großen Foto 64 Pixel breit. Größere Bilder kannst du innerhalb der Karte durchscrollen oder einzeln öffnen.

Wähle die gewünschte Rezeptvariante, um zum Beispiel alle 64er eines Ordners oder ZIPs nebeneinander zu sehen. Der Bogen zeigt zwölf Einträge pro Seite. Die Auswahl nach Variante und Status gilt für den gesamten Stapel.

- **Bewusst ausgelassen** zeigt die nicht erfüllte Rezeptbedingung. Bei einem vollständig entfallenen Auftrag kannst du den Bogen direkt aus der Vorschau öffnen.
- **Datei fehlt** nennt den erwarteten Zielpfad. Mit **Dateien erneut prüfen** erkennst du auch nachträglich entfernte oder wiederhergestellte Exporte.
- Ein belegtes Ziel, ein Exportfehler oder eine seit dem Export veränderte Datei erhält einen eigenen Hinweis. Beim Laden eines Bildes prüft die App seine Bytes gegen die SHA-256-Prüfsumme des Exports.

Klicke auf ein Bild, um es genauer anzusehen. Bei unterstützten Paaren öffnet sich der Vergleich mit dem Original. [Prüfung mit Ordner und ZIP](../tests/integration/desktop_proof.py)

### Eigene Ausgabegrößen im Rezepteditor

Unter **Bedingungen für das Quellbild** kannst du für jede Variante festlegen, für welche Originale sie gilt. Wähle zum Beispiel JPEG und eine Mindestbreite von 1.600 Pixeln für ein Webfoto. Für Icons kannst du PNG und WebP zulassen und tatsächlich transparente Pixel verlangen. Ohne Bedingungen gilt die Variante für alle ausgewählten Quellen. In der Exportvorschau siehst du auch die entfallenen Varianten mit dem Grund. [Beispielrezept für Fotos, transparente Icons und Originalkopien](../examples/fotos-und-transparente-icons.json)

Ein Klick auf die Kopfzeile klappt eine Variante ein oder aus. Gib ihr einen Namen wie **Freigabemaster** oder **Shop-Vorschau**. Der Name bleibt in der eingeklappten Kopfzeile sichtbar und wird im Rezept gespeichert. Die Dateinamen der exportierten Bilder bestimmst du über das Feld **Dateiname der Variante**. Auch eingeklappte Varianten werden exportiert.

Für ein eigenes Rezept mit mehreren Breiten legst du über **Neu** einen Entwurf an. Wähle **Breite** als Größenmodus und lege die erste Breite in Pixeln fest. Über **Variante hinzufügen** ergänzt du weitere Breiten. Mit **Speichern unter …** kannst du zum Beispiel ein eigenes Rezept namens `Vier Breiten.json` anlegen und später über **Öffnen …** wiederverwenden. Das **Ausgabeformat** steht direkt neben dem **Größenmodus**. Unter **Weitere Variantenoptionen** findest du Komprimierung, Namensmuster und Zielunterordner. Für zwei Webgrößen zum Beispiel PNG mit 256 Pixeln Breite im Unterordner `Gross` und PNG mit 128 Pixeln Breite in `Klein` einstellen. Mit der Namensvorlage `{name}_{width}x{height}` zeigt die Vorschau für ein 512 × 384 Pixel großes Bild namens `motiv.png` die Ziele `Gross/motiv_256x192.png` und `Klein/motiv_128x96.png`. Die Bausteine für die Maße lassen sich direkt im Editor in die Vorlage einfügen.

Unter **Skalierungsfilter** kannst du für jede Ausgabegröße zwischen **Geglättet**, **Detailbetont (Lanczos 3)** und **Nächster Nachbar** wählen. Das Beispielrezept verwendet Lanczos für feine Konturen bei 64 Pixeln und die bilineare Glättung bei 128 und 256 Pixeln. Jede Größe entsteht direkt aus dem Original. [Beispielrezept](../examples/icon-katalog-lanczos-64.json) · [Vergleich an 64er-Icons](rgba-stapel.md#welcher-filter-passt-für-64-pixel)

Für eine unveränderte Masterdatei in der Lieferung wähle in einer Variante **Original bytegleich mitliefern** und einen Zielunterordner. Die übrigen Varianten können aus derselben Quelle kleinere Bilder erzeugen. Das Namensfeld jeder Variante nimmt Bausteine wie `{name}` und `{width}` auf. Ein leeres Feld verwendet die gemeinsame Namensvorlage. Aus `motiv.png` können so in einem Auftrag `Master/motiv.png` und `Web/motiv_64.png` entstehen. Der Bericht bestätigt die Masterkopie per SHA-256. [Rezept für 512er-Master und drei Kleingrößen](../examples/icon-katalog-original-und-kleingroessen.json)

„Speichern unter …“ schreibt das Rezept als JSON, auch schon vor der Bildauswahl. Mit „Öffnen …“ lässt es sich für einen weiteren Stapel bearbeiten. Dieselbe Datei funktioniert in der CLI mit `plan --recipe` und `run --recipe`. [CLI-Beispiele für Rezepte](cli.md#mehrgrößen-rezepte-für-ordner-und-zip)

Wenn du mit einer anderen Vorlage weiterarbeitest, bleibt die vorherige ungespeicherte Fassung während der Sitzung unter **Weitere ungespeicherte Entwürfe** erreichbar. Für spätere Sitzungen verwende **Speichern unter …**. **Neuer Auftrag** leert die Bildauswahl.

### Gemeinsamer Zuschnitt für Icon-Serien

Wähle die zusammengehörigen PNG-Master einer Serie aus. Öffne **Weitere Rezeptoptionen**, aktiviere **Gemeinsamer Zuschnitt für Icon-Serien** und stelle den **Rand je Seite (Quellpixel)** ein. Die Vorschau zeigt den gemeinsamen Motivrahmen und markiert vollständig transparente Bilder. Ein Rand von 2 fügt links, rechts, oben und unten je zwei transparente Pixel hinzu. Jede Ausgabegröße entsteht aus diesem Rahmen. [Rezeptbeispiel](../examples/icon-serienzuschnitt.json) · [Rahmenberechnung und Grenzen](cli.md#gemeinsamer-zuschnitt-für-icon-serien)

### Ausgabeordner, Dateigröße und Originale im Rezept

- **Eingabeordner als Ziel.** Lass das Feld „Zielordner“ leer und aktiviere die Option im Rezepteditor. Beim Ordnerimport landen die Varianten im gewählten Quellordner, beim ZIP neben dem Archiv. Ein ausdrücklich gewählter Zielordner hat Vorrang.
- **Größere Ausgaben überspringen.** Die Einstellung gilt für das ganze Rezept und lässt sich je Variante ändern. Gleich große und kleinere Ausgaben werden gespeichert. Beim ZIP vergleicht die App mit der Größe des entpackten Bildes. Die Vorschau kennzeichnet die betroffenen Varianten. Bei einer übersprungenen Ausgabe nennt das Ergebnis die Größe der verworfenen Datei.
- **Originaldateien.** Neue Rezepte behalten die Quellen. Bei „Ersetzen“ muss genau eine Variante auf den ursprünglichen Dateipfad zeigen. „Papierkorb“ und „Dauerhaft löschen“ setzen voraus, dass alle Varianten der jeweiligen Quelle erfolgreich geschrieben und geprüft wurden. ZIP-Einträge unterstützen ausschließlich „Behalten“. [Regeln für Originaldateien](cli.md#umgang-mit-originaldateien)

### JPEG oder WebP mit fester Dateigröße als Obergrenze

Öffne in der Rezeptauswahl die gewünschte Variante und wähle JPEG oder WebP als **Ausgabeformat**. Öffne **Weitere Variantenoptionen** und trage im Feld **Dateigrößenlimit (Byte)** zum Beispiel `500000` für 500 kB ein. Mit **Mindestqualität** kannst du festlegen, wie weit die verlustbehaftete Kompression gehen darf. Die Qualitätswerte sind Einstellungen des jeweiligen Encoders.

Der Export misst die fertig kodierten Dateien einschließlich der gewählten Metadaten. Passt ein Versuch, schreibt die App die höchste getestete Qualitätsstufe innerhalb des Limits. Passt keiner, überspringt sie die Ausgabe und zeigt die kleinste gemessene Dateigröße an. Die im Rezept gewählten Bildmaße gelten für alle Versuche. [Rezept für ein Shopfoto mit höchstens 500 kB](../examples/shopfoto-500kb.json)

### Adaptive PNG-Optimierung

Wähle im Rezepteditor für eine PNG-Variante **Adaptiv · verlustfreies PNG**. Das Werkzeug beginnt mit der schnellen Kompression und prüft je nach Bild, ob eine andere PNG-Kodierung Platz spart. Bei Grafiken mit wenigen Farben kann es beispielsweise eine exakte Palette verwenden. Maße, Farbwerte und Transparenz bleiben beim Optimieren in Originalgröße erhalten, auch die Farben vollständig transparenter Pixel. Für Lieferungen mit vorgeschriebenem RGBA-Farbtyp gibt es im selben Menü die Presets **RGBA beibehalten**.

Die CLI verwendet `--preset adaptive`. In gespeicherten Rezepten für Desktop, CLI und MCP lautet der Wert `"preset": "adaptive"`. [Vergleich mit Schnell und Gründlich](adaptive-png.md)

### PNG-Dateigröße bei gleicher Auflösung reduzieren

Mit **PNG-Dateigröße verlustfrei optimieren** sucht die App für ein statisches PNG die kleinste Dateigröße in Byte unter mehreren geprüften Kodierungen. Ein Bild mit 1920 × 1080 Pixeln hat auch nach dem Export 1920 × 1080 Pixel. Alle Farbwerte und die Transparenz bleiben erhalten, einschließlich der Farben vollständig transparenter Pixel. Bei Logos mit wenigen Farben kann eine exakte Palette besonders viel Platz sparen.

Im **Rezepteditor** kannst du **Kleinste Dateigröße · pixelgenau** für jede PNG-Ausgabe separat wählen. Bei einer frei gewählten Zielauflösung prüft die App die Pixelwerte des skalierten Bildes. Soll ein Masterbild seine getrennten Kanäle für Rot, Grün, Blau und Deckkraft behalten, wähle **Kleinste Dateigröße · pixelgenau, RGBA beibehalten**. Im Exportergebnis siehst du den tatsächlichen Farbtyp, die Bittiefe und die Dateigröße. [Beispielrezept](../examples/kleinste-pixelgleiche-png.json) · [Optionen und Grenzen der Suche](cli.md#kleinste-pixelgleiche-png)

Für große PNG-Stapel gibt es im Rezepteditor **Schnell · RGBA beibehalten**. Die Vorschau prüft die vier Kanäle, der Export verwendet die schnelle Kompression. [Messwerte und 64er-Vergleich](rgba-stapel.md)

### Copyright für einen Fotostapel eintragen

1. Fotos hinzufügen oder einen Ordner bzw. ein ZIP wählen. Für einen reinen Metadatenexport **Wie Quelle** als Ausgabeformat und **Originalgröße** als Größenmodus wählen. Unter **Weitere Rezeptoptionen** die Einstellung **Copyright-Vermerk bearbeiten** aktivieren und den gewünschten Text eingeben, etwa `© Foto Müller`.
2. Die Voreinstellung ergänzt fehlende Vermerke. Zum Vereinheitlichen vorhandener Angaben die Regel zum Ersetzen auswählen. „Vorschau erstellen“ zeigt für jedes Foto den gelesenen Wert und den geplanten Eintrag.
3. Den Zielordner prüfen und den Export starten. Bei einem reinen Metadatenexport bleiben die kodierten Bilddaten, Bildtitel, Aufnahmezeit und sonstigen Fotometadaten erhalten. Hat ein Foto bereits den gewünschten Eintrag, ist seine Ausgabekopie bytegleich.

Unterstützt werden JPEG, statisches PNG und statisches WebP. Die Einstellung lässt sich auch als Teil eines Größenrezepts speichern. Bei einer Skalierung oder einem Formatwechsel gelten für die weiteren Metadaten die Übernahmeregeln der jeweiligen Variante. [CLI-Rezept für Copyright](cli.md#copyright-im-fotostapel)

### Eine Bildlieferung prüfen und reparieren

Öffne in der Rezeptauswahl beim Zielordner **Lieferprüfung** und aktiviere für den ersten Export **Prüfliste beim Export speichern**. Die App legt im Zielordner die Datei `bildlieferung.json` an. Für eine spätere Prüfung dieselben Quellen und denselben Zielordner mit dem gewünschten Rezept wählen. **Lieferung prüfen** zeigt pro Datei den Zustand und die geplante Aktion. Erst **Dateien neu erzeugen** startet die angezeigte Reparatur. [Status, CLI und MCP](lieferpruefung.md)

### Nach dem Export

Vor „Export starten“ kannst du festlegen, was nach diesem Stapel passieren soll. In der Voreinstellung „Keine Aktion“ bleibt das Ergebnis im Fenster stehen.

- **Abschlusston.** Ein kurzer Ton meldet den erfolgreichen Export auch bei minimiertem Fenster.
- **Ausgabeordner öffnen.** Der Explorer öffnet den gemeinsamen Zielordner des Auftrags. Bei mehreren Größen liegen dort die einzelnen Variantenordner.
- **Eingabeliste leeren.** Die App entfernt die verarbeiteten Einträge aus der Auswahl. Der Bericht bleibt sichtbar und Rezept und Zielordner stehen für den nächsten Stapel bereit.
- **App beenden oder PC herunterfahren.** Für einen unbeaufsichtigten Auftrag kannst du eine dieser beiden Aktionen wählen. Zuerst speichert die App den Abschlussbericht und spielt einen gewählten Ton vollständig ab. „PC herunterfahren“ fordert anschließend das reguläre Herunterfahren von Windows an.

Die Auswahl gilt für einen Export. Für die Abschlussaktionen muss jede geplante Ausgabe erfolgreich geschrieben und geprüft sein. Bei einem Fehler, einem Abbruch oder einer übersprungenen Datei bleibt das Fenster mit Eingabeliste und Ergebnis geöffnet. Bei gewählter Abschlussaktion findest du den vollständigen JSON-Bericht im Unterordner `reports` des Sitzungsprotokolls.

### Sitzungsprotokoll

Unter **Protokoll** steht die Datei der laufenden Sitzung. „Protokollordner öffnen“ zeigt sie im Explorer. Jeder App-Start legt eine eigene UTF-8-Datei unter `%LOCALAPPDATA%\de.fxde84.compressiontool\logs\desktop-*.jsonl` an. Die Einträge bleiben nach dem Schließen verfügbar. Sie enthalten UTC-Zeit, Auftragsnummer, Rezeptwahl, lokale Quell- und Zielpfade, Verarbeitungsstatus und konkrete Fehler. Blockierte Ausgaben und Exportfehler werden beim Auftreten geschrieben. Die Dateien bleiben auf dem Rechner.

Während die App geöffnet ist, lässt sich die neueste Sitzung in PowerShell mitlesen.

```powershell
$ordner = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'de.fxde84.compressiontool\logs'
$sitzung = Get-ChildItem -LiteralPath $ordner -Filter 'desktop-*.jsonl' | Sort-Object Name -Descending | Select-Object -First 1
Get-Content -LiteralPath $sitzung.FullName -Encoding utf8 -Tail 20 -Wait
```

## Eine OBS-Aufnahme als MP4 oder WebM exportieren

1. Eine einzelne **MP4** (auch regulär beendete OBS-Hybrid-MP4) oder **MKV** in das App-Fenster ziehen oder im Reiter **Video** über **Aufnahmen hinzufügen** öffnen. Bei der Quelle stehen Dauer, Auflösung, Bildrate und Originalgröße.
2. **WebM** für einen Export mit VP9 und Opus wählen. **MP4** verwendet H.264 und AAC mit Faststart für frühe Browserwiedergabe. Beide Profile kodieren verlustbehaftet und behalten die Bildmaße bei.
3. Bei mehreren Tonspuren die gewünschte Mischung oder Einzelspur wählen, beispielsweise „Spiel“ oder „Mikrofon“. Eine einzelne unterstützte Tonspur wird vorausgewählt. Stumme Aufnahmen ergeben eine stumme Ausgabe.
4. Wenn eine Plattform die Dateigröße begrenzt, trage das **Uploadlimit in MB** ein. Für 25 MB gib `25` ein, für 1,5 MB `1,5`. Ein MB entspricht 1.000.000 Byte. Passt der erste Export nicht, senkt die App bei weiteren Versuchen die Datenrate für Bild und Ton. Bleibt die Datei zu groß, zeigt sie die kleinste getestete Größe an. Ein leeres Feld verwendet das Standardprofil.
5. Die App schlägt eine separate Zieldatei mit `-web.webm` oder `-web.mp4` vor. **Export prüfen** und anschließend **WebM exportieren** bzw. **MP4 exportieren** anklicken. Das Ergebnis zeigt Original- und Ausgabegröße sowie Ersparnis oder Zuwachs in Byte und Prozent.

Unterstützt werden progressive H.264-SDR-Aufnahmen in 8 Bit mit 4:2:0-Farbabtastung, geraden Bildmaßen und konstanter Bildrate. Für Ton wird eine AAC-Spur gewählt. Windows-Setup und portables ZIP enthalten FFmpeg und FFprobe. Bei einem ungepackten Entwicklungsbuild und der CLI müssen beide im Suchpfad verfügbar sein. WebM nutzt libvpx-vp9 und libopus, MP4 nutzt libx264 oder libopenh264 und AAC. [CLI-Aufrufe](cli.md#eine-obs-aufnahme-als-mp4-oder-webm-exportieren) · [MCP-Werkzeuge](mcp.md#mp4-oder-webm-aus-einer-obs-aufnahme-erzeugen)

## Mehrere OBS-Aufnahmen auf einmal exportieren

1. Mehrere MP4- oder MKV-Aufnahmen gemeinsam ins Fenster ziehen oder im Reiter **Video** nacheinander hinzufügen. Für den Stapel **MP4** oder **WebM** und den gemeinsamen Zielordner wählen.
2. Unter **Je Aufnahme** eine Datei wählen und ihre Tonspur sowie bei Bedarf das **Uploadlimit in MB** festlegen. Unter **Für alle Aufnahmen** lässt sich ein gemeinsames Uploadlimit setzen und anschließend für einzelne Dateien anpassen. Ein leeres Limit verwendet das Standardprofil.
3. **Stapel prüfen** anklicken. Die Vorschau zeigt für jede Aufnahme den Zielnamen, beispielsweise `Stream-web.mp4`. Bereits belegte Ziele werden übersprungen. Würden zwei Aufnahmen denselben Namen erhalten, meldet die Vorschau den Konflikt für beide.
4. **MP4 exportieren** bzw. **WebM exportieren** startet die Verarbeitung. Jede fertige Aufnahme erhält einen eigenen Größenvergleich. Fehler und verfehlte Limits werden bei der betroffenen Aufnahme angezeigt. Ein Abbruch beendet die weitere Verarbeitung und erhält die bereits fertig exportierten Dateien.

## Audiodateien umwandeln oder verkleinern

1. Im Reiter **Audio** auf **Audiodateien hinzufügen** klicken oder die Dateien ins Fenster ziehen. Unterstützte Quellen sind WAV, FLAC, MP3, M4A und Ogg mit Opus oder Vorbis.
2. Für eine verlustfrei komprimierte Kopie einer geeigneten Aufnahme **FLAC** wählen. Für kleinere Dateien **MP3**, **M4A (AAC)** oder **Opus** und die gewünschte Bitrate wählen. Bei gleicher Spieldauer ergibt eine niedrigere Bitrate üblicherweise eine kleinere Datei. **WAV** erzeugt unkomprimiertes PCM zur Weiterbearbeitung und kann deutlich größer ausfallen.
3. Für eine Einzeldatei den Zielpfad wählen, für mehrere Dateien den Zielordner. **Export prüfen** zeigt die geplanten Ausgaben. Mit **Export starten** beginnt die Verarbeitung. Im Ergebnis stehen die tatsächlichen Größen einschließlich Ersparnis oder Zuwachs.

Windows-Setup und portables ZIP verwenden das beiliegende FFmpeg und FFprobe. Ein ungepackter Entwicklungsbuild und die CLI suchen beide Programme im Suchpfad. Der Export übernimmt die Tonspur. Tags, Kapitel und Cover entfallen. Vorhandene Zieldateien werden übersprungen. [Formate, Bitraten und CLI-Beispiele](cli.md#audiodateien-umwandeln) · [MCP-Werkzeuge](mcp.md#audiodateien-exportieren)

## Projektstand

Die CLI optimiert statische PNGs, bestehende JPEGs und verlustfrei kodierte WebP-Bilder in Originalgröße. Stapelaufträge können je Quelle Ausgaben als PNG, JPEG, WebP, einseitiges TIFF, AVIF, HEIC, JPEG XL und GIF in frei gewählten Größen kombinieren. Animierte GIFs behalten Bildfolge, Anzeigedauern und Wiederholung. Verlustfreie Kodierung ist der Standard. JPEG-Neukodierung und verlustbehaftete WebP-, AVIF-, HEIC- und GIF-Ausgaben erfordern eine ausdrückliche Qualitätswahl. [Projektübergabe](../uebergabe-bildkompression.md) · [Technikwahl und Ordnerplan](technikempfehlung.md) · [Funktionskatalog](funktionskatalog.md)

Für die Anbindung an einen lokalen KI-Client steht das separate Programm `compression-mcp` bereit. Es plant und verarbeitet Bildaufträge mit demselben Kern wie die CLI. Die Anleitung führt durch einen Icon-Katalog-Test mit vier Mastern, 16 Ausgaben und einem gezielten 128er-Nachtrag. [MCP-Server einrichten und testen](mcp.md)

Der Marktvergleich ordnet die Funktionen anderer Bildwerkzeuge ein, vergleicht acht PNGs mit Caesium und der PNGGauntlet-Werkzeugkette und begründet die nächsten Entwicklungsvorschläge. [Marktvergleich und Messdaten](marktvergleich.md)

Bildstapel nutzen automatisch mehrere Prozessorkerne. Im Windows-Fenster lassen sich unter **Leistung und Arbeitsspeicher** die Threadzahl und das RAM-Budget begrenzen. Die Vorschau zeigt den geschätzten Speicherbedarf je Quelle und wie viele Bilder voraussichtlich gleichzeitig verarbeitet werden. Leere Felder verwenden die Automatik. [Einstellungen für CLI und Desktop](cli.md#parallelverarbeitung-und-ram-budget) · [Messung mit Icons und Fotos](leistung-stapel.md)

## Windows-App bauen und prüfen

Zum Bauen im Projektordner zusätzlich zu den unten genannten Rust- und Codec-Werkzeugen Node.js 24 verwenden.

```powershell
npm.cmd ci --prefix apps/desktop
npm.cmd run build --prefix apps/desktop
cargo build --release --locked -p compression-desktop --features desktop
.\target\release\compression-desktop.exe
```

Für das portable ZIP das unveränderte [FFmpeg-Archiv für Windows x64 von BtbN](https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-09-30-13-08/ffmpeg-n9.0.2-17-g2a571b6068-win64-lgpl-shared-9.0.zip) herunterladen. Nach dem Desktop-Build im Projektordner mit Python 3.12 die Codec-Lizenzen sammeln und das Paket erstellen:

```powershell
python apps/cli/package_files.py
python apps/desktop/package_portable.py --ffmpeg-archive "C:\Downloads\ffmpeg-n9.0.2-17-g2a571b6068-win64-lgpl-shared-9.0.zip"
```

Der Paketierer prüft das Originalarchiv per SHA-256 und legt das versionierte ZIP samt Prüfsumme unter `target/portable-windows` ab. Der Integrationstest entpackt das fertige Paket, prüft den Start bei fehlender Runtime und exportiert Bild, Audio und Video ohne systemweites FFmpeg. Mit den unten genannten Testabhängigkeiten auf einem Windows-Testdesktop ausführen:

```powershell
python tests/integration/portable_windows.py target/portable-windows/FX-Compress-Convert-0.1.0-Windows-x64-portabel.zip
```

Für das Windows-Setup denselben Desktop-Build, dieselben Codec-Lizenzen und dasselbe FFmpeg-Archiv verwenden. Der Paketierer benötigt den Compiler `ISCC.exe` aus Inno Setup 6 (getestet mit 6.7.4). Liegt der Compiler bereits im Suchpfad, kann `--iscc` entfallen.

```powershell
python apps/desktop/package_installer.py --ffmpeg-archive "C:\Downloads\ffmpeg-n9.0.2-17-g2a571b6068-win64-lgpl-shared-9.0.zip" --iscc "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
python tests/integration/installer_windows.py target/installer-windows/FX-Compress-Convert-0.1.0-Windows-x64-Setup.exe
```

Der Paketierer legt das Setup und seine SHA-256-Datei nebeneinander unter `target/installer-windows` ab. Der Integrationstest benötigt ein normales Windows-Testkonto mit WebView2 und den Abhängigkeiten des Fenstertests. Dort installiert er das Setup, startet die Anwendung über die Startmenü-Verknüpfung, prüft Medienexporte und deinstalliert die Anwendung wieder. Bei einer bestehenden Installation stoppt der Test vor dem ersten Eingriff. Mit `--reference-portable <Pfad-zum-ZIP>` vergleicht der Test außerdem die installierten Medienwerkzeuge und Lizenzdateien mit der portablen Ausgabe.

Der Windows-Abnahmetest startet die gebaute EXE mit einem eigenen WebView2-Testprofil. Er ergänzt ein Foto nach der ersten Vorschau um ein zweites aus einem anderen Ordner und vergleicht Zielpfade, Bildmaße, exportierte Bytes und dekodierte Pixel mit der CLI. Er prüft auch Mehrfachauswahl, Ordner, ZIP und Originalaktionen bei einem Teilfehler. Der CI-Test prüft Strg+V mit kopierten Dateipfaden in der Windows-Zwischenablage. Alle Bilder sind temporäre Testkopien. [Abnahmetest](../tests/integration/desktop_windows.py)

Auf einem angemeldeten Windows-Desktop mit gebauter CLI und Oberfläche lässt sich der Vergleich wiederholen.

```powershell
python -m pip install Pillow==13.0.0 playwright==1.58.0
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe
```

Mit `--recipes-only` prüft derselbe Aufruf die mitgelieferten und eigenen Bildrezepte, einschließlich Öffnen, Bearbeiten und Speichern eigener JSON-Dateien.

Mit `--proof-only` prüft derselbe Aufruf den Stapel-Prüfbogen, mit `--conditions-only` die Rezeptbedingungen. `--psd-only` prüft PSD-Import und Bildvergleich. `--obs-video-only` prüft Einzel- und Stapelexport mit beiden Formaten, Tonspurwahl, Dateilimits und Größenvergleich. `--media-tabs-only` prüft mit FFmpeg und FFprobe, dass der Wechsel zwischen Bilder, Video und Audio alle drei vorbereiteten Aufträge ausführbar hält.

`--workspace-only` prüft die drei Spalten in einem normalen, kleinen und maximierten Windows-Fenster. Mit `--screenshot arbeitsflaeche.png` speichert der Test die Ansicht für Video sowie je eine Aufnahme der Reiter Bilder und Audio.

`--preview-loading-only` prüft die Ladeanzeige bei laufender Vorschau, Abschluss, Fehler und Abbruch sowie mit reduzierter Bewegung.

`--appearance-only` prüft die gespeicherte Darstellungswahl, simulierte Systemwechsel im laufenden Fenster, beide Monogramme, die Farben der drei Medienbereiche, die Kontexthilfe und den Dialog für die Bildvorschau. Mit `--screenshot dunkelmodus.png` speichert der Test die Ansicht mit einer vorbereiteten Bildvorschau.

Auf einem separaten Testdesktop aktiviert `--test-clipboard` zusätzlich den Strg+V-Test. Er legt eine Dateiliste und anschließend einen Textpfad in die Windows-Zwischenablage.

Mit `--test-sound` spielt der Fenstertest den Abschlusston über die Windows-Audioausgabe ab und prüft, dass sich die Test-App anschließend beendet. Die Anforderung zum Herunterfahren wird im Rust-Test von einer Testfunktion aufgezeichnet. [Fenstertest](../tests/integration/desktop_windows.py) · [Native Abschlussaktionen und Tests](../apps/desktop/src-tauri/src/completion.rs)

## CLI bauen und verwenden

Für einen kompletten Ordner oder ein ZIP genügt ein gespeichertes Rezept. Das Beispiel erzeugt in einem Lauf vier PNG-Größen. Aus `Audio/mute.png` und `Video/mute.png` entstehen je Größe zwei Dateien mit ihren ursprünglichen Namen. Die Vorschau zeigt die Zielpfade und Maße. [Mehrgrößen-Rezept](../examples/mehrgroessen.json) · [Rezepte verwenden](cli.md#mehrgrößen-rezepte-für-ordner-und-zip)

Fotostapel lassen sich nach Bildtitel und Aufnahmedatum aus den Metadaten benennen. Das Beispiel erzeugt Namen wie `Sommerreise_2024-02-29_Steg.jpg`. Bei leerem Titel kannst du den ursprünglichen Namen, einen festen Text oder eine laufende Nummer wählen. [Fotorezept](../examples/fotonamen.json)

Für gemischte Hoch- und Querformate kannst du pro Ausgabe die kurze oder die lange Kante festlegen. Das Beispiel erzeugt beide Varianten mit 1200 Pixeln in einem Durchlauf. [Kantenrezept](../examples/fotokanten.json)

Der Build benötigt stabiles Rust, CMake, einen C/C++-Compiler, NASM und Perl im Suchpfad. Unter Windows werden die MSVC Build Tools mit den Komponenten C++ Clang-Compiler und ClangCL-Toolset sowie das Windows SDK verwendet. Unter Ubuntu können NASM und Perl über die Paketverwaltung installiert werden. Die Bildcodecs einschließlich libavif, libaom und libjxl werden beim Bauen in das Programm eingebunden.

```sh
cargo build --release --locked --workspace
cargo run --release --locked -- capabilities
cargo run --release --locked -- run "input/Original.png" "output/Original.png"
cargo run --release --locked -- run "input/Motiv.png" "output/Motiv.webp"
cargo run --release --locked -- run "input/Scan.png" "output/Scan.tif"
cargo run --release --locked -- run "input/Foto.png" "output/Foto.avif"
cargo run --release --locked -- run "input/Aufnahme.heic" "output/Aufnahme.jpg" --jpeg-quality 92
cargo run --release --locked -- run "input/Foto.png" "output/Foto.heic"
cargo run --release --locked -- run "input/Original.jpg" "output/Archiv.jxl"
cargo run --release --locked -- run "output/Archiv.jxl" "output/Original-wiederhergestellt.jpg"
cargo run --release --locked -- run --job auftrag.json
cargo run --release --locked -- plan --recipe examples/mehrgroessen.json --input "Mein Pack.zip" --output "Website"
cargo run --release --locked -- run --recipe examples/mehrgroessen.json --input "Mein Pack.zip" --output "Website"
cargo run --release --locked -- plan --recipe examples/mehrgroessen.json --file "Reise/See.jpg" --file "Studio/Porträt.jpg" --output "Website"
```

Bei Stapeln zeigt `run --job auftrag.json --progress` den Fortschritt pro Ausgabe an. Strg+C beendet den Lauf nach der aktiven Ausgabe. Ein erneuter Lauf mit demselben Plan überspringt belegte Ziele und verarbeitet die ausstehenden Ausgaben. [Abbruch und Wiederaufnahme](cli.md#fortschritt-abbruch-und-wiederaufnahme)

Originaldateien werden standardmäßig behalten. Im Rezept oder pro Quelle im Stapelauftrag lassen sich Ersetzen, Papierkorb oder dauerhaftes Löschen wählen. Die Aktion setzt voraus, dass alle Varianten dieser Quelle erfolgreich exportiert und geprüft wurden. [Umgang mit Originaldateien](cli.md#umgang-mit-originaldateien)

Bei einem 16-Bit-Scan können PNG-, TIFF- und JPEG-XL-Ziele die volle Farbtiefe, den Alphakanal und das eingebettete ICC-Profil übernehmen. Mehrseitige TIFFs meldet die CLI bereits bei der Planung. [Unterstützte Formate und Farbprofile](cli.md#formate-bei-größenänderungen)

Die CLI liest und schreibt statische 8-Bit-SDR-Bilder als HEIC/HEIF. Beim Export prüft sie die dekodierten Farb- und Alphawerte. Mit `--heic-lossy 85` lässt sich die Farbqualität für eine kleinere Datei wählen. Der Alphakanal bleibt exakt. [HEIC-Eingabe](cli.md#heic-eingabe) · [HEIC-Ausgabe](cli.md#heic-ausgabe)

Eingebettete RGB- und Graustufen-ICC-Profile werden beim Skalieren automatisch berücksichtigt. PNG, JPEG und RGB-WebP übernehmen das Quellprofil. Beim Export eines profilierten Graustufenbildes nach WebP rechnet die CLI die Farben nach sRGB um. [ICC beim Skalieren](cli.md#icc-beim-skalieren)

Skalierungsaufträge berücksichtigen alle acht EXIF-Ausrichtungen. Eine Zielbreite, ein Ausschnitt oder ein Rand beziehen sich auf das sichtbare Bild. Die Ausgabe speichert die ausgerichteten Pixel auch beim Wechsel zwischen PNG, JPEG und WebP. [EXIF beim Skalieren](cli.md#exif-beim-skalieren)

Mit `"metadata": {"exif": true, "xmp": true}` im jeweiligen `resize`-Abschnitt übernimmt die CLI beide Metadatenblöcke. Beide Schalter lassen sich einzeln setzen und sind standardmäßig aus. Liegt XMP im Bildformat und in EXIF-Tag 700, führt die CLI ergänzende Angaben zusammen. Bei Widersprüchen meldet sie standardmäßig das betroffene Feld. Mit `resize.metadata.xmp_conflict` kann je Ziel das Bildformat (`prefer_native`) oder Tag 700 (`prefer_tag_700`) Vorrang erhalten. Vorhandene Drehhinweise werden auf 1 gesetzt. Große XMP-Pakete bis 8 MiB lassen sich zwischen PNG, WebP und JPEG übertragen. Bei Bedarf schreibt die CLI Adobe Extended XMP. [Metadaten je Skalierungsziel](cli.md#metadaten-je-skalierungsziel)

Bei einem XMP-Konflikt zeigt der Bericht pro Ausgabe den Feldpfad, beide Quellwerte und den ausgewählten Wert. Bei Drehhinweisen und Bildmaßen nennt er zusätzlich den normalisierten Wert für die Zieldatei. Sind mehrere Ziele blockiert, zeigt die Planung alle betroffenen Quellen und Ziele zusammen unter `blocked_outputs`. [Beispiel für den XMP-Konfliktbericht](cli.md#xmp-konfliktbericht)

Das Programm liegt unter `target/release/compression-tool.exe` (Windows) bzw. `target/release/compression-tool` (Linux). Ein erfolgreicher manueller Build stellt die ausführbaren Dateien als GitHub-Artefakte bereit. Bei einem unter Linux entpackten Artefakt bei Bedarf `chmod +x compression-tool` ausführen. [CLI und JSON-Bericht](cli.md)

## Lokal testen

Für die Kurzprüfung im Projektordner werden Rust mit rustfmt und Python 3.12 mit Pillow 13.0.0 benötigt. Der Codec-Test erzeugt ein kleines PNG im Speicher, kodiert es mit zwei WebP-Einstellungen und vergleicht RGBA-Werte, ICC-Profil und EXIF-Orientierung.

```sh
cargo fmt --all -- --check
python tests/codec/test_webp_exact.py
```

Für die Kurzprüfung genügt `python -m pip install Pillow==13.0.0` in einer virtuellen Python-Umgebung. Für Integrationstests die zur Änderung passenden Fälle aus der folgenden Liste wählen. Sie rufen die lokal gebaute CLI auf. Die erste Zeile installiert die Testabhängigkeiten. Unter Linux den Programmpfad ohne `.exe` angeben.

```sh
python -m pip install imagecodecs==2026.11.11 Pillow==13.0.0 pillow-heif==1.9.0 jpeglib==1.0.2 pypng==0.20220715.0 tifffile==2025.6.11
python tests/integration/png_cli.py target/release/compression-tool.exe
python tests/integration/large_png_cli.py target/release/compression-tool.exe
python tests/integration/jpeg_cli.py target/release/compression-tool.exe
python tests/integration/webp_cli.py target/release/compression-tool.exe
python tests/integration/resize_cli.py target/release/compression-tool.exe
python tests/integration/edge_resize_cli.py target/release/compression-tool.exe
python tests/integration/recipe_cli.py target/release/compression-tool.exe
python tests/integration/output_options_cli.py target/release/compression-tool.exe
python tests/integration/original_actions_cli.py target/release/compression-tool.exe
python tests/integration/photo_recipe_cli.py target/release/compression-tool.exe
python tests/integration/file_recipe_cli.py target/release/compression-tool.exe
python tests/integration/variant_conditions.py target/release/compression-tool.exe target/release/compression-mcp.exe
python tests/integration/recipe_compat_cli.py target/release/compression-tool.exe
python tests/integration/resize16_cli.py target/release/compression-tool.exe
python tests/integration/tiff_cli.py target/release/compression-tool.exe
python tests/integration/psd_cli.py target/release/compression-tool.exe --mcp target/release/compression-mcp.exe
python tests/integration/avif_cli.py target/release/compression-tool.exe
python tests/integration/heic_cli.py target/release/compression-tool.exe
python tests/integration/heic_export_cli.py target/release/compression-tool.exe
python tests/integration/jxl_cli.py target/release/compression-tool.exe
python tests/integration/icc_resize_cli.py target/release/compression-tool.exe
python tests/integration/exif_resize_cli.py target/release/compression-tool.exe
python tests/integration/metadata_resize_cli.py target/release/compression-tool.exe
python tests/integration/extended_xmp_cli.py target/release/compression-tool.exe
python tests/integration/embedded_xmp_cli.py target/release/compression-tool.exe
python tests/integration/reconcile_xmp_cli.py target/release/compression-tool.exe
python tests/integration/xmp_conflict_cli.py target/release/compression-tool.exe
python tests/integration/quality_cli.py target/release/compression-tool.exe
python tests/integration/cancel_cli.py target/release/compression-tool.exe
```

Der OBS-Test verarbeitet die mitgelieferte zweispurige Hybrid-MP4 offline mit FFmpeg und FFprobe. Mit `--long-upload` prüft er zusätzlich beide Formate mit 1 MB Limit, 30 Sekunden Laufzeit und 900 Bildern. Die Windows-Fensterprüfung benötigt zusätzlich Playwright für Python.

```sh
python tests/integration/video_cli.py target/release/compression-tool.exe target/release/compression-mcp.exe
python tests/integration/video_batch.py target/release/compression-tool.exe target/release/compression-mcp.exe
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe --obs-video-only
python tests/integration/audio_cli.py target/release/compression-tool.exe target/release/compression-mcp.exe
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe --audio-only
```

Der Qualitätstest erzeugt RGBA-Referenzen mit 8 und 16 Bit pro Kanal und misst die PNG-Presets Schnell, Adaptiv und Gründlich. Private Testbilder gehören nach `tests/private/`, lokale Stapelquellen nach `input/` und erzeugte Ergebnisse nach `output/`. [Messwerte und Prüfumfang](funktionskatalog.md#qualität-und-stapelzuverlässigkeit)

## Vollständigen Build manuell starten

Auf GitHub unter **Actions → Build und Abnahme → Run workflow** den gewünschten Branch auswählen und den Start bestätigen. Der Lauf baut und prüft Windows und Ubuntu, führt den separaten Windows-Fenstertest aus und stellt die geprüften Pakete als Artefakte bereit. Lokal bleiben die Kurztests der reguläre Prüfschritt bei Pushes und Pull Requests. [Manuellen Build öffnen](https://github.com/fxde84/Compression-Tool/actions/workflows/build-manuell.yml)
