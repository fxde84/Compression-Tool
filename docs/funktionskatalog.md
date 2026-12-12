# Funktionskatalog

[English](en/technical-notes.md#feature-catalog) · **Deutsch**

Dieser Katalog beschreibt die Funktionen und Referenztests für den Entwicklungsstand von FX Compress & Convert. Die veröffentlichten Funktionen findest du in den [Versionshinweisen](https://github.com/fxde84/FX-Compress-and-Convert/releases). Die Tabellen zur ursprünglichen Planung sind als solche gekennzeichnet. Die Schritt-für-Schritt-Anleitungen stehen im [Windows-Handbuch](handbuch.md).

## Medienübergreifende Metadatenbearbeitung

Der Windows-Reiter [Metadaten](handbuch.md#metadaten-bearbeiten) verbindet die vorhandenen Quelllisten der Bereiche Bilder, Video und Audio. Der Einstieg aus einer Rezeptspalte wählt den Herkunftsfilter. Änderungen und Zielpfad gehören zur einzelnen Quelle einschließlich ZIP-Eintrag. Der Kopie-Export arbeitet unabhängig von Konvertierungsrezepten und überprüft die geänderten Felder vor der Veröffentlichung. [Windows-Test mit elf Formaten](../tests/integration/desktop_metadata.py)

## Audioexport

Die Windows-App, die Kommandozeile (CLI) und der lokale MCP-Server erzeugen FLAC, WAV, MP3, M4A (AAC) und Opus. In der Windows-App lassen sich mehrere Dateien gemeinsam exportieren.

Der Integrationstest verwendet eine Stereo-WAV-Datei mit 24 Bit und einem eigenen Testton pro Kanal. Bei FLAC vergleicht er die dekodierten Abtastwerte mit dem Original. Bei verlustbehafteter Kodierung prüft er beide Kanäle, bei MP3 zusätzlich die Dateigrößen bei verschiedenen Bitraten. Weitere Fälle decken WAV aus MP3, vorhandene Ausgaben, geänderte Quellen, die Ordnerfreigaben des MCP-Servers und den Abbruch ab. [Bedienung](handbuch.md#audiodateien-umwandeln-oder-verkleinern) · [Audio-Integrationstest](../tests/integration/audio_cli.py)

## OBS-Aufnahmen für das Web

Unterstützte OBS-Aufnahmen aus MP4 oder MKV (H.264, SDR) lassen sich einzeln oder im Stapel exportieren. MP4 verwendet H.264 und AAC mit Faststart für die frühe Wiedergabe im Browser. WebM verwendet VP9 und Opus. Hat eine Aufnahme mehrere Tonspuren, wähle vor dem Export die gewünschte AAC-Spur. Name und Spurnummer helfen bei der Zuordnung.

Ein optionales Uploadlimit gilt für die gesamte Datei, einschließlich Bild, Ton und Container. Erst wenn die geprüfte Ausgabe ins Limit passt, erscheint sie im Zielordner. Der Bericht nennt die tatsächliche Dateigröße oder bei verfehltem Limit die kleinste getestete Größe. Diese Regeln gelten in App, CLI und MCP. [Bedienung und Voraussetzungen](handbuch.md#eine-obs-aufnahme-als-mp4-oder-webm-exportieren)

Ein Videostapel verwendet einen gemeinsamen Zielordner und ein Ausgabeformat. Tonspur, optionales Uploadlimit und Größenvergleich gelten für jede Aufnahme einzeln. Bei belegtem Ziel, defekter Quelle oder überschrittenem Limit arbeitet der Stapel die übrigen Aufnahmen weiter ab. [Stapel im Desktop bedienen](handbuch.md#mehrere-obs-aufnahmen-auf-einmal-exportieren)

Die lokale Referenz ist eine von OBS Studio 33.0.3 finalisierte Hybrid-MP4 mit zwei unterscheidbaren Sinustönen. Die Abnahme prüft beide Spurwahlen bei MP4 und WebM anhand des dekodierten Tons, die Ausgabe eines stummen MKV, Zielkonflikte, geänderte Quellen und die Planung eines Clips über 128 MiB. Der Windows-Fenstertest prüft Dateiauswahl, Drag-and-drop und den angezeigten Bytevergleich. [Referenzaufnahme](../tests/fixtures/README.md#obs-hybrid-mp4) · [CLI und MCP](../tests/integration/video_cli.py) · [Windows-Fenster](../tests/integration/desktop_obs_video.py)

## Bildverarbeitung

Die drei Vergleichsprogramme dienten am 27. November 2026 als Vorbilder für den ursprünglichen Funktionsplan. Die Spalte „Abnahme“ nennt die Kriterien aus diesem Plan. Die folgenden Abschnitte dokumentieren, welche Formate und Abläufe umgesetzt und geprüft sind. [Roadmap](../ROADMAP.md) · [Erster Codec-Versuch](technikempfehlung.md#erster-versuch)

| Vorbild | Ursprünglicher Funktionsplan | Abnahme |
| --- | --- | --- |
| Caesium · Komprimieren und Konvertieren | Originalgröße und verlustfreie Optimierung als Standard. Opt-in für Qualität und Ziel-Dateigröße. Vorschau und Ergebnis je Ausgabe. | Einen 4000 × 4000-PNG-Export optimieren, Originalmaße und Kanäle vergleichen. Bei unerreichbarem Byte-Ziel das beste erreichte Ergebnis melden. Abmessungen nur bei erlaubter Änderung anpassen. |
| PNGGauntlet · vertiefte PNG-Optimierung | Schnelle und gründliche PNG-Komprimierung sowie die Suche nach der kleinsten geprüften Datei. Bei der Suche bleiben Pixelmaße, Farbwerte und Transparenz der jeweiligen Ausgabe erhalten. RGBA-Master können den Farbtyp fest vorgeben. | Grenzfälle mit 256 und 257 RGBA-Werten, unsichtbare Farben, 16 Bit, Metadaten, mehrere Zielgrößen und unveränderte Originalkopien prüfen. [CLI-Vertrag](cli.md#kleinste-pixelgleiche-png) · [Abnahmetest](../tests/integration/png_pixel_exact_cli.py) |
| XnConvert · Stapel und Rezepte | Reihenfolge, mehrere Ausgaben, freie Maße, Namensmuster, Unterordner, Metadaten und Ausnahmen je Quelle. | Einen rechteckigen Fotoordner mit mehreren Zielgrößen und Formaten aus den jeweiligen Originalen ausgeben. In einem gemischten Auftrag Überschreibungen je Quelle, Konflikte und Teilfehler prüfen. |
| XnConvert · Ausbau der Aktionen | Weitere Transformationen wie Drehen, Spiegeln und freies Zuschneiden, außerdem Farbkorrekturen, Filter und Wasserzeichen. | Pro Aktion Ein- und Ausgabe, Reihenfolge und Wechselwirkung mit Transparenz anhand von Referenzen belegen. |

[Caesium](https://saerasoft.com/caesium/) · [PNGGauntlet](https://pnggauntlet.com/) · [XnConvert](https://www.xnview.com/en/xnconvert/)

Der Rezepteditor unterstützt je Ausgabevariante Drehungen um 90°, 180° oder 270°. Bilder lassen sich vor oder nach der Drehung auf ein frei angegebenes Pixelrechteck zuschneiden. Rezepteditor, Vorschau, CLI und MCP führen beide Schritte in der gewählten Reihenfolge vor der Skalierung aus. [Bedienung](handbuch.md#fotos-drehen-und-zuschneiden) · [Abnahmetest](../tests/integration/photo_edit.py)

## Unterstützte Bildformate

Die CLI optimiert PNG, JPEG und verlustfrei kodiertes WebP in Originalgröße. JSON-Aufträge können mehrere explizit angegebene Quellen mit frei gewählten Zielgrößen, Formaten und Presets kombinieren. Der Integrationstest prüft einen Ordner mit Hoch- und Querformat, gemischte Formate und Einstellungen, Transparenz, Kollisionen und Teilfehler. Die Metadaten- und Farbtiefenunterstützung für Größenänderungen ist im CLI-Vertrag aufgeführt. [CLI-Funktionsumfang und Prüfverfahren](cli.md)

| Format | Lesen und Schreiben | Grenzen und Qualität |
| --- | --- | --- |
| PNG | Statische PNGs lesen und verlustfrei schreiben. In Originalgröße stehen mehrere Kompressionsstufen zur Wahl. | Farbtyp, Farbtiefe bis 16 Bit, ICC-Profil und Transparenz werden je nach gewähltem Modus geprüft. Die Planung meldet animierte PNGs (APNG) als ungeeignet. |
| JPEG | Vorhandene DCT-JPEGs ohne neue Quantisierung optimieren. Neue JPEGs nach expliziter Wahl verlustbehaftet schreiben. | ICC und Orientierung berücksichtigen. JPEG besitzt keinen Alphakanal. Bei gefordertem Alpha bereits in der Planung ablehnen. |
| WebP | Statische WebP-Bilder lesen. Exakte verlustfreie RGBA8-Ausgabe und bewusst gewählte verlustbehaftete Ausgabe anbieten. | Unsichtbare RGB-Werte, ICC, EXIF und XMP nach gewähltem Profil prüfen. Bei gefordertem Erhalt von 16 Bit oder mehreren Frames ungeeignete Ausgaben ablehnen. |

### Abnahme für transparente PNGs

Bei den PNG-Presets `fast` und `thorough` in Originalgröße bleiben alle Farb- und Alphawerte exakt erhalten, auch die schwächste Deckkraft an einer Kante und die Farbe vollständig transparenter Pixel. Ein indiziertes PNG behält seine Palette mit Transparenz, ein RGBA-PNG seinen Farbtyp. Die Ausgabe muss kleiner oder bytegleich mit der Eingabe sein. Das gilt auch bei einem zweiten Durchlauf. Der CLI-Test prüft beide Darstellungen desselben 256er-Motivs mit weicher Kante in beiden Optimierungsstufen. Bei `adaptive` und `smallest_pixel_exact` ist zusätzlich eine exakte Palette zulässig, wenn sie alle Farb- und Alphawerte erhält. [PNG-Integrationstest](../tests/integration/png_cli.py)

Beim Verkleinern berechnet der Kern jede frei gewählte Zielgröße direkt aus der Quelle. Die geglättete Skalierung gewichtet Farben mit der Deckkraft und filtert in linearem Licht. Der PNG-Encoder sichert die neu berechneten Pixel verlustfrei. Ein Testauftrag erzeugt aus einem 512er-Motiv mit weicher Rundung und einem dünnen Strich die Beispielgrößen 256, 128 und 64. Für jede Größe prüft er die Deckkraft gegen eine unabhängig direkt aus dem Master skalierte Maske. Unsichtbares Magenta darf die blaue Motivkante nirgends verfärben. Indizierte und RGBA-Quellen mit identischen Bildwerten müssen pixelgleiche Ausgaben liefern. [Skalierungstest](../tests/integration/resize_cli.py)

Der Windows-Rezepteditor, die CLI und MCP unterstützen `lanczos3` je Ausgabegröße. Die Abnahme verwendet einen 512er-Master aus Ordner und ZIP mit Lanczos für 64 Pixel und bilinearer Glättung für 128 und 256 Pixel. Sie vergleicht Filterwahl in der Vorschau, Zielpfade, PNG-Bytes und dekodierte RGBA-Werte. [Unabhängige Filterreferenz](../tests/integration/lanczos_cli.py) · [Vollvergleich mit 1.296 freigegebenen 64ern](rgba-stapel.md#lanczos3-in-der-app)

Für den späteren Rückimport mit freigegebener Referenz soll die Prüfung neu sichtbare Pixel, verschwundene Pixel und geänderte Teiltransparenz gegen die passende Größe und Designrevision melden. Eine Prüfung allein darf keine Kante verändern. Erfordert der Auftrag eine Maskenkorrektur oder ausdrücklich RGBA, soll der Bericht die Änderung sowie Farbtyp und Bytes vor und nach dem Export ausweisen.

### Weitere Bildformate und Prüfkriterien

Die Tabelle fasst die ursprünglichen Ziele und Tests für fünf weitere Formate zusammen. Die Bildgrößen, Farbtiefen und Metadaten der umgesetzten Verfahren stehen unter der Tabelle. Für Animationen werden zusätzlich die Reihenfolge der Einzelbilder, ihre Dauer und die Wiederholung geprüft.

| Reihenfolge | Geplanter Umfang | Reproduzierbare Abnahme |
| --- | --- | --- |
| 1. TIFF | Einseitige TIFFs für Scans und Fotobearbeitung verlustfrei schreiben und lesen. Mit 8 und 16 Bit pro Kanal beginnen. | Einen 16-Bit-Verlauf mit ICC-Profil und abgestuftem Alpha als TIFF ausgeben, unabhängig dekodieren und mit den ursprünglichen Kanalwerten vergleichen. Einen mehrseitigen Scan als solchen erkennen und die Einschränkung in der Planung melden, bis alle Seiten unterstützt werden. |
| 2. AVIF | Statische Webbilder ausgeben. Verlustfreie Kodierung und eine ausdrücklich gewählte Qualitätsstufe für kleinere Galeriebilder getrennt anbieten. | Ein Foto und ein transparentes Farbmuster exportieren. Bei verlustfreier Ausgabe alle dekodierten Farb- und Alphawerte exakt vergleichen. Beim Qualitätsmodus Dateigröße und Farbabweichung gegenüber der Referenz erfassen. |
| 3. HEIC/HEIF | Zuerst HEIC-Fotos vom iPhone als Quelle für JPEG- und AVIF-Ausgaben einlesen. Anschließend HEIC als eigenes Ausgabeformat ergänzen. | Ein orientiertes HEIC-Referenzfoto mit Farbkennzeichnung und Aufnahmedatum konvertieren. Ausrichtung, Farbdarstellung und gewählte Metadaten prüfen. Für den späteren Export die erzeugte HEIC-Datei mit einem zweiten Decoder öffnen. |
| 4. JPEG XL | Fotos als JPEG XL ausgeben. Für bestehende JPEG-Archive zusätzlich die reversible Umwandlung in Originalgröße vorsehen. | Bei einem verlustfrei kodierten Referenzbild die dekodierten Pixel vergleichen. Beim Archivmodus ein geeignetes JPEG samt Metadaten rekonstruieren und die vollständige Datei bytegenau mit der Quelle vergleichen. |
| 5. GIF | Statische und animierte GIFs ausgeben. Für Animationen Bildfolge, Einzelbilddauer und Wiederholung durch die Verarbeitung führen. | Eine kurze Referenzanimation mit Transparenz, Teilbildern und unterschiedlichen Standzeiten skalieren. Alle zusammengesetzten Einzelbilder, ihre Dauer und die Schleifeneinstellung unabhängig auslesen und mit den Sollwerten vergleichen. |

Version 0.1.0 liest und schreibt unterstützte TIFF-, HEIC/HEIF-, JPEG-XL- und GIF-Dateien. AVIF steht als Ausgabeformat zur Verfügung. Beim PSD-Import dient das gespeicherte Gesamtbild als Quelle. Farbtiefe, Transparenz, Metadaten und Animation haben je nach Format eigene Grenzen. [Formatübersicht der CLI](cli.md#formate-bei-größenänderungen)

**Photoshop-Gesamtbild.** Desktop, CLI und MCP lesen RGB8-PSD v1 mit RAW- oder RLE-Gesamtbild. Die lokale Abnahme vergleicht verlustfreie WebP-Ausgaben mit unabhängig gezeichneten Referenzen auf hellem und dunklem Grund sowie mit gespeicherten Photoshop-Dokumenten. Sie prüft außerdem separate Auswahlkanäle, ICC-Profile, Größenvarianten und Dateien ohne verwendbares Gesamtbild. [Formatgrenzen](cli.md#photoshop-dateien-als-webp) · [PSD-Abnahme](../tests/integration/psd_cli.py)

**TIFF im Bildkern und in der CLI.** Einseitige Graustufen- und RGB-Dateien lassen sich mit 8 und 16 Bit pro Kanal lesen, skalieren und mit Deflate schreiben. Der Referenztest verwendet acht Varianten eines gedrehten, rechteckigen Bildes. Er prüft mit unabhängigen Decodern die PNG- und TIFF-Ausgaben einschließlich ICC-Profil, niedriger Bits und Farbwerten unter transparenten Pixeln. Ein zweiseitiger Scan prüft die Meldung vor dem Schreiben. [TIFF-Test und Referenzbilder](../tests/integration/tiff_cli.py) · [Formate und Grenzen der CLI](cli.md#formate-bei-größenänderungen)

**AVIF-Vorversuch und Umsetzung.** Ein 16 × 16 großes RGBA-Muster enthält 256 bekannte Farbwerte, vier Alphastufen und das ICC-Referenzprofil. Im Pillow-Vorversuch bei Qualität 100 änderte sich bei 200 Pixeln mindestens ein Farbkanal. Der verlustfreie CLI-Export verwendet stattdessen für RGB die Identitätsmatrix und erhält alle 256 Pixel einschließlich der Farben unter Alpha null. Die Prüfung mit einem zweiten Decoder umfasst auch reine Graustufen, Graustufen mit Alpha und ein vollständig deckendes Bild mit eigenem Alphakanal. [Vorversuch](../tests/codec/probe_avif.py) · [Abnahmetest der CLI](../tests/integration/avif_cli.py)

Beim 192 × 192 Pixel großen Referenzfoto ergab der lokale Lauf mit dem schnellen Preset 72.149 Byte für die pixelgenaue Ausgabe. Bei Qualität 85 waren es 11.365 Byte mit einer mittleren absoluten Abweichung von 2,317 je RGB-Kanal auf einer Skala von 0 bis 255. Bei Qualität 35 waren es 2.722 Byte und 7,609. Die Werte beziehen sich auf dieses Foto. [Fotoreferenz und Herkunft](../tests/fixtures/README.md)

**HEIC-Eingabe.** Der Bildkern liest HEVC-kodierte 8-Bit-SDR-Einzelbilder. Ein zweiter Decoder liefert Vergleichspixel für das gekachelte Referenzfoto, alle acht sichtbaren Ausrichtungen und den Alphakanal. Zusätzliche Prüfungen decken Display P3, ICC-Profile, Aufnahmezeit und XMP ab. [Abnahmetest](../tests/integration/heic_cli.py)

**JPEG XL.** Die CLI exportiert Einzelbilder mit 8 und 16 Bit pro Kanal und prüft Farben, Alpha und Metadaten vor dem Schreiben. Der Archivmodus rekonstruiert geeignete JPEGs einschließlich EXIF, XMP, ICC-Profil und Kommentaren bytegenau. Die Abnahme umfasst acht Pixelvarianten, einen skalierten Fotoexport sowie sequenzielle und progressive JPEGs aus zwei Encodern. Ein zweiter Decoder vergleicht auch ICC-Profile mit langen Nullbytefolgen mit dem Original, unter anderem bei einer skalierten 16-Bit-RGBA-Ausgabe und einem reversiblen JPEG-Archiv. [Referenztest](../tests/integration/jxl_cli.py) · [CLI-Beispiele](cli.md#jpeg-xl-und-jpeg-archive)

**GIF.** Einzelbilder und Animationen lassen sich lesen, skalieren und als GIF speichern. Eine Referenz mit fünf Einzelbildern prüft wechselnde Paletten, transparente Überlagerungen, das Wiederherstellen des vorherigen Bilds und das Freigeben eines Teilbereichs. Pillow vergleicht alle sichtbaren Pixel, die fünf Standzeiten und drei Schleifeneinstellungen mit den Sollwerten. Ein weiteres Beispiel enthält 257 sichtbare Farben aus zwei Paletten. [Referenztest](../tests/integration/gif_cli.py) · [GIF in der CLI](cli.md#statische-und-animierte-gifs)

**HEIC-Ausgabe.** Die CLI schreibt Einzelbilder in Originalgröße und im Mehrgrößenauftrag. Der Standard erhält sämtliche 8-Bit-Kanalwerte. Im Qualitätsmodus bleiben alle Alphawerte exakt. Der Referenzlauf prüft ICC-Profile, große XMP-Pakete, EXIF-Ausrichtung und Kachelgrenzen. Beim Foto vom iPhone 11 Pro Max liest libheif aus dem neuen HEIC dieselben Pixel wie aus der PNG-Referenzausgabe des Bildkerns. [HEIC-Exporttest](../tests/integration/heic_export_cli.py) · [Kameraoriginale](../tests/fixtures/README.md)

## Gemeinsame Bedien- und Abnahmeregeln

- Größenmodi umfassen Original, Prozent, Breite, Höhe, kurze und lange Kante, genaue Maße und Begrenzungsbox. Boxen unterstützen Einpassen, Auffüllen, Zuschneiden und bewusstes Strecken. Standardmäßig bleiben die Proportionen erhalten. Hochskalieren ist wählbar.
- Der Auftragsplan zeigt Zielpfade, Kollisionen und ungeeignete Formatkombinationen vor dem Schreiben. Bestehende Ziele standardmäßig überspringen. Nur validierte temporäre Dateien als Ergebnis übernehmen.
- Größenänderung, Formatwechsel und Kompression im Bericht getrennt ausweisen. Einzelfehler, Abbruch und Wiederholung anhand eines Stapels prüfen. Erfolgreiche Ausgaben bei Teilfehlern behalten.
- Desktop, CLI und MCP verwenden denselben Rezeptplaner. Das optionale Icon-Katalog-Profil erzeugt vier Größen je Master. Die MCP-Abnahme vergleicht 16 Ausgaben mit der CLI und prüft einen einzelnen 128er-Nachtrag bei unverändertem übrigen Testbestand. [MCP-Vertrag und Testanleitung](mcp.md) · [Katalogtest](../tests/integration/icon_mcp.py)

### Windows-Oberfläche für den Stapel-Export

Die Auftragsliste unterstützt die Abwahl einzelner Quellen und einen Dateiformatfilter. Für den Export zählen die Häkchen im aktuellen Filter. Der Quellpfad bzw. der vollständige ZIP-Eintragsname unterscheidet gleichnamige Bilder. Änderungen an der Auswahl erfordern eine neue Vorschau. Die CLI kann dieselbe Auswahl für Ordner und ZIP übernehmen. [CLI-Aufrufe](cli.md#mehrgrößen-rezepte-für-ordner-und-zip)

Die Tauri-Oberfläche nimmt einzelne Bilder, einen Ordner oder ein ZIP per Drag-and-drop und Dateiauswahl an. Im Explorer kopierte Bilder lassen sich mit Strg+V zum selben Auftrag hinzufügen. Weitere Bilder ergänzen die Auswahl in der Reihenfolge des Hinzufügens. Nach jeder Ergänzung ist eine neue Vorschau erforderlich. Mitgelieferte und eigene JSON-Rezepte nutzen für Vorschau und Export den CLI-Bildkern. Der native Teil hält den geprüften Plan bis zum Start fest. Bei einem Teilfehler nennt der Bericht die betroffenen Dateien und den Ausgang der Originalaktion.

Das lokale Sitzungsprotokoll ist bereits während der Vorschau lesbar. Jede blockierte Variante erhält einen Eintrag mit Quelle, Ziel und Ursache. Beim Export werden die einzelnen Ausgaben, Originalaktionen und das Gesamtergebnis mit derselben Auftragsnummer protokolliert. Die Windows-Abnahme liest die Datei bei geöffnetem Fenster, nach einer blockierten Vier-Breiten-Vorschau, nach einem Teilfehler und nach dem Beenden der App.

Die Abnahme verwendet gleichnamige Hoch- und Querformatbilder in zwei Unterordnern. Sie prüft das Anhängen nach der ersten Vorschau, die Mehrfachauswahl, Ordner und ZIPs sowie Zielkollisionen, die Bindung an die Vorschau und den Fall einer nachträglich geänderten Quelle. [Bedienung und Build](handbuch.md#windows-oberfläche-starten) · [Windows-Test](../tests/integration/desktop_windows.py)

Im Reiter **Bilder** unter **Quelldateien** öffnet **Dateien oder ZIP öffnen** mehrere Bilddateien oder ein einzelnes ZIP-Archiv. **Ordner wählen** übernimmt einen Fotoordner. Die Liste lässt sich schon vor der Vorschau nach Dateiname, Quellpfad und Eingangsgröße auf- und absteigend sortieren. Bei Bildern im ZIP zeigt die Liste die Größe der Bilddatei sowie den Archivpfad und den vollständigen Namen im Archiv. Die Sortierung ändert nur die Ansicht. Rezeptnummern und Zielpfade folgen weiter der Reihenfolge des Auftrags.

#### Bedingungen pro Rezeptvariante

Für jede Variante lassen sich Quellformate, tatsächliche Transparenz und Mindestmaße kombinieren. Die Vorschau nennt das betroffene Bild, die Variante und den Grund, falls eine Bedingung nicht erfüllt ist. Sie zählt ausgelassene Varianten getrennt von den geplanten Ausgaben. Die Abnahme verwendet einen Foto- und Grafikordner und dasselbe Material als ZIP. Sie vergleicht Plan und Ausgabebytes zwischen Windows-App, CLI und MCP, einschließlich vollständig entfallener Aufträge. [Bedienung und Rezept](cli.md#bedingungen-pro-rezeptvariante) · [Integrationstest](../tests/integration/variant_conditions.py)

#### Visueller Bildvergleich

Öffne in der Exportvorschau für ein Bild und eine Variante die **Bildvorschau**. Die App liest die beim Planen geprüfte Quelle und verwendet den Exportencoder samt Metadaten, Qualitätswahl und Größenregeln. Sie zeigt die gemessenen Dateigrößen von Original und Variante und ihre Differenz. Ein unerreichbares Byte-Limit wird mit der kleinsten getesteten Größe ausgewiesen. Änderungen am Rezept erfordern eine neue Vorschau. Die Probe arbeitet im Speicher, auch bei einer vorgesehenen Originalaktion.

Bei einer verlustfreien PNG-Optimierung in Originalgröße ab acht Megapixeln ohne Metadatenänderung genügt eine Dekodierung für beide Ansichten. Wenn Anzeige und Encoder gemeinsam ins RAM-Budget passen, beginnt die Sichtprüfung schon während der Größenmessung. Beim erneuten Öffnen derselben Variante im aktuellen Plan prüft die App Quelle und Ziel. Passen beide noch zum Plan, kann sie die letzte vollständige Größenmessung verwenden. Bei einer großen statischen PNG-, JPEG- oder WebP-Quelle mit geänderten Maßen oder geändertem Format lädt links das Original. Rechts erscheint die separat kodierte Variante mit ihrer eigenen Dateigröße.

Nach einem Export lassen sich die Originaldatei bzw. der ursprüngliche ZIP-Eintrag und die gewählte Ausgabe nebeneinander auf weißem, schwarzem oder kariertem Hintergrund ansehen. Beide Ansichten verwenden denselben Zoom. Der Maßstab 1:1 berücksichtigt die Skalierung des Bildschirms. Die Ansicht zeigt die Namen und die tatsächlich dargestellten Maße beider Bilder.

Der Vergleich unterstützt statische PNG-, JPEG- und WebP-Bilder sowie ein PSD-Gesamtbild und seinen unterstützten WebP-Export. Die App liest die Dateien bei Bedarf und gleicht ihre SHA-256-Prüfsummen mit dem Export ab. Für ein beim Export ersetztes, gelöschtes oder in den Papierkorb verschobenes Original steht die Ursache an der Ausgabe. Komprimierte Bilddateien sind auf je 128 MiB begrenzt. Bei großen PNGs berücksichtigt der Vergleich das RAM-Budget für die Bildanzeige. Für die anderen Formate gilt zusätzlich die Anzeigegrenze von 128 MiB je dekodiertem Bild. Die Windows-Ansicht zeichnet die Bilder auf einer sRGB-Zeichenfläche mit 8 Bit je Kanal. Der Exportbericht beschreibt die tatsächlich gespeicherte Bittiefe.

Der Fenstertest vergleicht die angezeigten Pixel mit dem Original und einer separaten CLI-Ausgabe. Er prüft Teiltransparenz auf Weiß und Schwarz, den Schachbretthintergrund, Zoom, Tastaturbedienung sowie geänderte und fehlende Dateien. Gleichnamige Bilder in verschiedenen Ordnern eines ZIPs müssen der richtigen Ergebniszeile zugeordnet bleiben. [Windows-Abnahme](../tests/integration/desktop_comparison.py)

#### Prüfbogen für ganze Stapel

Der Prüfbogen zeigt die tatsächlichen Exporte in Originalgröße auf hellem oder dunklem Grund. Die Reihenfolge folgt den Quellen und ihren Rezeptvarianten. Ganze Seiten, einzelne Varianten sowie bewusst ausgelassene und fehlende Ausgaben lassen sich sichten. Die Originale dürfen für die Kontrolle der exportierten Bilder inzwischen verschoben oder entfernt worden sein.

Die Windows-Abnahme verarbeitet sieben Bilder mit zwei Rezeptvarianten als Ordner und ZIP. In beiden Fällen vergleicht sie elf Exportbilder mit der CLI und prüft die drei begründeten Auslassungen. Sie kontrolliert den Maßstab auf hellem und dunklem Grund und entfernt, verändert und restauriert gezielt einzelne Zieldateien. Eine zweite Serie vergleicht die angezeigten Pixel von TIFF, JPEG XL, WebP, GIF, AVIF und HEIC mit einer gemeinsamen Referenz. [Bedienung](handbuch.md#einen-ganzen-stapel-im-prüfbogen-ansehen) · [Fenstertest](../tests/integration/desktop_proof.py)

#### Dateigrößen im Exportergebnis

Der Bericht zeigt je geschriebener Ausgabe und für den Auftrag die Größe vorher und nachher sowie die Differenz in Byte und Prozent. Bei Skalierung und Formatwechsel steht die ausgeführte Änderung bei der Variante. Für die Stapelsumme zählt jedes Original mit mindestens einer geschriebenen Ausgabe einmal. Bei ZIPs zählt jedes verwendete Bild mit seiner entpackten Dateigröße. Für die Größe nach dem Export werden alle geschriebenen Varianten addiert. Übersprungene, fehlgeschlagene und abgebrochene Ausgaben behalten ihren Status.

Die Abnahme verwendet echte PNGs mit je 1.000 Byte. Eine Ausgabe von 750 Byte ergibt 250 Byte bzw. 25 % Ersparnis. Zwei Varianten zu je 600 Byte ergeben insgesamt 200 Byte bzw. 20 % Zuwachs. Der Test vergleicht die Anzeigen mit den geschriebenen Dateien und dem CLI-Bericht. [Windows-Fenstertest](../tests/integration/desktop_windows.py) · [CLI-Abnahme](../tests/integration/output_options_cli.py)

### Copyright für Fotostapel

Im Rezepteditor lässt sich ein Copyright-Vermerk für einzelne Fotos, einen Ordner oder ein ZIP festlegen. Dazu unter **Weitere Rezeptoptionen** die Einstellung **Copyright-Vermerk bearbeiten** aktivieren. Bei einem reinen Metadatenexport bleiben Bilddaten, individuelle Bildtitel und Aufnahmezeiten erhalten. Die CLI unterstützt dieselbe Einstellung im JSON-Rezept.

Standardmäßig ergänzt der Export nur fehlende Vermerke. Wer vorhandene Vermerke ersetzen möchte, wählt dies ausdrücklich aus. Die Vorschau zeigt je Foto den bisherigen und den geplanten Wert sowie die Aktion.

Der Abnahmetest erzeugt 1.000 JPEGs in zehn Ordnern, darunter Fotos mit fehlendem, leerem, identischem und abweichendem Copyright. Er vergleicht die Vorschau mit den exportierten Metadaten, den JPEG-Bilddaten und den individuellen Fotofeldern. Weitere Tests decken PNG, WebP, Größenvarianten und die Bedienung im Windows-Fenster ab. [JPEG-Stapeltest](../tests/integration/copyright_cli.py) · [Format- und Variantentest](../tests/integration/copyright_formats_cli.py) · [Windows-Abnahme](../tests/integration/desktop_windows.py)

### Ausgabeoptionen für Ordner und Originaldateien

- **Eingabeordner als Ausgabeordner verwenden.** Der hineingezogene Grundordner kann als Zielbasis dienen. „Ordnerstruktur beibehalten“ übernimmt auf Wunsch die relativen Unterordner unter der Zielbasis. Gleichnamige Dateien aus verschiedenen Unterordnern lassen sich so getrennt ausgeben. Der Plan zeigt den vollständigen Zielpfad je Datei und berücksichtigt die neuen Ausgaben beim selben Import nur als Ziele.
- **Umgang mit Originaldateien.** Die Voreinstellung ist „Behalten“. Eine ausgewählte Variante kann das Original an seinem Pfad ersetzen. Für Exporte an andere Zielpfade stehen „In den Papierkorb verschieben“ und „Dauerhaft löschen“ zur Wahl. Der Plan zeigt die Aktion pro Quelle. Jede Variante entsteht aus derselben ursprünglichen Datei. [Rezeptbeispiel](cli.md#umgang-mit-originaldateien)
- **Überspringen, wenn die Ausgabe größer ist als das Original.** Bei aktivierter Option wird die Größe des fertig kodierten Ergebnisses vor dem Speichern in Bytes mit der Quelldatei verglichen. Ist das Ergebnis größer, entfällt diese Ausgabe. Der Bericht nennt beide Größen und den Grund. Bei exakt gleicher Größe greift die Regel „größer als“ nicht.

**Im Bildkern und in der CLI umgesetzt.** Der Referenztest prüft die Zielpfade und Pixel zweier gleichnamiger Bilder in verschiedenen Unterordnern. Er verwendet den Eingabeordner und einen separat gewählten Ausgabeordner. Für Ordner und ZIP werden kleinere, bytegleiche und größere Varianten desselben Fotos mit dem Bericht verglichen. Ein weiterer Fall prüft die Größenregel bei der Wiederherstellung eines JPEGs aus JPEG XL. [CLI-Beispiel](cli.md#mehrgrößen-rezepte-für-ordner-und-zip) · [Referenztest](../tests/integration/output_options_cli.py)

**Abnahme der Originalaktionen.** Der Test arbeitet mit eigens angelegten Fotokopien. Er prüft für die drei Originalaktionen die Pixelwerte aller Varianten. Beim Verschieben in den Systempapierkorb kontrolliert er außerdem, ob sich das ursprüngliche Foto bytegenau wiederherstellen lässt. Weitere Tests entfernen eine fertige Ausgabe, verändern sie bei gleicher Dateigröße oder ändern die Quelle vor der Abschlussprüfung. [CLI-Referenztest](../tests/integration/original_actions_cli.py) · [Prüfungen am Dateisystem](../crates/core/src/originals.rs)

**Windows-Rezepteditor.** Zielbasis, Größenregel und Originalaktion lassen sich im Fenster einstellen, als CLI-Rezept speichern und wieder öffnen. Eine Variante kann die Größenregel des Rezepts übernehmen oder ausdrücklich überschreiben. Die Vorschau zeigt die Zielbasis, die wirksame Größenregel je Ausgabe und die gewählte Originalaktion. [Bedienung](handbuch.md#ausgabeordner-dateigröße-und-originale-im-rezept) · [Vergleich von Fenster und CLI](../tests/integration/desktop_windows.py)

**Regel für unvollständige Exporte.** Erst wenn alle gewünschten Varianten einer Quelle geschrieben und geprüft sind, wird die gewählte Aktion am Original ausgeführt. Bei Abbruch, übersprungenen Zielen oder Fehlern bleibt die betroffene Quelle erhalten.

### Aktionen nach dem Export

In der Voreinstellung „Keine Aktion“ sind alle Abschlussaktionen ausgeschaltet. Vor dem Start kann der Anwender Ton, Ausgabeordner und Leeren der Eingabeliste kombinieren. Dazu kann er entweder die App beenden oder den PC herunterfahren lassen. Die Auswahl gilt für den aktuellen Export.

- **Abschlusston abspielen.** Ein kurzer Ton meldet den Abschluss genau einmal, auch bei minimiertem Fenster. Der endgültige Klang kann später anhand von Hörproben ausgewählt werden.
- **Ausgabeordner öffnen.** Die App öffnet den Zielordner im Dateimanager, unter Windows im Explorer. Bei einem Pack mit mehreren Größenordnern unter derselben gewählten Zielbasis öffnet sie diese Basis einmal.
- **Eingabeliste leeren.** Die App entfernt die Einträge des abgeschlossenen Auftrags aus der Liste. Die Aktion betrifft ausschließlich die Liste in der Oberfläche.
- **App automatisch beenden.** Die App schließt sich, sobald die Verarbeitung und der Abschlussbericht fertig sind. Ein gewählter Ton soll vorher vollständig zu hören sein.
- **PC nach erfolgreichem Abschluss herunterfahren.** Für einen unbeaufsichtigten Nachtlauf kann der Anwender diese Aktion vor dem Start wählen. Sobald alle Ausgaben abgeschlossen sind und der Abschlussbericht gespeichert ist, fordert die App beim Betriebssystem das reguläre Herunterfahren des lokalen Rechners an. Bei Abbruch oder Teilfehler bleibt der Rechner eingeschaltet.

**Windows-Abnahme.** Der Fenstertest exportiert bei minimierter App ein Foto in zwei Größen. Er vergleicht die Dateien, das angezeigte Ergebnis und den gespeicherten Bericht mit der CLI. Lokal prüft `--test-explorer` die geöffnete Explorer-Ansicht anhand ihres Pfads. Mit `--test-sound` prüft der Lauf außerdem die Windows-Tonausgabe vor dem automatischen Beenden. Ein Folgeauftrag startet wieder mit „Keine Aktion“. [Fenstertest](../tests/integration/desktop_windows.py)

Für den Nachtlauf zeichnet ein nativer Test die Anforderung zum Herunterfahren auf. Dabei liest er den gespeicherten Bericht zurück und prüft die einmalige Anforderung nach dem letzten Ergebnis. Weitere Fälle prüfen verweigerte Aktionen, Fehler beim Speichern und einen Abbruch während der Abschlussaktionen. [Native Abnahme](../apps/desktop/src-tauri/src/completion.rs)

**Unvollständige Exporte.** Bei einem Abbruch, einem Fehler oder einer übersprungenen Ausgabe bleiben Eingabeliste und Ergebnis im Fenster verfügbar. Ist eine Abschlussaktion gewählt, speichert die App den vollständigen Exportbericht im Unterordner `reports` des lokalen Sitzungsprotokolls. Kann sie den Bericht nicht speichern, zeigt sie den Grund an und lässt die Abschlussaktionen aus.

### Größenmodi „Kurze Kante“ und „Lange Kante“

Für jede Ausgabe lässt sich die gewünschte Länge der kürzeren oder der längeren Bildseite in Pixeln vorgeben. Das Rezept bestimmt die betreffende Seite für jedes Original anhand seiner sichtbaren Maße und berechnet die andere Seite proportional. Die bestehende Einstellung zum Hochskalieren gilt auch für diese beiden Modi. Bei quadratischen Quellen ergeben beide dieselben Maße.

**Abnahme im Bildkern und in der CLI.** Ein Rezept erzeugt mit einem Start je zwei Ausgaben für ein Foto im Querformat und eines im Hochformat. Der Test vergleicht die Zielmaße und Namen aus der Vorschau mit den dekodierten PNGs und prüft die Bildausschnitte anhand bekannter Farbstellen. Weitere Referenzen prüfen EXIF-Drehung, quadratische Quellen, Rundung und die Freigabe zum Hochskalieren. [Fotorezept](../examples/fotokanten.json) · [Referenztest](../tests/integration/edge_resize_cli.py)

| Vorgabe | Original 4000 × 3000 | Original 3000 × 4000 |
| --- | --- | --- |
| Kurze Kante 1200 | 1600 × 1200 | 1200 × 1600 |
| Lange Kante 1200 | 1200 × 900 | 900 × 1200 |

### Mehrgrößen-Exporte

Im grafischen Rezepteditor erhält jede Ausgabegröße ihren eigenen Zielunterordner. Anwender können Varianten hinzufügen und entfernen, die Namensvorlage festlegen und das Rezept als JSON speichern und erneut bearbeiten. Windows-App und CLI planen die Zielpfade und verarbeiten neue Einzeldateien, Ordner und ZIPs mit demselben Rezept. [Rezepteditor bedienen](handbuch.md#eigene-ausgabegrößen-im-rezepteditor) · [Rezept und CLI-Aufruf](cli.md#mehrgrößen-rezepte-für-ordner-und-zip)

Beim Website-Export aus dem Icon Maker liefert ein Pack beispielsweise 512 × 512 Pixel große Originale. Das Rezept erzeugt daraus komprimierte PNGs mit 256, 128, 64 und 32 Pixeln Kantenlänge, jede Größe direkt aus dem jeweiligen Original. Die Liste der Größen ist frei konfigurierbar. Im Website-Rezept bleibt der Dateiname erhalten. Größenordner und relative Motivordner unterscheiden gleichnamige Dateien. Wer andere Namen braucht, kann eine Vorlage mit Originalnamen, Größe, Datum oder Uhrzeit verwenden. Ein bereits nach Größen sortiertes Pack lässt sich auch in seinen vorhandenen Größen komprimieren und mit gleicher Ordnerstruktur ausgeben. Vor dem Start zeigt die Vorschau die Zielpfade und etwaige Überschneidungen.

**Abnahme im Bildkern und in der CLI.** Der Referenztest erzeugt beide Packs, prüft die Ausgaben auf Pixelebene und führt einen gespeicherten Plan nach einer geänderten ZIP-Quelle erneut aus. [Referenztest](../tests/integration/recipe_cli.py)

- Ein Referenzpack enthält die beiden 512er-Originale `Audio/mute.png` und `Video/mute.png`. Ein Start mit vier Zielgrößen ergibt acht Dateien. Im 32er-Ordner liegen beispielsweise `32/Audio/mute.png` und `32/Video/mute.png`. Alle Zielmaße, Dateinamen und relativen Pfade stimmen mit der Vorschau überein.
- Dasselbe Pack als ZIP ergibt dieselbe Ausgabe wie der Ordnerimport. Das gespeicherte Rezept funktioniert auch für ein weiteres Pack. Ein Rezept mit acht Zielgrößen und acht zugeordneten Ordnern läuft ebenfalls mit einem Start.
- Ein zweiter Durchgang prüft die optionale Umbenennung. Führen zwei Quellen laut Vorlage zum selben Zielpfad, zeigt die Vorschau beide Quellen und den betroffenen Pfad. Beim Komprimieren eines bereits sortierten Packs bleiben gleichnamige Icons in ihren jeweiligen Größenordnern.

### Eigene Namensrezepte

Jeder Anwender kann ein eigenes Benennungsschema erstellen, speichern, für weitere Stapel wiederverwenden und bei Bedarf bearbeiten. Die Vorlage kombiniert frei angeordneten Text mit wählbaren Variablen. Eigene Stichwörter wie „Web“ sowie Leerzeichen, Bindestriche und Unterstriche lassen sich an der gewünschten Stelle eingeben. Eine Vorschau zeigt an den gewählten Dateien, wie sich eine Änderung auf die Zielnamen auswirkt.

Für Fotos sind der einmal pro Stapel eingegebene Titel und der Titel aus den Metadaten jedes Bildes getrennte Bausteine. Ebenso lassen sich Datum und Uhrzeit der Aufnahme oder des Exports wählen. Weitere Bausteine sind Originalname, Zielgröße, Zielformat und eine laufende Nummer. So kann dasselbe Rezept einen gemeinsamen Albumtitel und unterschiedliche Bildtitel kombinieren.

Für Bildmaße stehen vier getrennte Namensbausteine zur Auswahl. Originalbreite und Originalhöhe liefern die Pixelmaße des Quellbilds in seiner sichtbaren Ausrichtung. Zielbreite und Zielhöhe liefern die im Auftrag berechneten Pixelmaße der jeweiligen Ausgabe. Alle vier lassen sich einzeln, gemeinsam als Suffix oder an anderen Positionen der Vorlage einsetzen.

Für den Baustein „Bildtitel“ speichert jedes Rezept die Auswahl „Bei fehlendem Bildtitel verwenden“. Zur Wahl stehen der ursprüngliche Dateiname ohne Endung, ein selbst eingegebener Ersatztext und die laufende Nummer des Fotos im Stapel. Vorhandene Titel haben Vorrang. Fehlt der Titel oder enthält er nur Leerraum, zeigt die Vorschau den Namen mit dem gewählten Ersatz.

**Im Bildkern und in der CLI umgesetzt.** Das Fotorezept liest Bildtitel und Aufnahmezeitpunkt aus EXIF und XMP. Der Referenztest prüft zwei Aufnahmetage, ein gemeinsames Exportdatum, alle drei Ersatzregeln, den Export aus einem ZIP sowie den Formatwechsel mit entfernten Metadaten. Er vergleicht die Vorschau mit den tatsächlich geschriebenen Dateien. [Fotorezept](../examples/fotonamen.json) · [Referenztest](../tests/integration/photo_recipe_cli.py)

Updates können die Auswahl der Namensbausteine erweitern. Ein gespeichertes Rezept erzeugt nach einem Update bei gleichen Eingabewerten dieselben Dateinamen. Ein neuer Baustein wirkt sich erst aus, wenn der Anwender ihn in die Vorlage einfügt.

Erstellungsdatum, letzter Zugriff und Größe der Quelldatei sind in den Namensrezepten verfügbar. Die Größe lässt sich als Bytezahl, als dezimale Kilobytezahl oder automatisch mit Einheit einsetzen. Die Abnahme umfasst sieben Referenzgrößen an den Einheitenwechseln, feste Zeitangaben im ZIP und den Export aus einem gespeicherten Plan nach geändertem Zugriffsdatum. [Bausteine und Beispiel](cli.md#mehrgrößen-rezepte-für-ordner-und-zip) · [Referenztest](../tests/integration/file_recipe_cli.py)

**Beispiele für die Abnahme der Dateinamen**

Zwei Kamerafotos erhalten den gemeinsamen Stapeltitel „Sommerreise“. Ihre Metadatentitel lauten „Steg“ und „Hafen“, das frei eingetragene Stichwort lautet „Web“. Die Vorlage aus Stapeltitel, Bildtitel und Stichwort mit Unterstrichen ergibt bei JPEG-Ausgabe `Sommerreise_Steg_Web.jpg` und `Sommerreise_Hafen_Web.jpg`. Nach dem Speichern und erneuten Öffnen wird die Reihenfolge geändert und ein Datumsbaustein ergänzt. An Fotos mit unterschiedlichem Aufnahmedatum und gleichem Exportdatum müssen Vorschau und Ausgabe jeweils das gewählte Datum zeigen.

Für ein zweites Foto namens `DSC_4822.jpg` ohne Bildtitel wird jede Ersatzwahl im Rezept gespeichert und nach dem Wiederöffnen geprüft. Beim Schema aus Stapeltitel und Bildtitel lauten die erwarteten Namen je nach Auswahl `Sommerreise_DSC_4822.jpg`, `Sommerreise_Foto.jpg` oder bei dreistelliger Nummerierung ab eins `Sommerreise_002.jpg`. Das erste Foto mit dem Bildtitel „Steg“ ergibt bei jeder Auswahl `Sommerreise_Steg.jpg`. Vorschau und Export müssen übereinstimmen.

**Abnahme im Windows-Rezepteditor.** Für das Referenzbild `motiv.png` mit 512 × 384 Pixeln werden zwei PNG-Varianten im Fenster angelegt. Bei einem Suffix aus beiden Maßpaaren zeigt die Vorschau `motiv_512x384_256x192.png` und `motiv_512x384_128x96.png`. Der Test speichert das Rezept, öffnet es wieder, ändert einen Zielunterordner und vergleicht Namen, Maße, Dateibytes und dekodierte Pixel beim Ordner- und ZIP-Export mit der CLI. [Windows-Abnahmetest](../tests/integration/desktop_windows.py)

**Updateprüfung umgesetzt.** Vier gespeicherte Rezepte werden mit den Namen verglichen, die drei frühere Programmstände beim Export derselben zwei Fotos erzeugt haben. Der Bildkern wiederholt das Uhrzeit-Rezept mit der aufgezeichneten UTC-Sekunde. Die CLI prüft Vorschau, Export aus dem gespeicherten Plan und direkten Rezeptlauf einschließlich aller Unterordner. Eine Kopie des älteren Fotorezepts erhält zusätzlich die Quellgröße. Nur in dieser Kopie erscheint die Bytezahl an der gewählten Stelle. [Referenzfotos, historische Namen und Herkunft](../tests/fixtures/recipe-compat/README.md) · [CLI-Prüfung](../tests/integration/recipe_compat_cli.py)

## Qualität und Stapelzuverlässigkeit

**Automatische Parallelverarbeitung.** Der Bildkern ermittelt unter Windows und Linux die nutzbaren logischen Prozessoren und den verfügbaren Arbeitsspeicher. Er setzt standardmäßig höchstens die Hälfte des verfügbaren RAM als Budget für die Bildverarbeitung ein. Desktop, CLI und MCP erlauben kleinere Grenzen für Threads und RAM. Innerhalb eines Prozesses teilen sich die Stapel die verfügbaren Plätze und Speicherreservierungen. Jeder aktive Export bearbeitet die Varianten eines Originals der Reihe nach. Aufträge mit Originalaktionen laufen seriell. [Bedienung und Berichtsangaben](cli.md#parallelverarbeitung-und-ram-budget)

**Vorschau vor dem Start.** Die Automatik zeigt für den aktuellen Stapel, wie viele Bilder sie voraussichtlich gleichzeitig bearbeiten kann. Zu jedem Quellbild zeigt sie den geschätzten RAM-Bedarf für dessen Verarbeitung mit dem gewählten Rezept an. Beide Angaben sind Schätzwerte. Bei einem gemischten Stapel kann sich die Zahl der gleichzeitig aktiven Bilder im Verlauf ändern.

**Geplante Abnahme der Automatik.** Dasselbe Rezept mit kleinen Icons und großen Fotos auf zwei unterschiedlich ausgestatteten Rechnern ausführen. Die erkannten Ressourcen mit den Angaben des jeweiligen Betriebssystems vergleichen. Vor dem Start prüfen, dass für jedes Testbild eine Speicherschätzung und für den Stapel die erwartete Anzahl gleichzeitig aktiver Bilder angezeigt werden. Vorschau und Lauf müssen das lokale CPU-Limit und das verfügbare Speicherbudget berücksichtigen.

**Leistungsprüfung.** Die Windows-Messreihe verwendet die 1.000 RGBA-Icons und 1.000 Kamera-JPEG-Eingaben der Ausgangsmessung. Alle Durchläufe erfassen den gesamten CLI-Auftrag einschließlich Planung und Ausgabeprüfung. Die SHA-256 über relative Dateinamen und Inhalte dient als Referenz für jedes Threadlimit. Als weiterer Versuch ist ein Vergleich mit GPU-beschleunigtem Skalieren offen. [Messwerte, Quellen und Befehle](leistung-stapel.md)

Die folgenden Werte stammen vom lokalen Windows-x64-Release-Build vom 27. November 2026 mit Oxipng 10.2.1. Jede Zeile verwendet dasselbe deterministisch erzeugte Bild mit 257 × 129 Pixeln für beide Presets. Gemessen wurde die Zeit vom Start des CLI-Prozesses bis zum Empfang des Berichts, einschließlich Lesen, Prüfen und Schreiben. Die Zeiten sind Mediane aus je drei Läufen mit freien Zielpfaden und hängen vom Rechner ab.

| Referenz | Quelle in Bytes | `fast` in Bytes | Zeit | `thorough` in Bytes | Zeit |
| --- | ---: | ---: | ---: | ---: | ---: |
| RGBA, 8 Bit je Kanal | 132.832 | 2.772 | 18,0 ms | 1.682 | 38,5 ms |
| RGBA, 16 Bit je Kanal | 265.454 | 14.807 | 45,2 ms | 13.640 | 160,6 ms |

PyPNG dekodiert die Ausgaben unabhängig vom Rust-Kern. Der Test vergleicht jeden RGBA-Kanal mit den erzeugten Werten einschließlich der unteren Bits, der abgestuften Alphawerte und des RGB unter Alpha null. Pillow prüft die sRGB-Kennzeichnung. Weitere Referenzen prüfen ICC, EXIF-Orientierung, JPEG-Koeffizienten, scharfe und weiche Transparenz sowie einen 4000 × 4000 großen Export. [Presetvergleich und Formatgrenzen](../tests/integration/quality_cli.py) · [Große PNG-Referenz](../tests/integration/png_cli.py) · [JPEG-Prüfung](../tests/integration/jpeg_cli.py) · [Transparenz beim Skalieren](../tests/integration/resize_cli.py)

Für die 16-Bit-Skalierung prüft PyPNG die vier PNG-Kanalbelegungen sowie Graustufen und RGB mit Transparenzfarbe. Nächster Nachbar, unveränderte Motivmaße und transparente Ränder werden samplegenau verglichen. Für die geglättete Verkleinerung berechnet der Test die erwarteten Farb- und Alphawerte unabhängig in Python. Zu den Referenzen gehören eine Farbkante mit Ausgabealpha 1 von 65.535 und ein 4000 × 4000 großer RGBA16-Export. [Referenzbilder und Prüfschritte](../tests/integration/resize16_cli.py)

Der ICC-Test erzeugt RGB- und Graustufenprofile mit festem Erstellungsdatum, unterschiedlichen Tonwertkurven und einer zusätzlichen v2-Farbtabelle. Er vergleicht die profilierten PNG-Ausgaben mit unabhängig berechneten Kanalwerten, prüft verborgenes RGB und Alpha bei 8 und 16 Bit und liest die eingebetteten Profile aus PNG, JPEG und WebP zurück. Ein RGB-Profil über 65 KiB prüft den Transport über mehrere JPEG-Segmente. [ICC-Referenztest](../tests/integration/icc_resize_cli.py)

Für EXIF erzeugt der Test sechs unterscheidbare Farbfelder in zwei Reihen. Für jede der acht Ausrichtungen ist die erwartete Anordnung separat festgelegt. Alle neun Kombinationen aus PNG, JPEG und WebP durchlaufen Planung, Skalierung und unabhängige Dekodierung. Eine RGBA16-Referenz prüft zusätzlich jedes Sample einschließlich unsichtbarer Farbwerte. Weitere Fälle vergleichen Einpassen, Rand, Ausschnitt und Strecken mit einer physisch aufrecht gespeicherten Vorlage. [EXIF-Referenztest](../tests/integration/exif_resize_cli.py)

Die wählbare Übernahme von EXIF und XMP wird mit 288 Skalierungsausgaben geprüft. Die Referenzen kombinieren acht Orientierungen, neun Formatpaare und vier Metadatenauswahlen. Pillow liest Kamera, Aufnahmezeit, private Herstellerdaten, Bildmaße und ICC-Profil zurück. Der Test vergleicht zusätzlich das normalisierte XMP-Paket, einen zweiten Formatwechsel mit XMP-Ausrichtung sowie einen RGBA16-Export mit Transparenz. [Referenztest für die Metadatenübernahme](../tests/integration/metadata_resize_cli.py)

Die Extended-XMP-Referenz verteilt 220.305 Byte XML auf einzeln erzeugte JPEG-Segmente. Die Segmente stehen in vertauschter Reihenfolge und trennen ein UTF-8-Zeichen mitten in seiner Bytefolge. Für alle neun Formatpaare prüft der Test die Farbfelder, den vollständigen Text, die Listenreihenfolge und die Eigenschaften aus beiden Teilpaketen. Weitere Fälle prüfen einen erneuten Export, fehlerhafte Segmente sowie die Grenzen bei 65.502 Byte und 8 MiB. [Extended-XMP-Referenztest](../tests/integration/extended_xmp_cli.py)

Für XMP in EXIF-Tag 700 kombiniert ein Referenztest alle neun Formatpaare mit allen vier EXIF/XMP-Einstellungen. Er prüft die sichtbaren Farbfelder, die normalisierten Drehhinweise, die Aufnahmezeit und den ursprünglichen Byteoffset der Herstellerdaten. Weitere Bilder prüfen ein Paket direkt im Verzeichniseintrag, den Wechsel von eingebettetem XMP über JPEG Extended XMP zu WebP, widersprüchliche Kopien und ein RGBA16-PNG mit ICC-Profil. [Referenztest für Tag 700](../tests/integration/embedded_xmp_cli.py)

Der Test für zwei XMP-Quellen erzeugt Bilder mit einem Paket im Bildformat und einem in EXIF-Tag 700. Ein unabhängiger XML-Leser prüft Übersetzungen, Stichwörter mit Wiederholungen, Autorenreihenfolge, strukturierte Ortsangaben und qualifizierte Werte. Die Referenzen verwenden auch gleichnamige Felder verschiedener Namensräume und Subjekte, relative Verweise und einen JPEG-Rückweg mit Extended XMP. Konfliktfälle prüfen den gemeldeten Feldnamen sowie das Ausbleiben der Zieldatei. [Referenztest für die Zusammenführung](../tests/integration/reconcile_xmp_cli.py)

Für alle neun Formatpaare aus PNG, JPEG und WebP erzeugt derselbe gespeicherte Auftrag je ein Ziel mit Vorrang für das Bildformat und für EXIF-Tag 700. Reproduzierbare Farbfelder prüfen Spiegelung, Drehung und die geplanten Maße. Der Test vergleicht Feldpfade und beide Quellwerte mit den Referenzen. Ein unabhängiger XML-Leser prüft den gewählten Wert in der Ausgabe, einschließlich Sprachvarianten, vollständiger Autorenlisten und normalisierter Bildmaße. Weitere Referenzen prüfen blockierte Ausgaben, ältere gespeicherte Pläne, Einzelpakete, getrennte RDF-Subjekte, JPEG Extended XMP sowie Farbe und Transparenz bis zum niedrigsten Bit eines RGBA16-PNGs. [Referenztest für XMP-Vorrang und Konfliktberichte](../tests/integration/xmp_conflict_cli.py)

Ein Auftrag mit acht Zielen prüft die gemeinsame Fehlermeldung bei XMP-Konflikten, einer fehlenden Quelle und einem ungeeigneten Zielformat. Die Prüfung vergleicht die Reihenfolge und Quellwerte der sieben blockierten Ziele. Nach der Korrektur werden alle acht Dateien erzeugt und ausgewählte Metadaten und Bildpixel unabhängig gelesen. [Referenztest für blockierte Ausgaben](../tests/integration/xmp_conflict_cli.py)

Für PNG, JPEG und WebP prüft ein Stapeltest beschädigte Quellen vor der Planung sowie Änderungen zwischen Plan und Lauf. Nach dem Wiederherstellen der Quelle ergänzt derselbe Plan die fehlenden Ausgaben. Ein weiterer Test unterbricht die laufende CLI per Konsolensignal und prüft Bericht, fertige Dateien und Wiederaufnahme auf beiden Startwegen. [Beschädigte Eingaben](../tests/integration/quality_cli.py) · [Stapelabbruch](../tests/integration/cancel_cli.py) · [Bedienung](cli.md#fortschritt-abbruch-und-wiederaufnahme)
