# Handbuch für FX Compress & Convert

[English](en/handbook.md) · **Deutsch**

Die Windows-App führt dich von der Dateiauswahl über die Einstellungen bis zur Exportvorschau. Hier findest du die einzelnen Arbeitsschritte sowie die Anleitungen für die Kommandozeile, den Build und die lokalen Tests.

- [Windows-App starten und Bilder verarbeiten](#windows-oberfläche-starten) · [Photoshop-Dateien als WebP](#photoshop-datei-als-webp-exportieren) · [Eigene Rezepte](#eigene-ausgabegrößen-im-rezepteditor)
- [Eine OBS-Aufnahme exportieren](#eine-obs-aufnahme-als-mp4-oder-webm-exportieren) · [Mehrere Aufnahmen exportieren](#mehrere-obs-aufnahmen-auf-einmal-exportieren) · [Audio umwandeln](#audiodateien-umwandeln-oder-verkleinern)
- [Windows-App bauen](#windows-app-bauen-und-prüfen) · [Kommandozeile verwenden](#cli-bauen-und-verwenden) · [Lokal testen](#lokal-testen)

[Zur Projektübersicht](../README.de.md) · [Screenshots](screenshots/README.de.md)

Dieses Handbuch folgt dem Entwicklungsstand. Die Anleitungen für die installierte Version sind in den jeweiligen [Versionshinweisen](https://github.com/fxde84/FX-Compress-and-Convert/releases) verlinkt.

## Windows-Oberfläche starten

Wähle unter [GitHub Releases](https://github.com/fxde84/FX-Compress-and-Convert/releases) die passende Version für Windows x64.

- **Setup für den eigenen PC.** Lade die Datei mit dem Namensende `Windows-x64-Setup.exe` herunter und führe sie aus. Danach findest du **FX Compress & Convert** im Startmenü deines Windows-Kontos. Über **Einstellungen → Apps** kannst du das Programm wieder entfernen. Deine Einstellungen, Protokolle und exportierten Dateien bleiben erhalten.
- **Portables ZIP für einen Ordner oder USB-Stick.** Entpacke das ZIP vollständig in einen beschreibbaren Ordner und öffne dort `compression-desktop.exe`. Zum Mitnehmen beendest du die App und kopierst den ganzen Ordner. Er enthält auch die Einstellungen und Protokolle unter `Daten`.

Beide Downloads enthalten die Werkzeuge FFmpeg und FFprobe für Audio und Video. Für die Oberfläche benötigt die App die **Microsoft Edge WebView2 Runtime**. Fehlt sie, kannst du über den Starthinweis die Downloadseite von Microsoft öffnen. [WebView2 herunterladen](https://developer.microsoft.com/microsoft-edge/webview2/#download)

Beim Start fragt die Desktop-App bei GitHub nach der neuesten stabilen Veröffentlichung von FX Compress & Convert. Gibt es eine neuere Version, zeigt sie die Versionsnummer an. **Download öffnen** öffnet die zugehörige Release-Seite im Standardbrowser. Dort wählst du das Setup oder das portable ZIP. **Später** schließt den Hinweis für diese Sitzung. Ohne Internet kannst du wie gewohnt weiterarbeiten.

### Im Hauptfenster arbeiten

Wähle **Bilder**, **Video** oder **Audio**. Links öffnest du die Quelldateien. In der Mitte wählst du die Einstellungen und das Exportziel. Rechts siehst du die geplanten Ausgaben und nach dem Export den Größenvergleich. Lange Listen kannst du innerhalb ihrer Spalte scrollen.

Beim Wechsel zwischen den Reitern bleiben Dateiauswahl, Einstellungen und geprüfte Exportpläne während der Sitzung erhalten. **Neuer Auftrag** leert den aktuellen Bereich. Ziehst du Dateien ins Fenster oder fügst sie aus dem Explorer ein, öffnet sich der passende Reiter.

Unter **Darstellung** folgt **System** dem Windows-Farbschema, auch wenn du es bei laufender App änderst. Mit **Hell** oder **Dunkel** legst du die Darstellung selbst fest. Die App merkt sich deine Wahl. Über das **i** neben einer Einstellung kannst du eine Erklärung öffnen. Mit der Tastatur erreichst du das Symbol über Tab, öffnest es mit der Eingabetaste und schließt es mit Esc.

Beim ersten Start folgt die App der Anzeigesprache des Systems. Bei Deutsch, einschließlich regionaler Varianten wie Deutsch (Schweiz), erscheint die Oberfläche auf Deutsch. Für alle anderen Systemsprachen verwendet sie Englisch.

Unter **Sprache / Language** kannst du **System**, **Deutsch** oder **English** wählen. Die Oberfläche wechselt sofort. Deine Dateien, Einstellungen und laufenden Exporte bleiben erhalten. Die App merkt sich deine Wahl für den nächsten Start.

### Metadaten bearbeiten

[Metadatenansicht](screenshots/development/metadata-de.png)

Öffne **Metadaten** oben im Fenster. Links siehst du die bereits geladenen Quellen aus **Bilder**, **Video** und **Audio**. Du kannst auch in der mittleren Spalte eines Medienbereichs auf **Metadaten bearbeiten** klicken. Dann ist dieser Bereich vorausgewählt. Mit **Alle** kehrst du zur gemeinsamen Liste zurück. Auch im Rezept abgewählte Dateien bleiben sichtbar. Bei gleichnamigen Dateien hilft der Pfad, bei ZIP-Dateien zusätzlich der Eintrag im Archiv.

1. Wähle links eine Datei. Die Mitte zeigt die verfügbaren Felder für diese Datei. Suche nach Feldname oder Wert. Unter **Nur lesen** stehen unter anderem technische Daten wie Codec und Abtastrate.
2. Ändere einen Text oder leere das Feld, um den bisherigen Wert zu entfernen. Die gemeinsame Copyright-Angabe für Bilder lässt sich nur ersetzen. Rechts siehst du vor dem Speichern die Änderungen. Beim Wechsel zu einer anderen Datei bleiben Entwürfe während der Sitzung erhalten.
3. Prüfe den Zielnamen und wähle **Kopie exportieren**. Die App schreibt nur die ausgewählte Datei im bisherigen Format. Standardmäßig liegt die Kopie mit dem Zusatz `-meta` neben der Quelle oder dem ZIP. Ein belegtes Ziel bleibt unangetastet. Ändert sich die Quelle, lade die Felder neu.
4. **Änderungen verwerfen** betrifft die aktuelle Datei. **Neuer Auftrag** im Reiter **Metadaten** verwirft alle Metadatenentwürfe. Die Quellen, Rezepte und vorbereiteten Exportpläne der anderen Reiter bleiben erhalten. Die Änderungen fließen nur in die eigene Kopie ein. Für eine anschließende Konvertierung mit geänderten Tags verwende diese Kopie als Quelle.

Bei JPEG, statischem PNG und statischem WebP hängen die bearbeitbaren Felder vom Bild ab. Dazu gehören Copyright, ausgewählte EXIF-Texte, vorhandene beschreibende XMP-Felder und eindeutige PNG-Textfelder. XP-Felder wie `XPTitle` unterstützen Unicode. Klassische EXIF-Texte wie `Artist` benötigen ASCII. Andere Bildformate können in der Liste erscheinen, ohne dass sich Felder ändern lassen.

Für WAV, FLAC, MP3, M4A, Ogg, Opus, MP4 und MKV stehen je nach Format etwa Titel, Interpret, Album und Kommentar bereit. Die App kopiert die Medien ohne erneute Kodierung und liest die geänderten Felder zur Kontrolle zurück. Lässt sich ein Wert nicht übernehmen, erhältst du eine Meldung. Das Leeren einzelner Felder ist keine vollständige Entfernung privater Daten. Alte Daten können zum Beispiel in ungenutzten EXIF-Bereichen erhalten bleiben.

### Bilder auswählen, prüfen und exportieren

1. **Bilder hinzufügen.** Ziehe einzelne Bilder ins Fenster, füge sie mit Strg+V aus dem Explorer ein oder klicke auf **Dateien oder ZIP öffnen**. Für einen ganzen Ordner wähle **Ordner wählen**. Ein Ordner oder ein einzelnes ZIP ersetzt die bisherige Bildauswahl.
2. **Auswahl eingrenzen.** Entferne die Häkchen bei Bildern, die du auslassen möchtest. Über **Format** kannst du z. B. nur PNGs anzeigen. Vorschau und Export verwenden die angehakten Bilder des angezeigten Formats. **Alle Formate** blendet die übrigen Bilder mit ihren bisherigen Häkchen wieder ein.
3. **Rezept wählen.** Ein Rezept legt fest, welche Dateien entstehen. Wähle unter **Bildeinstellungen** eine Vorlage aus **Mitgelieferte Rezepte** oder lade mit **Öffnen …** ein eigenes JSON-Rezept. Wähle unten in der Mitte den Zielordner.
4. **Vorschau erstellen.** Klicke auf **Vorschau erstellen**. Rechts siehst du die geplanten Dateinamen, Bildmaße und Aktionen an Originaldateien. Zeigen zwei Varianten auf dasselbe Ziel, ändere Namen oder Zielordner. Erstelle nach einer Änderung der Bildauswahl die Vorschau erneut.
5. **Export starten.** Prüfe die Vorschau und klicke auf **Export starten**. Das Ergebnis nennt für jede geschriebene Variante die ursprüngliche und die fertige Dateigröße. Es zeigt auch übersprungene Dateien, Fehler und ausgeführte Aktionen an Originalen. Mit **Abbrechen** endet der Lauf nach der aktuellen Ausgabe.

**Zielordner.** Lässt du das Feld leer, legt die App normalerweise einen Unterordner `Export` an. Bei einzeln gewählten Bildern liegt er neben dem ersten ausgewählten Bild, bei einem Ordner im Quellordner und bei einem ZIP neben dem Archiv. Verwendet dein Rezept den Eingabeordner direkt als Ziel, prüfe die geplanten Pfade. Für Bilder aus unterschiedlichen Quellordnern brauchst du dafür einen gemeinsamen Zielordner.

**Beispiel für zwei Größen.** Das Rezept **Jedes Bild als zwei PNGs exportieren** erzeugt aus einem Foto mit 2400 × 1600 Pixeln diese Dateien:

| Zielunterordner | Vorgabe | Maße im Beispiel |
| --- | --- | --- |
| `Kurze Kante` | Die kürzere Seite ist höchstens 1200 Pixel lang. | 1800 × 1200 Pixel |
| `Lange Kante` | Die längere Seite ist höchstens 1200 Pixel lang. | 1200 × 800 Pixel |

Das Seitenverhältnis bleibt erhalten. Kleinere Bilder werden nicht vergrößert.

**Dateigrößen lesen.** Ein Klick auf **Dateiname**, **Pfad** oder **Größe** sortiert die Bildliste. Die Verarbeitungsreihenfolge bleibt dabei gleich. Bei ZIP-Dateien bezieht sich die Größenangabe auf das entpackte Bild. Klappe bei kleinem Fenster **Größenvergleich des Auftrags** auf, um die Summe zu sehen. Dafür zählt jedes Original, von dem mindestens eine Ausgabe geschrieben wurde, einmal. Entstehen aus einem Original mit 1.000 Byte zwei Varianten mit je 600 Byte, ist jede Variante 40 % kleiner. Zusammen belegen sie 1.200 Byte und damit 20 % mehr als das Original.

**Dateigröße vorab schätzen.** Die App verarbeitet mit **Dateigröße schätzen** bis zu drei Quellen mit allen Varianten im Arbeitsspeicher. Bei höchstens drei Quellen ist die Summe gemessen. Größere gleichartige Stapel werden anhand der Stichprobe hochgerechnet. Bei gemischten Formaten oder bedingten Ausgaben siehst du die gemessene Stichprobe.

**Große PNGs.** Die komprimierte Quelldatei darf bis zu 128 MiB groß sein. Für die Bearbeitung in Originalgröße zählt außerdem der Arbeitsspeicher, den das entpackte Bild und seine Verarbeitung benötigen. Ist das gewählte RAM-Budget zu klein, zeigt die Vorschau den benötigten und den verfügbaren Speicher an.

### Photoshop-Datei als WebP exportieren

1. Ziehe die PSD ins Fenster. Mit **Dateigröße optimieren · Auflösung behalten** wird ihr gespeichertes Gesamtbild als verlustfreies WebP ausgegeben. Wenn alle Bilder eines gemischten Stapels WebP werden sollen, wähle **In WebP umwandeln · Auflösung behalten**.
2. Klicke auf **Vorschau erstellen**. Öffne bei der gewünschten Datei die **Bildvorschau**, um Motiv, Pixelmaße und Dateigröße zu vergleichen.
3. Klicke auf **Export starten**. Breite und Höhe bleiben bei diesen Vorlagen erhalten. Wie viel Speicherplatz die Umwandlung spart, hängt von der Quelle ab.

Die App liest RGB-PSDs mit 8 Bit pro Kanal. Sie verwendet das in der Datei gespeicherte Gesamtbild mit sichtbaren Ebenen, Effekten und Transparenz. Meldet die App ein fehlendes Gesamtbild, speichere die PSD in Photoshop erneut mit maximierter PSD-Kompatibilität. Für eine kleinere Webdatei kannst du im Rezepteditor auch Breite, WebP-Qualität oder eine maximale Dateigröße festlegen. [Unterstützte PSD-Dateien und Größenlimits](cli.md#photoshop-dateien-als-webp)

### Original und Variante vor dem Export vergleichen

Klicke auf **Vorschau erstellen** und dann rechts unter **Exportvorschau** bei der gewünschten Datei und Variante auf **Bildvorschau**. Die App kodiert diese eine Variante im Arbeitsspeicher. Links siehst du das Original, rechts die Variante mit den aktuellen Rezepteinstellungen. Bei beiden stehen die Maße und die genaue Dateigröße in Byte, einschließlich der eingebetteten Metadaten. Die Differenz zeigt auch, wenn die Variante größer wird.

Bei großen PNGs ab acht Megapixeln, die du in Originalgröße verlustfrei optimierst, kannst du beide Bilder prüfen und zoomen, während die App die genaue Dateigröße berechnet. Dafür prüft sie die Quelldatei und verwendet ihre Pixel für beide Ansichten. Der Größenvergleich erscheint, sobald der Encoder die Messung abgeschlossen hat. Öffnest du dieselbe Variante im selben Plan erneut, kann die App den letzten Messwert nach erneuter Prüfung übernehmen. Bei einer großen PNG-, JPEG- oder WebP-Quelle mit Größenänderung oder Formatwechsel erscheint zuerst das Original. Rechts siehst du die Variante, sobald ihre tatsächlichen Ausgabedaten vorliegen. Für die gleichzeitige Anzeige und Berechnung muss das RAM-Budget ausreichen.

Mit **Ganzes Bild einpassen** siehst du das ganze Motiv. Für Details kannst du auf **1:1** oder eine Vergrößerung wechseln. Ist eine feste Byteobergrenze unerreichbar, zeigt die App die kleinste getestete Dateigröße und die zugehörige Qualität. Du kannst den Dialog schließen, das Rezept ändern und erneut **Vorschau erstellen**. Erst **Export starten** schreibt die Ausgaben und führt gewählte Aktionen an Originaldateien aus.

### Original und Export ansehen

Nach dem Export öffnet **Bilder vergleichen** an der jeweiligen Ergebniszeile das Original und die geschriebene Variante nebeneinander. Bei einem ZIP liest die App den zugehörigen Eintrag im Archiv. Der Vergleich unterstützt statische PNG-, JPEG- und WebP-Bilder, auch beim Wechsel zwischen diesen Formaten, sowie den Vergleich einer PSD mit ihrem WebP.

Wähle für transparente Motive einen weißen, schwarzen oder karierten Hintergrund. Bei **1:1** entspricht ein Bildpixel einem Bildschirmpixel. Die Vergrößerung gilt für beide Seiten. So siehst du ein 64er-Icon in seiner tatsächlichen Größe oder kannst einzelne Pixel an der Kontur untersuchen. Die App prüft beim Öffnen die Dateien anhand ihrer Prüfsummen. Fehlt das Original oder wurde eine Datei inzwischen geändert, nennt der Dialog den Grund. [Abnahme des Bildvergleichs](funktionskatalog.md#visueller-bildvergleich)

So sieht der Vergleich bei einem verlustfreien WebP-Export aus. [Beispiel in Hell](screenshots/vergleich-hell.png) · [Beispiel in Dunkel](screenshots/vergleich-dunkel.png)

### Einen ganzen Stapel im Prüfbogen ansehen

Klicke nach dem Export rechts auf **Prüfbogen öffnen**. Du siehst eine Übersicht der gespeicherten Bilder. Auf hellem und dunklem Grund entspricht ein Bildpixel einem Bildschirmpixel. Ein 64er-Icon bleibt so auch neben einem großen Foto 64 Pixel breit. Größere Bilder kannst du innerhalb der Karte durchscrollen oder einzeln öffnen.

Wähle eine Rezeptvariante, um zum Beispiel alle Icons mit 64 Pixeln Breite aus einem Ordner oder ZIP nebeneinander zu sehen. Der Bogen zeigt zwölf Einträge pro Seite. Die Auswahl nach Variante und Status gilt für den gesamten Stapel.

- **Bewusst ausgelassen** zeigt die nicht erfüllte Rezeptbedingung. Bei einem vollständig entfallenen Auftrag kannst du den Bogen direkt aus der Vorschau öffnen.
- **Datei fehlt** nennt den erwarteten Zielpfad. Mit **Dateien erneut prüfen** erkennst du auch nachträglich entfernte oder wiederhergestellte Exporte.
- Ein belegtes Ziel, ein Exportfehler oder eine seit dem Export veränderte Datei erhält einen eigenen Hinweis. Beim Laden eines Bildes prüft die App seine Bytes gegen die SHA-256-Prüfsumme des Exports.

Klicke auf ein Bild, um es genauer anzusehen. Bei unterstützten Paaren öffnet sich der Vergleich mit dem Original. [Prüfung mit Ordner und ZIP](../tests/integration/desktop_proof.py)

[Prüfbogen ansehen](screenshots/development/proof-sheet-de.png)

### Eigene Ausgabegrößen im Rezepteditor

Unter **Bedingungen für das Quellbild** kannst du für jede Variante festlegen, für welche Originale sie gilt. Wähle zum Beispiel JPEG und eine Mindestbreite von 1.600 Pixeln für ein Webfoto. Für Icons kannst du PNG und WebP zulassen und tatsächlich transparente Pixel verlangen. Ohne Bedingungen gilt die Variante für alle ausgewählten Quellen. In der Exportvorschau siehst du auch die entfallenen Varianten mit dem Grund. [Beispielrezept für Fotos, transparente Icons und Originalkopien](../examples/fotos-und-transparente-icons.json)

Ein Klick auf die Kopfzeile klappt eine Variante ein oder aus. Gib ihr einen Namen wie **Freigabemaster** oder **Shop-Vorschau**. Der Name bleibt in der eingeklappten Kopfzeile sichtbar und wird im Rezept gespeichert. Die Dateinamen der exportierten Bilder bestimmst du über das Feld **Dateiname der Variante**. Auch eingeklappte Varianten werden exportiert.

So erstellst du ein eigenes Rezept mit mehreren Breiten:

1. Klicke auf **Neu**, wähle **Breite** als Größenmodus und gib die erste Breite in Pixeln ein.
2. Klicke auf **Variante hinzufügen** und lege die nächste Breite und das Ausgabeformat fest. Unter **Weitere Variantenoptionen** kannst du für jede Ausgabe einen eigenen Dateinamen und Zielunterordner wählen.
3. Speichere das Rezept über **Speichern unter …**, z. B. als `Vier Breiten.json`. Mit **Öffnen …** kannst du es später wiederverwenden.

Beispiel mit zwei Breiten: Wähle PNG mit 256 Pixeln Breite im Zielunterordner `Gross` und PNG mit 128 Pixeln Breite in `Klein`. Die Namensvorlage `{name}_{width}x{height}` erzeugt aus `motiv.png` (512 × 384 Pixel) die Dateien `Gross/motiv_256x192.png` und `Klein/motiv_128x96.png`. Die Platzhalter für die Bildmaße kannst du direkt im Editor in die Vorlage einfügen.

Unter **Skalierungsfilter** kannst du für jede Ausgabegröße zwischen **Geglättet**, **Detailbetont (Lanczos 3)** und **Nächster Nachbar** wählen. Das Beispielrezept verwendet Lanczos für feine Konturen bei 64 Pixeln und die bilineare Glättung bei 128 und 256 Pixeln. Jede Größe entsteht direkt aus dem Original. [Beispielrezept](../examples/icon-katalog-lanczos-64.json) · [Vergleich an 64er-Icons](rgba-stapel.md#welcher-filter-passt-für-64-pixel)

Für eine unveränderte Masterdatei in der Lieferung wähle in einer Variante **Original bytegleich mitliefern** und einen Zielunterordner. Die übrigen Varianten können aus derselben Quelle kleinere Bilder erzeugen. Das Namensfeld jeder Variante nimmt Bausteine wie `{name}` und `{width}` auf. Ein leeres Feld verwendet die gemeinsame Namensvorlage. Aus `motiv.png` können so in einem Auftrag `Master/motiv.png` und `Web/motiv_64.png` entstehen. Der Bericht bestätigt die Masterkopie per SHA-256. [Rezept für 512er-Master und drei Kleingrößen](../examples/icon-katalog-original-und-kleingroessen.json)

„Speichern unter …“ schreibt das Rezept als JSON, auch schon vor der Bildauswahl. Mit „Öffnen …“ lässt es sich für einen weiteren Stapel bearbeiten. Dieselbe Datei funktioniert in der CLI mit `plan --recipe` und `run --recipe`. [CLI-Beispiele für Rezepte](cli.md#mehrgrößen-rezepte-für-ordner-und-zip)

Wenn du mit einer anderen Vorlage weiterarbeitest, bleibt die vorherige ungespeicherte Fassung während der Sitzung unter **Weitere ungespeicherte Entwürfe** erreichbar. Für spätere Sitzungen verwende **Speichern unter …**. **Neuer Auftrag** leert die Bildauswahl.

### Fotos drehen und zuschneiden

[Rezepteditor ansehen](screenshots/development/rotate-and-crop-de.png)

Öffne im Reiter **Bilder** eine Ausgabevariante im Rezepteditor. Unter **Weitere Variantenoptionen → Drehen und Zuschneiden** wählst du eine Drehung im Uhrzeigersinn oder aktivierst **Ausschnitt festlegen**. Gib den Abstand von links und oben sowie Breite und Höhe in Pixeln ein. Links oben ist die Position (0, 0).

Bei **Erst drehen, dann zuschneiden** beziehen sich die Koordinaten auf das gedrehte Foto. Bei **Erst zuschneiden, dann drehen** schneidest du im aufrecht angezeigten Original. Die Kameraausrichtung wird dabei berücksichtigt. Die Größenangabe der Variante gilt anschließend. **Originalgröße** übernimmt die Maße des bearbeiteten Ausschnitts. Bei einem Ausschnitt außerhalb eines Bildes meldet die Vorschau dessen verfügbare Maße.

Für ein Shopbild und einen Banner lege zwei Varianten mit eigenen Ausschnitten und Zielpfaden an. **Vorschau erstellen** zeigt die gewählte Reihenfolge und die Zielmaße je Variante. Über **Bildvorschau** siehst du bei unterstützten Formaten das Original neben dem Export.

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

Im **Rezepteditor** kannst du **Kleinste Dateigröße · pixelgenau** für jede PNG-Ausgabe separat wählen. Wählst du eine andere Zielauflösung, gilt die pixelgenaue Prüfung für das bereits skalierte Bild. Soll ein Masterbild seine getrennten Kanäle für Rot, Grün, Blau und Deckkraft behalten, wähle **Kleinste Dateigröße · pixelgenau, RGBA beibehalten**. Im Exportergebnis siehst du den tatsächlichen Farbtyp, die Bittiefe und die Dateigröße. [Beispielrezept](../examples/kleinste-pixelgleiche-png.json) · [Optionen und Grenzen der Suche](cli.md#kleinste-pixelgleiche-png)

Für große PNG-Stapel gibt es im Rezepteditor **Schnell · RGBA beibehalten**. Die Vorschau prüft die vier Kanäle, der Export verwendet die schnelle Kompression. [Messwerte und 64er-Vergleich](rgba-stapel.md)

### Copyright für einen Fotostapel eintragen

1. Fotos hinzufügen oder einen Ordner bzw. ein ZIP wählen. Für einen reinen Metadatenexport **Wie Quelle** als Ausgabeformat und **Originalgröße** als Größenmodus wählen. Unter **Weitere Rezeptoptionen** die Einstellung **Copyright-Vermerk bearbeiten** aktivieren und den gewünschten Text eingeben, etwa `© Foto Müller`.
2. Die Voreinstellung ergänzt fehlende Vermerke. Zum Vereinheitlichen vorhandener Angaben die Regel zum Ersetzen auswählen. „Vorschau erstellen“ zeigt für jedes Foto den gelesenen Wert und den geplanten Eintrag.
3. Den Zielordner prüfen und den Export starten. Bei einem reinen Metadatenexport bleiben die kodierten Bilddaten, Bildtitel, Aufnahmezeit und sonstigen Fotometadaten erhalten. Hat ein Foto bereits den gewünschten Eintrag, ist seine Ausgabekopie bytegleich.

Unterstützt werden JPEG, statisches PNG und statisches WebP. Die Einstellung lässt sich auch als Teil eines Größenrezepts speichern. Bei einer Skalierung oder einem Formatwechsel gelten für die weiteren Metadaten die Übernahmeregeln der jeweiligen Variante. [CLI-Rezept für Copyright](cli.md#copyright-im-fotostapel)

### Eine Bildlieferung prüfen und reparieren

Öffne in der mittleren Spalte des Reiters **Bilder** den Abschnitt **Lieferprüfung**. Aktiviere vor dem ersten Export **Prüfliste beim Export speichern**. Die App legt im Zielordner die Datei `bildlieferung.json` an. Für eine spätere Prüfung dieselben Quellen und denselben Zielordner mit dem gewünschten Rezept wählen. **Lieferung prüfen** zeigt pro Datei den Zustand und die geplante Aktion. Erst **Dateien neu erzeugen** startet die angezeigte Reparatur. [Status, CLI und MCP](lieferpruefung.md)

[Lieferprüfung ansehen](screenshots/development/delivery-check-de.png)

### Nach dem Export

Vor „Export starten“ kannst du festlegen, was nach diesem Stapel passieren soll. Standardmäßig bleibt das Ergebnis im Fenster stehen. Die Auswahl findest du in der mittleren Spalte unter **Nach dem Export**.

- **Abschlusston.** Ein kurzer Ton meldet den erfolgreichen Export auch bei minimiertem Fenster.
- **Ausgabeordner öffnen.** Der Explorer öffnet den gemeinsamen Zielordner des Auftrags. Bei mehreren Größen liegen dort die einzelnen Variantenordner.
- **Eingabeliste leeren.** Die App entfernt die verarbeiteten Einträge aus der Auswahl. Der Bericht bleibt sichtbar und Rezept und Zielordner stehen für den nächsten Stapel bereit.
- **App beenden oder PC herunterfahren.** Für einen unbeaufsichtigten Auftrag kannst du eine dieser beiden Aktionen wählen. Zuerst speichert die App den Abschlussbericht und spielt einen gewählten Ton vollständig ab. „PC herunterfahren“ fordert anschließend das reguläre Herunterfahren von Windows an.

Die Auswahl gilt für einen Export. Für die Abschlussaktionen muss jede geplante Ausgabe erfolgreich geschrieben und geprüft sein. Bei einem Fehler, einem Abbruch oder einer übersprungenen Datei bleibt das Fenster mit Eingabeliste und Ergebnis geöffnet. Bei gewählter Abschlussaktion findest du den vollständigen JSON-Bericht im Unterordner `reports` des Sitzungsprotokolls.

### Sitzungsprotokoll

Öffne unten im Fenster **Protokoll**. Dort siehst du die Versionsnummer und den Pfad zur Datei der laufenden Sitzung. In der Kommandozeile zeigt `compression-tool --version` dieselbe Nummer an. Eine Endung wie `-dev.2` kennzeichnet einen Entwicklungsstand, `-rc.1` einen Veröffentlichungskandidaten. **Protokollordner öffnen** öffnet den zugehörigen Ordner im Explorer.

| Windows-Version | Speicherort der Sitzungsprotokolle |
| --- | --- |
| Installierte App | `%LOCALAPPDATA%\de.fxde84.compressiontool\logs` |
| Portable App | `Daten\Logs` neben `compression-desktop.exe` |

Bei jedem Start legt die App eine UTF-8-Datei mit dem Namen `desktop-*.jsonl` an. Darin stehen unter anderem Zeitpunkt (UTC), Auftragsnummer, Rezept, lokale Quell- und Zielpfade und Fehlermeldungen. Die Protokolle bleiben auf deinem Rechner und sind nach dem Schließen der App weiter lesbar.

So liest du das neueste Protokoll der **installierten App** während der Verarbeitung in PowerShell mit. Für die portable App trägst du in der ersten Zeile ihren Protokollordner ein.

```powershell
$ordner = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'de.fxde84.compressiontool\logs'
$sitzung = Get-ChildItem -LiteralPath $ordner -Filter 'desktop-*.jsonl' | Sort-Object Name -Descending | Select-Object -First 1
Get-Content -LiteralPath $sitzung.FullName -Encoding utf8 -Tail 20 -Wait
```

## Eine OBS-Aufnahme als MP4 oder WebM exportieren

1. Ziehe eine MP4- oder MKV-Aufnahme ins Fenster oder öffne sie im Reiter **Video** über **Aufnahmen hinzufügen**. Das funktioniert auch mit einer regulär beendeten OBS-Aufnahme im Hybrid-MP4-Format. Links siehst du Dauer, Auflösung, Bildrate und Originalgröße.
2. Wähle **MP4** für H.264-Video mit AAC-Ton oder **WebM** für VP9-Video mit Opus-Ton. Beide Formate behalten die Bildmaße bei und komprimieren verlustbehaftet. Bei MP4 kann ein Browser die Wiedergabe schon während des Ladens beginnen.
3. Wähle unter **Tonspur** genau die Spur, die im Export zu hören sein soll, z. B. „Spiel“ oder „Mikrofon“. Bei genau einer unterstützten Tonspur ist sie bereits ausgewählt. Eine stumme Aufnahme bleibt stumm.
4. Bei einer Größenbeschränkung trägst du das **Uploadlimit in MB** für die gesamte Zieldatei ein. Für 25 MB gibst du `25` ein, für 1,5 MB `1,5`. Ein MB entspricht 1.000.000 Byte. Ein leeres Feld verwendet das Standardprofil.
5. Prüfe den vorgeschlagenen Zielnamen mit der Endung `-web.mp4` oder `-web.webm`. Klicke auf **Export prüfen** und anschließend auf **MP4 exportieren** oder **WebM exportieren**. Rechts siehst du die tatsächliche Dateigröße und den Vergleich zum Original.

Ist der erste Export größer als das Limit, versucht die App weitere Kodierungen mit geringerer Datenrate. Passt keine davon, zeigt sie die kleinste gemessene Dateigröße an und speichert keine zu große Ausgabe.

**Unterstützte Aufnahmen.** Die Videoquelle muss H.264 in SDR mit 8 Bit, 4:2:0-Farbabtastung, gerader Breite und Höhe sowie konstanter Bildrate verwenden. Unterstützt werden progressive Aufnahmen. Für den Export mit Ton muss die gewählte Quellspur in AAC vorliegen. Windows-Setup und portables ZIP enthalten FFmpeg und FFprobe. [Details zu Formaten und Encodern](cli.md#eine-obs-aufnahme-als-mp4-oder-webm-exportieren) · [MCP-Werkzeuge](mcp.md#mp4-oder-webm-aus-einer-obs-aufnahme-erzeugen)

## Mehrere OBS-Aufnahmen auf einmal exportieren

1. Ziehe mehrere MP4- oder MKV-Aufnahmen ins Fenster oder füge sie im Reiter **Video** nacheinander hinzu. Wähle **MP4** oder **WebM** und den gemeinsamen Zielordner.
2. Soll dasselbe Limit für alle Dateien gelten, öffne unter **Für alle Aufnahmen** die Option **Gemeinsames Uploadlimit**, gib die Größe in MB ein und klicke auf **Für alle übernehmen**. Unter **Je Aufnahme** kannst du anschließend für jede Datei die gewünschte Tonspur wählen und ihr Limit einzeln ändern.
3. Klicke auf **Stapel prüfen**. Die Vorschau zeigt für jede Aufnahme den Zielnamen, beispielsweise `Stream-web.mp4`. Bereits vorhandene Zieldateien werden übersprungen. Planen zwei Aufnahmen denselben Zielnamen, meldet die Vorschau den Konflikt für beide.
4. Klicke auf **MP4 exportieren** oder **WebM exportieren**. Rechts siehst du Größenvergleich, Fehler oder verfehltes Limit bei der jeweiligen Aufnahme. Beim Abbrechen bleiben bereits fertig exportierte Dateien erhalten.

## Audiodateien umwandeln oder verkleinern

1. Klicke im Reiter **Audio** auf **Audiodateien hinzufügen** oder ziehe deine Dateien ins Fenster. Die App erkennt die Dateiendungen `.wav`, `.flac`, `.mp3`, `.m4a`, `.ogg` und `.opus`.
2. Wähle **FLAC** für eine verlustfrei komprimierte Kopie, z. B. einer 16- oder 24-Bit-PCM-Aufnahme aus einer WAV-Datei. Für kleinere Dateien wähle **MP3**, **M4A (AAC)** oder **Opus** und die gewünschte Bitrate. Bei gleicher Spieldauer braucht eine niedrigere Bitrate meist weniger Platz. **WAV** speichert unkomprimierten Ton für die Weiterbearbeitung und kann deutlich größer werden.
3. Wähle bei einer einzelnen Datei den Zielpfad und bei mehreren Dateien den Zielordner. Mit **Export prüfen** siehst du die geplanten Ausgaben. Klicke auf **Export starten**, um sie zu schreiben. Das Ergebnis zeigt Originalgröße, Ausgabegröße und die Differenz.

Beim Audioexport entfallen Tags, Kapitel und Cover. Vorhandene Zieldateien werden übersprungen. Die installierte und die portable App enthalten die benötigten Medienwerkzeuge. Für die Kommandozeile und ungepackte Entwicklungsbuilds müssen FFmpeg und FFprobe im Suchpfad stehen. [Unterstützte Quellen, Zielformate und Bitraten](cli.md#audiodateien-umwandeln) · [MCP-Werkzeuge](mcp.md#audiodateien-exportieren)

## Projektstand

Die CLI optimiert statische PNGs, bestehende JPEGs und verlustfrei kodierte WebP-Bilder in Originalgröße. Stapelaufträge können je Quelle Ausgaben als PNG, JPEG, WebP, einseitiges TIFF, AVIF, HEIC, JPEG XL und GIF in frei gewählten Größen kombinieren. Animierte GIFs behalten Bildfolge, Anzeigedauern und Wiederholung. Verlustfreie Kodierung ist der Standard. JPEG-Neukodierung und verlustbehaftete WebP-, AVIF-, HEIC- und GIF-Ausgaben erfordern eine ausdrückliche Qualitätswahl. [Roadmap](../ROADMAP.md) · [Technikwahl und Ordnerplan](technikempfehlung.md) · [Funktionskatalog](funktionskatalog.md)

Für die Anbindung an einen lokalen KI-Client steht das separate Programm `compression-mcp` bereit. Es plant und verarbeitet Bildaufträge mit demselben Kern wie die CLI. Die Anleitung führt durch einen Icon-Katalog-Test mit vier Mastern, 16 Ausgaben und einem gezielten 128er-Nachtrag. [MCP-Server einrichten und testen](mcp.md)

Der Marktvergleich dokumentiert einen früheren Entwicklungsstand. Er enthält unter anderem Messungen mit acht PNGs, Caesium und den von PNGGauntlet verwendeten Werkzeugen. [Marktvergleich und Messdaten](marktvergleich.md)

Bildstapel nutzen automatisch mehrere Prozessorkerne. Im Windows-Fenster lassen sich unter **Leistung und Arbeitsspeicher** die Threadzahl und das RAM-Budget begrenzen. Die Vorschau zeigt den geschätzten Speicherbedarf je Quelle und wie viele Bilder voraussichtlich gleichzeitig verarbeitet werden. Leere Felder verwenden die Automatik. [Einstellungen für CLI und Desktop](cli.md#parallelverarbeitung-und-ram-budget) · [Messung mit Icons und Fotos](leistung-stapel.md)

## Windows-App bauen und prüfen

Diese Schritte sind für die Entwicklung gedacht. Zum Bauen brauchst du Node.js 24 sowie die [Rust- und Codec-Werkzeuge](#cli-bauen-und-verwenden). Führe die Befehle im Projektordner aus. Alternativ kannst du das Entwicklerpaket `compression-desktop-Windows-x64` aus einem erfolgreichen Lauf von „Build und Abnahme“ entpacken und über `compression-desktop.exe` starten. Es verwendet das Windows-Benutzerprofil.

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
python tests/integration/portable_windows.py "target/portable-windows/FX-Compress-Convert-$(python tools/version.py --check)-Windows-x64-portabel.zip"
```

Für das Windows-Setup denselben Desktop-Build, dieselben Codec-Lizenzen und dasselbe FFmpeg-Archiv verwenden. Der Paketierer benötigt den Compiler `ISCC.exe` aus Inno Setup 6 (getestet mit 6.7.4). Liegt der Compiler bereits im Suchpfad, kann `--iscc` entfallen.
Beide Paketierer kopieren die MIT-Lizenz aus der Datei `LICENSE` im Projektordner direkt neben `compression-desktop.exe`. Die Integrationstests vergleichen diese Kopie nach dem Entpacken beziehungsweise nach der Installation bytegenau mit dem Original.

```powershell
python apps/desktop/package_installer.py --ffmpeg-archive "C:\Downloads\ffmpeg-n9.0.2-17-g2a571b6068-win64-lgpl-shared-9.0.zip" --iscc "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
python tests/integration/installer_windows.py "target/installer-windows/FX-Compress-Convert-$(python tools/version.py --check)-Windows-x64-Setup.exe"
```

Der Paketierer legt das Setup und seine SHA-256-Datei nebeneinander unter `target/installer-windows` ab. Der Integrationstest benötigt ein normales Windows-Testkonto mit WebView2 und den Abhängigkeiten des Fenstertests. Dort installiert er das Setup, startet die Anwendung über die Startmenü-Verknüpfung, prüft Medienexporte und deinstalliert die Anwendung wieder. Bei einer bestehenden Installation stoppt der Test vor dem ersten Eingriff. Mit `--reference-portable <Pfad-zum-ZIP>` vergleicht der Test außerdem die installierten Medienwerkzeuge und Lizenzdateien mit der portablen Ausgabe.

Der Windows-Abnahmetest startet die gebaute EXE mit einem eigenen WebView2-Testprofil. Er ergänzt ein Foto nach der ersten Vorschau um ein zweites aus einem anderen Ordner und vergleicht Zielpfade, Bildmaße, exportierte Bytes und dekodierte Pixel mit der CLI. Er prüft auch Mehrfachauswahl, Ordner, ZIP und Originalaktionen bei einem Teilfehler. Der CI-Test prüft Strg+V mit kopierten Dateipfaden in der Windows-Zwischenablage. Alle Bilder sind temporäre Testkopien. [Abnahmetest](../tests/integration/desktop_windows.py)

Für den lokalen Fenstertest brauchst du eine angemeldete Windows-Sitzung, die oben gebaute Oberfläche und die Kommandozeile. Baue bei Bedarf zuerst die CLI.

```powershell
cargo build --release --locked -p compression-tool
python -m pip install Pillow==13.0.0 playwright==1.58.0
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe
```

Mit `--recipes-only` prüft derselbe Aufruf die mitgelieferten und eigenen Bildrezepte, einschließlich Öffnen, Bearbeiten und Speichern eigener JSON-Dateien.

Mit `--metadata-only` prüft der Windows-Test gemeinsame Quellen, ZIP-Einträge, getrennte Entwürfe und den Kopie-Export für elf Dateiformate. Er benötigt FFmpeg und FFprobe.

Mit `--proof-only` prüft derselbe Aufruf den Stapel-Prüfbogen, mit `--conditions-only` die Rezeptbedingungen. `--psd-only` prüft PSD-Import und Bildvergleich. `--obs-video-only` prüft Einzel- und Stapelexport mit beiden Formaten, Tonspurwahl, Dateilimits und Größenvergleich. `--media-tabs-only` prüft mit FFmpeg und FFprobe, dass der Wechsel zwischen Bilder, Video und Audio alle drei vorbereiteten Aufträge ausführbar hält.

`--workspace-only` prüft die drei Spalten in einem normalen, kleinen und maximierten Windows-Fenster. Mit `--screenshot arbeitsflaeche.png` speichert der Test die Ansicht für Video sowie je eine Aufnahme der Reiter Bilder, Audio und Metadaten.

`--preview-loading-only` prüft die Ladeanzeige bei laufender Vorschau, Abschluss, Fehler und Abbruch sowie mit reduzierter Bewegung.

`--appearance-only` prüft die gespeicherte Darstellungswahl, simulierte Systemwechsel im laufenden Fenster, beide Monogramme, die Farben aller vier Reiter und die aktive Datei in der Metadatenansicht, die Kontexthilfe und den Dialog für die Bildvorschau. Mit `--screenshot dunkelmodus.png` speichert der Test die Ansicht mit einer vorbereiteten Bildvorschau.

`--language-only` prüft den Wechsel zwischen Deutsch und Englisch, den Rezeptdialog, Bildvorschau, Prüfbogen und Lieferprüfung sowie je einen Bild-, Audio- und Videoexport auf Englisch.

Auf einem separaten Testdesktop aktiviert `--test-clipboard` zusätzlich den Strg+V-Test. Er legt eine Dateiliste und anschließend einen Textpfad in die Windows-Zwischenablage.

Mit `--test-sound` spielt der Fenstertest den Abschlusston über die Windows-Audioausgabe ab und prüft, dass sich die Test-App anschließend beendet. Die Anforderung zum Herunterfahren wird im Rust-Test von einer Testfunktion aufgezeichnet. [Fenstertest](../tests/integration/desktop_windows.py) · [Native Abschlussaktionen und Tests](../apps/desktop/src-tauri/src/completion.rs)

## CLI bauen und verwenden

Für einen kompletten Ordner oder ein ZIP genügt ein gespeichertes Rezept. Das Beispiel erzeugt in einem Lauf vier PNG-Größen. Aus `Audio/mute.png` und `Video/mute.png` entstehen je Größe zwei Dateien mit ihren ursprünglichen Namen. Die Vorschau zeigt die Zielpfade und Maße. [Mehrgrößen-Rezept](../examples/mehrgroessen.json) · [Rezepte verwenden](cli.md#mehrgrößen-rezepte-für-ordner-und-zip)

Fotostapel lassen sich nach Bildtitel und Aufnahmedatum aus den Metadaten benennen. Das Beispiel erzeugt Namen wie `Sommerreise_2024-02-29_Steg.jpg`. Bei leerem Titel kannst du den ursprünglichen Namen, einen festen Text oder eine laufende Nummer wählen. [Fotorezept](../examples/fotonamen.json)

Für gemischte Hoch- und Querformate kannst du pro Ausgabe die kurze oder die lange Kante festlegen. Das Beispiel begrenzt die jeweils gewählte Seite auf höchstens 1200 Pixel und erzeugt beide Varianten in einem Durchlauf. [Kantenrezept](../examples/fotokanten.json)

Der Build benötigt stabiles Rust, Python ab 3.11 für die Versionsberechnung, CMake, einen C/C++-Compiler, NASM und Perl im Suchpfad. Unter Windows werden die MSVC Build Tools mit den Komponenten C++ Clang-Compiler und ClangCL-Toolset sowie das Windows SDK verwendet. Unter Ubuntu können NASM und Perl über die Paketverwaltung installiert werden. Die Bildcodecs einschließlich libavif, libaom und libjxl werden beim Bauen in das Programm eingebunden. Für nummerierte Builds brauchst du die vollständige Git-Historie. Bei einem Quellarchiv oder einer gekürzten Historie kennzeichnet `-dev.0+local` den lokalen Build. Mit `FX_PYTHON` kannst du bei Bedarf den Pfad zum Python-Interpreter festlegen.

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

Für die Python-Abhängigkeit der Kurzprüfung genügt `python -m pip install Pillow==13.0.0` in einer virtuellen Umgebung. Für Integrationstests die zur Änderung passenden Fälle aus der folgenden Liste wählen. Sie rufen die lokal gebaute CLI auf. Die erste Zeile installiert die Testabhängigkeiten. Unter Linux den Programmpfad ohne `.exe` angeben.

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

Öffne auf GitHub **Actions → Build und Abnahme → Run workflow**. Wähle den gewünschten Branch und bestätige den Start. Der Lauf baut und testet die Programme für Windows und Ubuntu, prüft die Windows-Oberfläche und stellt die Pakete zum Herunterladen bereit. Vor einem Push oder Pull Request kannst du die Kurztests lokal ausführen. [Manuellen Build öffnen](https://github.com/fxde84/FX-Compress-and-Convert/actions/workflows/build-manuell.yml)
