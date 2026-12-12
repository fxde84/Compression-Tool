# Kommandozeile für Bild-, Audio- und Videoexporte

[English](en/cli.md) · **Deutsch**

Mit `compression-tool` kannst du Bilder, Audio und Video per Skript exportieren. Für ein Bild genügen Quell- und Zielpfad. Für mehrere Ausgaben pro Bild kannst du ein Rezept oder eine JSON-Auftragsdatei verwenden.

Die [offiziellen Windows-Downloads](https://github.com/fxde84/FX-Compress-and-Convert/releases/latest) enthalten die Desktop-App. Die Kommandozeile kannst du aus dem Quellcode bauen oder aus dem passenden CLI-Artefakt eines manuellen GitHub-Builds entpacken. Die Beispiele verwenden `compression-tool` im Suchpfad. Nach einem lokalen Build unter Windows kannst du im Projektordner stattdessen `.\target\release\compression-tool.exe` eingeben. [Bauanleitung](handbuch.md#cli-bauen-und-verwenden)

**Erstes Beispiel.** Lege eine Kopie deines PNGs unter `input/Bild.png` ab. Der erste Befehl zeigt die verfügbaren Funktionen. Mit dem zweiten prüfst du den Auftrag und speicherst ihn in `plan.json`. Erst der dritte schreibt die Ausgabe.

```sh
compression-tool capabilities
compression-tool plan "input/Bild.png" "output/Bild.png" --preset fast > plan.json
compression-tool run --plan plan.json
```

Weitere Beispiele für einzelne Dateien. Ersetze die Pfade durch deine eigenen. Die CLI erkennt das Quellformat am Dateiinhalt. Für WebP gibst du einen Zielnamen mit `.webp` an.

```sh
compression-tool run "input/Bild.png" "output/Bild-gruendlich.png" --preset thorough
compression-tool run "input/Logo.png" "output/Logo.png" --preset smallest_pixel_exact
compression-tool run "input/Foto.jpg" "output/Foto.jpg" --preset thorough
compression-tool run "input/Motiv.png" "output/Motiv.webp"
compression-tool run "input/Motiv.png" "output/Vorschau.webp" --webp-lossy 80
compression-tool run "input/Original.webp" "output/Original.webp" --preset thorough
```

Speichere Pläne als UTF-8 ohne Byte Order Mark (BOM). Die gezeigte Umleitung mit `>` funktioniert in Bash und PowerShell 7. Unter Windows PowerShell 5.1 kannst du die Befehlszeile zum Speichern des Plans in `cmd.exe` ausführen. `plan` prüft die Quelle, Zielordner entstehen erst beim Export. `run --plan` prüft die Quelle anhand ihrer SHA-256-Prüfsumme und kontrolliert den Zielpfad erneut. Ist der Pfad inzwischen belegt, überspringt die CLI die Ausgabe. Wurde ein bei der Planung belegter Pfad frei, erstelle dafür einen neuen Plan.

## Photoshop-Dateien als WebP

Die App liest das von Photoshop gespeicherte, zusammengesetzte Bild in Dokumentauflösung. Ebeneneffekte, Text, Masken und die Sichtbarkeit einzelner Ebenen erscheinen so, wie sie im Gesamtbild gespeichert wurden. Die PSD-Quelldatei und ein dekodierter RGBA-Puffer dürfen jeweils bis zu 128 MiB groß sein. Für WebP gelten maximal 16.383 Pixel je Zielachse. Der Import unterstützt PSD Version 1 in RGB mit 8 Bit pro Kanal und unkomprimierten oder mit RLE/PackBits komprimierten Gesamtbilddaten. Bei PSB, CMYK, höheren Bittiefen und fehlenden Gesamtbilddaten meldet die Planung die Einschränkung. Fehlt das Gesamtbild, die Datei in Photoshop mit maximierter PSD-Kompatibilität erneut speichern.

```sh
compression-tool plan "Motive/Titel.psd" "Web/Titel.webp"
compression-tool run "Motive/Titel.psd" "Web/Titel.webp"
compression-tool run "Motive/Titel.psd" "Web/Titel-klein.webp" --webp-lossy 75
```

Die Standardausgabe ist verlustfrei. Sie erhält das eingelesene RGB-Farbprofil und den Transparenzkanal. An halbtransparenten Kanten rechnet der Import die weiße Photoshop-Mattierung heraus. Die Genauigkeit ergibt sich aus den im Gesamtbild gespeicherten 8-Bit-Werten. Ein als Auswahl gespeicherter Alphakanal beeinflusst die Deckkraft des Motivs nicht. Vom Photoshop-Dokument werden das Gesamtbild und das ICC-Profil in den Bildexport übernommen. Ebenen, Auswahlkanäle, EXIF und XMP verbleiben in der PSD. Eine ausdrücklich gewählte Originalkopie archiviert die vollständige PSD bytegenau.

In Rezepten ohne Zielformat erhalten PSD-Quellen die Zielendung `.webp`. Größenvarianten und die WebP-Byteobergrenze stehen auch für PSD-Quellen zur Verfügung. [Lokaler Exporttest](../tests/integration/psd_cli.py) · [Adobe Photoshop File Formats Specification](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/)

## Audiodateien umwandeln

`audio inspect` ermittelt Codec, Abtastrate, Kanäle, Dauer und Größe einer lokalen Datei. Die Endung des Zielpfads bestimmt das Ausgabeformat. Die verfügbaren Encoder meldet `compression-tool capabilities` unter `audio.profiles`. FFmpeg und FFprobe müssen über den Suchpfad erreichbar sein.

```sh
compression-tool audio inspect "Aufnahmen/Intro.wav"
compression-tool audio run "Aufnahmen/Intro.wav" "Archiv/Intro.flac"
compression-tool audio plan "Aufnahmen/Intro.wav" "Web/Intro.mp3" --bitrate-kbps 96 > audioplan.json
compression-tool run --plan audioplan.json
compression-tool audio run "Musik/Jingle.mp3" "Schnitt/Jingle.wav"
```

| Ziel | Verwendung |
| --- | --- |
| `.flac` | Verlustfreie Kompression für unterstützte ganzzahlige PCM-, FLAC- und ALAC-Quellen mit bis zu 24 Bit. Abtastrate und Kanalzahl bleiben erhalten. |
| `.wav` | Unkomprimiertes PCM für die Weiterbearbeitung. Der Kern wählt das Sampleformat passend zur Quelle. |
| `.mp3` | MP3 für Mono und Stereo. |
| `.m4a` | AAC in einem M4A-Container. |
| `.opus` | Opus in einem Ogg-Container mit 48 kHz Ausgabe-Abtastrate. |

Für MP3, M4A und Opus kann `--bitrate-kbps` auf 64, 96, 128, 192 oder 256 gesetzt werden. Standard sind 128 kbit/s. MP3 mit 8 bis 12 kHz unterstützt aus dieser Auswahl 64 kbit/s, bei 16 bis 24 kHz bis zu 128 kbit/s. Für MP3 und AAC zeigt `output_sample_rate` die nächstgelegene unterstützte Abtastrate. Die tatsächliche Dateigröße hängt auch von Codec, Spieldauer und Container ab. FLAC und WAV verwenden keine Bitratenvorgabe.

Speichere Pläne als UTF-8. `run --plan` prüft die Quelle erneut. Der Bericht weist `written`, `skipped_existing` oder `cancelled` aus. Bei Erfolg enthalten `input_bytes`, `output_bytes`, `saved_bytes` und `saved_percent` den Größenvergleich. Ein negativer Wert bei `saved_bytes` bedeutet, dass die Ausgabe größer ist. Tags, Kapitel und eingebettete Cover werden ausgelassen.

## Eine OBS-Aufnahme als MP4 oder WebM exportieren

Für den Videoexport braucht die CLI FFmpeg und FFprobe im Suchpfad. `compression-tool capabilities` zeigt unter `video.profiles` für jedes Profil, ob es verfügbar ist und welcher Encoder verwendet wird. Die Zielendung `.mp4` wählt H.264 mit AAC, `.webm` wählt VP9 mit Opus.

Als Quellen eignen sich progressive H.264-Aufnahmen in MP4 oder MKV mit 8 Bit, 4:2:0, SDR, geraden Bildmaßen und konstanter Bildrate. Mit `video inspect` siehst du Auflösung, Laufzeit und Tonspuren. Bei OBS-MP4s liest das Werkzeug bei Bedarf fehlende Spurnamen aus der Aufnahme. Es ordnet sie über die MP4-Track-ID zu. Damit kann auch Debian 12 mit FFprobe 5.1.9 die in OBS vergebenen Namen anzeigen.

Bei mehreren Tonspuren übergibst du mit `--audio-stream` den absoluten `index` der gewünschten AAC-Spur aus `audio_tracks`. Die Zahl `2` im Beispiel ist ein solcher Index. Bei genau einer Tonspur wählt die CLI sie automatisch, sofern sie unterstützt wird. Eine stumme Quelle ergibt ein stummes Video.

```sh
compression-tool video inspect "Aufnahmen/Stream.mkv"
compression-tool video plan "Aufnahmen/Stream.mkv" "Web/Clip.webm" --audio-stream 2 --max-bytes 25000000 > videoplan.json
compression-tool run --plan videoplan.json
compression-tool video run "Aufnahmen/Stream.mkv" "Web/Clip.mp4" --audio-stream 2
```

Speichere Videopläne als UTF-8 ohne BOM. Beide Profile verwenden `schema_version: 1`. Das Feld `kind` gibt das gewählte Ziel als `video_mp4` oder `video_webm` an. Bestehende MP4-Pläne lassen sich weiterhin mit `run --plan` ausführen. Strg+C bricht einen laufenden Export ab. Das optionale `--max-bytes` erwartet eine positive ganze Bytezahl. 25 MB entsprechen 25.000.000 Byte. Das Limit umfasst das ganze Video, die ausgewählte Tonspur und den Container. Passt das Standardprofil bereits, wird dieser Export übernommen. Andernfalls versucht die App bis zu drei weitere vollständige Kodierungen mit geringeren Bitraten für Bild und Ton. Dauer, Bildmaße und Bildrate bleiben erhalten.

Der Bericht weist `written`, `skipped_existing`, `byte_limit_unmet` oder `cancelled` aus. Bei `written` ist `output_bytes` die gemessene Dateigröße. Bei `byte_limit_unmet` bleibt das Ziel frei. `smallest_tested_bytes` nennt die kleinste geprüfte Kodierung, `max_bytes` das angeforderte Limit. Die CLI liefert dann Exitcode 1. Ein Abbruch hat den Rückgabecode 130.

### Mehrere OBS-Aufnahmen exportieren

Mit einem Videostapel wählst du einen Zielordner und ein Format (`mp4` oder `webm`). In `items` steht für jede Aufnahme der absolute Streamindex aus `video inspect` und auf Wunsch eine positive Byteobergrenze für die fertige Datei. Relative Pfade beziehen sich auf den Ordner der Auftragsdatei.

```json
{
  "output_root": "Web",
  "format": "webm",
  "items": [
    {"source": "Aufnahmen/Runde 1.mkv", "audio_stream_index": 2, "max_bytes": 25000000},
    {"source": "Aufnahmen/Runde 2.mp4", "audio_stream_index": 1, "max_bytes": 10000000}
  ]
}
```

```sh
compression-tool video plan --batch stapel.json > stapelplan.json
compression-tool run --plan stapelplan.json --progress
```

Der Plan enthält für jede Aufnahme den Zielpfad und entweder den Einzelplan oder einen Planungsfehler. Die Beispielausgaben heißen `Runde 1-web.webm` und `Runde 2-web.webm`. Mit `video run --batch stapel.json` kannst du Planung und Export in einem Aufruf ausführen. `--progress` meldet Dateistatus als JSON-Zeilen auf stderr. Im Abschlussbericht stehen die Ergebnisse in der Reihenfolge von `items`. Unter `items[].report` findest du den Größenvergleich, die Tonspur und bei verfehltem Limit die kleinste getestete Ausgabe.

Vorhandene Ziele werden übersprungen. Planen mehrere Aufnahmen denselben Zielnamen, nennt der Plan für jede betroffene Aufnahme den Konflikt. Auch bei einer fehlenden Tonspur oder verfehlten Bytegrenze werden die übrigen Aufnahmen verarbeitet. `partial` und `failed` ergeben Exitcode 1, ein Abbruch mit Strg+C ergibt 130. Bereits geschriebene Dateien bleiben erhalten.

## Parallelverarbeitung und RAM-Budget

Bei Stapelaufträgen ermittelt der Bildkern die nutzbaren Prozessoren und das RAM-Budget des Rechners. Mit `--threads` und `--ram-mib` lassen sich beide Obergrenzen für einen Auftrag setzen. Ein MiB entspricht 1.048.576 Byte. Beide Schalter erwarten eine positive ganze Zahl und funktionieren bei `plan` und `run` mit Rezept oder Auftragsdatei sowie bei `run --plan` mit einem gespeicherten Stapelplan.

```sh
compression-tool plan --recipe rezept.json --input Bilder --output Lieferung --threads 8 --ram-mib 4096 > plan.json
compression-tool run --plan plan.json
```

In der Vorschau enthält `performance` die verfügbaren logischen Prozessoren (`logical_cpus`), die Threadobergrenze (`max_threads`), gesamten und verfügbaren RAM (`total_memory_bytes`, `available_memory_bytes`), das wirksame Budget (`ram_budget_bytes`) und die geschätzte Zahl gleichzeitig verarbeiteter Quellen (`estimated_parallel_inputs`). Bei jeder Quelle steht der geschätzte Speicherbedarf in `inputs[].estimated_ram_bytes`. Das Budget steuert über diese Schätzungen, wann ein weiteres Bild starten kann. Betriebssystem, Bibliotheken und Verwaltungsdaten können den gemessenen Arbeitssatz des Prozesses zusätzlich beeinflussen.

Die optionalen Umgebungsvariablen `BILDKERN_THREADS` und `BILDKERN_RAM_MIB` gelten für den Prozess. Ein gespeicherter Stapelplan behält seine angeforderten Obergrenzen. Der ausführende Rechner wendet beim Start die aktuell verfügbaren Ressourcen und gegebenenfalls engere lokale Grenzen an. Ältere Stapelpläne erhalten beim Export die aktuellen Schätzungen. Im Windows-Fenster stehen die Eingabefelder unter **Leistung und Arbeitsspeicher**. Leere Felder wählen die automatische Einstellung.

Der Abschlussbericht enthält unter `performance.peak_active_inputs` die höchste Zahl gleichzeitig bearbeiteter Quellen und unter `performance.peak_reserved_bytes` die höchste Summe ihrer reservierten Speicherbudgets. Der tatsächlich vom Betriebssystem gemessene höchste Arbeitssatz wird separat im Leistungsvergleich ausgewiesen. [Messverfahren](leistung-stapel.md)

## JSON-Vertrag 1

Die Befehle liefern ihre Ergebnisse als JSON auf der Standardausgabe (`stdout`). Fehler bei der Auftragsverarbeitung enthalten eine `message`. `--help` zeigt die Befehlsübersicht als Text. Der Exitcode zeigt deinem Skript, wie der Aufruf endete.

- `0` für einen gültigen Plan, eine Funktionsauskunft oder einen erfolgreichen Auftrag, auch mit regulär übersprungenen Dateien.
- `1` für Fehler bei Eingabe, Verarbeitung oder Ausgabe, auch bei einem unerfüllten Video-Uploadlimit.
- `130` bei Abbruch eines laufenden Stapels oder Medienexports.

Die folgenden Tabellen beschreiben Bild-Einzelaufträge. Die Abschnitte zu Audio, Video und Stapelaufträgen erläutern deren eigene Antwortfelder und Statuswerte.

| Ergebnis | Felder und Bedeutung |
| --- | --- |
| Funktionsauskunft | `schema_version`, `commands`, `operations`, `presets`, Vorgaben, Codec und technische Größenlimits. |
| Plan | `schema_version: 1`, `operation` aus der Funktionsauskunft, absolute Pfade `source` und `destination`, `source_sha256`, `input_bytes`, `width`, `height`, `bit_depth`, `color_type`, `preset` und `destination_exists`. Bei verlustbehafteter WebP-Ausgabe gibt `quality` die gewählte Qualität an. |
| Bericht | `schema_version`, der ausgeführte `plan`, `status`, `reason`, `output_bytes`, `saved_bytes` und `verified`. Beim Größenvergleich enthält `output_bytes` auch die Größe einer verworfenen Ausgabe. |
| Fehler | `schema_version: 1`, `status: "error"` und `message` mit der Ursache. |

| Status | Bedeutung |
| --- | --- |
| `optimized` | Der Optimierer hat eine kleinere, geprüfte Kodierung gefunden. Bei PNG prüfen `fast` und `thorough` alle Nicht-IDAT-Blöcke und die Pixel in Originalpräzision. Die optionale Palettensuche prüft die vollständigen RGBA-Werte und Metadaten. |
| `original_copied` | Die zuvor geprüften Originalbytes wurden ausgegeben. `no_savings` steht für fehlende Ersparnis, `properties_changed` für Abweichungen am ansonsten lesbaren Optimierungsergebnis. |
| `skipped` | `reason` nennt den Grund, etwa ein belegtes Ziel, eine größere Ausgabe oder einen zurückgehaltenen Ersatz für das Original. |
| `converted` | Eine Datei wurde umgewandelt, beispielsweise ein PNG in WebP oder ein JPEG in ein JPEG-XL-Archiv. `reason` nennt die ausgeführte Prüfung. |
| `reencoded` | Ein vorhandenes WebP wurde mit der gewählten verlustbehafteten Qualität neu kodiert. |
| `metadata_processed` | Die reine Copyright-Bearbeitung hat den geplanten Wert geprüft und die Ausgabedatei geschrieben. Ob der Vermerk ergänzt, ersetzt oder übernommen wurde, steht im Plan unter `copyright.action`. |

`fast` verwendet Oxipng-Stufe 1, `thorough` Stufe 4. Die Voreinstellung ist `fast`. Beide erhalten Farbtyp, Farbtiefe, Interlacing, Alpha und unsichtbare RGB-Werte. Der optimierte Kandidat wird nur verwendet, wenn er kleiner ist und die Validierung besteht. Die Ausgabe wird im Zielordner temporär geschrieben und ohne Überschreiben eines konkurrierenden Ziels veröffentlicht.

Die komprimierte Quelldatei darf bis zu 128 MiB groß sein. Beim verlustfreien PNG-Export in Originalgröße richtet sich die zulässige Rastergröße nach dem RAM-Budget. Die Planung berücksichtigt dabei auch die Arbeitsdaten des Codecs. Reicht das Budget nicht, zeigt die Meldung den geschätzten Bedarf und das verfügbare Budget. Ein RGB8-Bild mit 13.000 × 6.500 Pixeln benötigt allein für die entpackten Farbwerte 253.500.000 Byte. Ein RGBA8-Bild mit 4000 × 4000 Pixeln belegt als Pixelpuffer 64.000.000 Byte. Der Integrationstest erzeugt eine eigene Referenz dieser Größe mit transparenten, halbtransparenten und deckenden Pixeln, ICC, EXIF und Text. Animierte PNGs werden in dieser Version bei der Eingabe abgewiesen.

## Adaptive PNG-Optimierung

`--preset adaptive` startet bei statischen PNGs mit schneller verlustfreier Kompression und wählt weitere Versuche nach den Bildeigenschaften. Eine exakte Palette ist zulässig, wenn sie alle Farb- und Alphawerte erhält, auch das RGB vollständig transparenter Pixel. In Rezepten gilt `"preset": "adaptive"` pro PNG-Ausgabe. Für eine Lieferung mit vorgeschriebenem RGBA-Farbtyp stehen `fast_rgba` und `smallest_pixel_exact_rgba` bereit.

## Kleinste pixelgleiche PNG

`--preset smallest_pixel_exact` wählt für statische PNGs die kleinste **geprüfte** Variante aus der Suche. In Aufträgen und Rezepten steht derselbe Wert im Feld `preset` der jeweiligen Ausgabe. Die Originaldatei und das Ergebnis von `thorough` nehmen am Größenvergleich teil. Die Suche vergleicht **Dateigrößen in Byte**. Bei einer Optimierung in Originalgröße bleiben Breite und Höhe gleich. Bleiben auch die Metadaten unverändert, belegt das Ergebnis höchstens so viele Byte wie die Quelle. Bei einer Skalierung dient das für diese Zielgröße frisch berechnete Raster als Pixelreferenz.

Für geeignete RGB- und RGBA-Bilder mit 8 Bit sowie indizierte PNGs prüft der Kern eine exakte Palette. Bis zu 256 unterschiedliche Kombinationen von Farbe und Deckkraft passen hinein. Auch zwei unterschiedliche RGB-Werte mit Deckkraft null zählen als zwei Einträge. Die Suche vergleicht Reihenfolgen und Bittiefen der Tabelle. Eine Palette wird erst nach Rücklesen und Vergleich aller Pixel übernommen. Metadaten wie ICC, EXIF, XMP und Pixeldichte bleiben bei einer Originaloptimierung erhalten. Abhängige Angaben wie ein Paletten-Histogramm, ein empfohlener Hintergrund oder signifikante Bits binden die Kodierung an den bisherigen Farbtyp. Auch interlaced PNGs und 16-Bit-PNGs durchlaufen die Suche mit festem Farbtyp.

Für ein RGBA-Master verwende `smallest_pixel_exact_rgba`. Es verlangt ein RGBA-Original oder ein vom Skalierer berechnetes RGBA-Zielbild und behält die vier Kanäle bei. Ein inkompatibler Auftrag wird schon bei der Vorschau gemeldet. Beide Modi gelten für PNG-Ausgaben. Im Ergebnis zeigt `png_output.color_type` den geschriebenen Farbtyp und `png_output.bit_depth` die tatsächlich gespeicherte Bittiefe. Bei einer Palette bezeichnet diese Zahl die Bits je Palettenindex. Die Dateigröße steht in `output_bytes`.

Wenn die Ausgabe den Farbtyp RGBA behalten soll und eine kurze Laufzeit wichtig ist, wähle `fast_rgba`. Diese Einstellung nutzt dieselbe Oxipng-Stufe wie `fast`. Bei einem berechneten RGB-Ziel meldet bereits `plan` die ungeeignete Variante. Ein opakes RGBA-PNG ist zulässig. Der Bericht bestätigt den geschriebenen Farbtyp und die Bittiefe unter `png_output`. [Messwerte für RGBA-Stapel](rgba-stapel.md)

Die gründlichere Suche kostet Rechenzeit. Bei bis zu 2 MiB entpackter PNG-Filterdaten probiert der Kern zusätzlich Zopfli. Bei größeren Bildern begrenzt er den Aufwand für Filter und Palettenreihenfolgen. [Mitgeliefertes Rezept für Einzeldateien, Ordner und ZIP](../examples/kleinste-pixelgleiche-png.json) · [Unabhängige Pixelprüfung](../tests/integration/png_pixel_exact_cli.py)

## Erster geprüfter Lauf

Unter Windows x64 und Ubuntu x64 schrumpfte die bewusst unkomprimiert gespeicherte, synthetische RGBA-Referenz von 64.023.765 auf 73.384 Byte. Die 16 Millionen Pixel der Ausgabe stimmten mit denen der Quelle überein. Die SHA-256-Prüfsumme der Quelldatei blieb unverändert. Der unabhängige Test prüfte auch ICC, EXIF-Orientierung und Text. Die Ersparnis von 63.950.381 Byte gilt für dieses regelmäßige Testmuster. [Prüflauf beider Systeme](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46000362898)

## Bestehende JPEGs

Der JPEG-Auftrag arbeitet auf den bereits quantisierten DCT-Koeffizienten. `fast` optimiert die Huffman-Codierung und behält die sequenzielle bzw. progressive Darstellung bei. `thorough` probiert beide Darstellungen und übernimmt die kleinste geprüfte Ausgabe einschließlich Original. `jpeg_scan_mode` im Bericht nennt die tatsächlich ausgegebene Darstellung. Bei einer unveränderten Originalkopie beträgt die Ersparnis 0 Byte.

Die Prüfung normalisiert Eingabe und Ergebnis über dieselbe Koeffiziententransformation und vergleicht deren SHA-256. Zusätzlich vergleicht sie den Farbraum, den Frame-Header einschließlich Komponenten und Sampling sowie die APP- und Kommentarsegmente bytegenau in ihrer Reihenfolge. Dazu gehören ICC, EXIF, XMP und Kommentare. Ein separater Integrationstest liest für Referenzbilder die Koeffizienten, Quantisierungstabellen und Samplingfaktoren direkt aus und vergleicht auch die dekodierten Pixel.

Unterstützt sind einzelne sequenzielle und progressive 8-Bit-DCT-JPEGs mit Huffman-Codierung. Mehrbilddateien, Daten nach dem Bildende, JUMBF-Container und Bilder mit mehr als 100 Scans werden abgewiesen. Der Größencheck erlaubt bis zu 128 MiB Quelldaten und bis zu 128 MiB für Breite × Höhe × Komponenten. Die Verarbeitung benötigt weitere Arbeitspuffer.

## WebP in Originalgröße

| Auftrag | Wirkung und Prüfung |
| --- | --- |
| PNG nach WebP | Ohne Zusatzoption entsteht ein verlustfreies WebP (VP8L). `lossless=1` und `exact=1` erhalten auch die RGB-Werte unter vollständig transparenten Pixeln. Der Kern dekodiert die Ausgabe und vergleicht alle RGBA-Werte, die Abmessungen und die unterstützten Metadaten. |
| WebP optimieren | Bei einer VP8L-Quelle übernimmt der Kern die geprüfte Neukodierung, wenn sie kleiner ist. Sonst übernimmt er die Originalbytes. Ist die Quelle bereits verlustbehaftet (VP8), übernimmt er zur Vermeidung weiterer Verluste den ursprünglichen Bitstrom und meldet `original_copied` mit `existing_lossy_bitstream`. |
| WebP mit Qualitätswahl | `--webp-lossy 0` bis `--webp-lossy 100` aktiviert die verlustbehaftete VP8-Kodierung aus PNG oder WebP. Auch 100 wählt diesen Modus. `verified` bestätigt hier den angeforderten Kodiermodus, die Maße, alle Alphawerte und die Metadaten. RGB darf sich ändern. |

Die Presets wählen den libwebp-Suchaufwand (Methode 1 bzw. 6). Bei einer Konvertierung oder ausdrücklich gewählten Neukodierung schreibt die CLI das angeforderte Format auch bei Dateiwachstum. Der Bericht zeigt die Eingangsgröße in `plan.input_bytes` und die tatsächliche Ausgangsgröße in `output_bytes`. `saved_bytes` ist dann `null`.

Der Export von PNG nach WebP unterstützt statische RGB- und RGBA-Dateien mit 8 Bit pro Kanal und bis zu 16.383 Pixeln je Achse. Der RGBA-Arbeitspuffer ist auf 128 MiB begrenzt. ICC-Profil, EXIF einschließlich Orientierung sowie Standard-XMP aus einem unkomprimierten iTXt-Block werden übertragen. Weitere PNG-Blöcke, etwa Druckauflösung, gAMA, sRGB oder freie Kommentare, führen bereits beim Planen zu einer Meldung mit dem Blocknamen. Dasselbe gilt für unbekannte WebP-Blöcke. Bei einem WebP-Ziel meldet die Planung 16-Bit-Quellen und Animation als ungeeignet.

## Mehrere Größen aus Originalbildern

Ein JSON-Auftrag listet die Quelldateien und für jede Quelle ihre Ziele auf. Pfade im Auftrag sind absolut oder relativ zum Ordner der JSON-Datei. Das Zielformat ergibt sich aus der Dateiendung. Ohne `resize` gelten die Regeln für Originalgröße. `preset` ist optional und hat den Standardwert `fast`.

Der Beispielauftrag `auftrag.json` kombiniert zwei Größen mit einer Optimierung in Originalgröße.

```json
{
  "schema_version": 1,
  "inputs": [
    {
      "source": "input/Produkt.png",
      "outputs": [
        { "destination": "output/Produkt.png" },
        {
          "destination": "output/Produkt-1600.png",
          "resize": { "size": { "mode": "width", "width": 1600 } }
        },
        {
          "destination": "output/Produkt-512.webp",
          "resize": { "size": { "mode": "box", "width": 512, "height": 512, "fit": "pad" } }
        }
      ]
    }
  ]
}
```

```sh
compression-tool plan --job auftrag.json > plan.json
compression-tool run --plan plan.json
compression-tool run --job auftrag.json
```

| `resize.size.mode` | Parameter und Ergebnis |
| --- | --- |
| `percent` | `percent` ist eine positive Zahl, etwa 73 oder 73.5. Beide Achsen werden im selben Verhältnis skaliert. |
| `width`, `height` | `width` bzw. `height` in Pixeln. Die andere Seite wird proportional berechnet. |
| `short_edge`, `long_edge` | `length` in Pixeln für die kürzere bzw. längere Seite des sichtbar ausgerichteten Fotos. Die andere Seite wird proportional berechnet. |
| `box` mit `contain` | `width` und `height` begrenzen die Ausgabe. Das Bild wird proportional eingepasst. Das ist die Voreinstellung für eine Box. |
| `box` mit `pad` | Proportional einpassen und zur exakten Boxgröße mittig mit transparenten Pixeln auffüllen. |
| `box` mit `crop` | Die Box proportional füllen und mittig auf die exakte Größe zuschneiden. |
| `box` mit `stretch` | Das Bild auf die exakten Maße strecken. Dabei kann sich das Seitenverhältnis ändern. |

Proportionale Maße werden auf ganze Pixel gerundet, mindestens auf 1 Pixel je Achse. Standardmäßig begrenzen `percent`, `width`, `height`, `short_edge`, `long_edge`, `contain` und `pad` die Motivgröße auf das Original. Falls `crop` oder `stretch` eine Vergrößerung benötigt, muss `resize.allow_upscale` ausdrücklich auf `true` stehen.

Das Fotorezept kombiniert zwei Ausgaben mit je 1200 Pixeln Kantenlänge. Aus 4000 × 3000 Pixeln werden bei kurzer Kante 1600 × 1200 und bei langer Kante 1200 × 900. Beim Hochformat wechseln Breite und Höhe entsprechend. Beide Varianten landen in eigenen Ordnern. [Rezept für gemischte Fotoformate](../examples/fotokanten.json)

`resize.resampling` wählt den Filter je Zielgröße. Die Voreinstellung `smooth` filtert bilinear. `lanczos3` erhält mehr Kontrast an feinen Details und kann an harten Kanten einen leicht helleren oder dunkleren Saum erzeugen. Beide filtern in linearem Licht und gewichten die Farbwerte mit Alpha. Anschließend wird durch das gefilterte Alpha geteilt und in den Ausgabefarbraum zurückgerechnet. Lanczos verwendet Gleitkommazahlen, damit auch negative Zwischenwerte beim Filtern über beide Bildachsen erhalten bleiben. Bei `smooth` verwendet der Kern für 8-Bit-Quellen ohne ICC einen linearen 16-Bit-Arbeitspuffer. Bei 16-Bit-Quellen und bei eingebettetem ICC-Profil rechnet er auch hier mit 32-Bit-Gleitkommazahlen. Ergibt die Filterung nach Rundung Alpha null, setzt der Kern die Farbkanäle dieses Pixels auf null. `nearest` kopiert die gewählten Originalwerte einschließlich RGB unter Alpha null. Bei unveränderten Motivmaßen übernimmt der Kern die Samples direkt. [Rezept mit zwei Filtern](../examples/icon-katalog-lanczos-64.json) · [fast_image_resize](https://github.com/Cykooz/fast_image_resize) · [sRGB-Transferfunktion](https://www.w3.org/TR/css-color-4/#color-conversion-code)

### Mehrgrößen-Rezepte für Ordner und ZIP

Ein Rezept beschreibt die gewünschten Ausgaben für einzelne Bilddateien, einen Quellordner oder eine ZIP-Datei. Das [Beispielrezept](../examples/mehrgroessen.json) legt für Breiten von 256, 128, 64 und 32 Pixeln einen eigenen Ordner an. Jede Zeile in `outputs` kann eigene Maße, Format, Preset, Qualität und Metadateneinstellungen haben. Ohne vorgegebene Größe und ohne Formatwechsel wird der Originalgrößenmodus des jeweiligen Codecs verwendet.

```sh
compression-tool plan --recipe examples/mehrgroessen.json --input "Mein Pack" --output "Website"
compression-tool run --recipe examples/mehrgroessen.json --input "Mein Pack.zip" --output "Website" --progress
compression-tool plan --recipe examples/mehrgroessen.json --file "Reise/See.jpg" --file "Studio/Porträt.jpg" --output "Website"
compression-tool run --recipe examples/mehrgroessen.json --file "Reise/See.jpg" --file "Studio/Porträt.jpg" --output "Website" --progress
```

Die Vorschau schreibt keine Bilder. Wer genau die angezeigten Namen verwenden oder den Lauf später fortsetzen möchte, speichert das JSON der Vorschau und startet `run --plan PLAN.json`. Ein gespeicherter Plan enthält die konkreten Zielpfade, Maße und Quellprüfsummen. Bei ZIPs nennt jedes Ergebnis Archiv und Eintrag. Eine Änderung an einem Eintrag wird beim Start an dessen Bilddaten erkannt. Bereits belegte Ziele werden übersprungen.

Mit `--include-source` lässt sich ein Ordner- oder ZIP-Auftrag auf einzelne Bilder beschränken. Die Option ist für jedes gewünschte Bild wiederholbar und gilt für `plan` und `run`. Beim Ordner den Pfad relativ zum Quellordner mit `/` angeben. Beim ZIP den vollständigen Eintragsnamen aus dem Archiv übernehmen, einschließlich eines vorhandenen übergeordneten Packordners. Die Vorschau meldet fehlende ausgewählte Bilder. Die ausgewählten Quellen behalten ihre reguläre Rezeptreihenfolge und werden für `{index}` ab eins nummeriert.

```sh
compression-tool plan --recipe examples/mehrgroessen.json --input "Mein Pack" --include-source "Audio/mute.png" --include-source "Video/mute.png" --output "Website"
compression-tool run --recipe examples/mehrgroessen.json --input "Mein Pack.zip" --include-source "Mein Pack/Audio/mute.png" --output "Website"
```

Bei einzelnen Bildern gibt jedes `--file` genau eine Quelle an. Die Reihenfolge bestimmt die laufende Rezeptnummer. Ein wiederholter Pfad zählt einmal. Im Variantenordner steht jedes Bild unter seinem Dateinamen. Für gleichnamige Bilder aus verschiedenen Ordnern kann das Rezept etwa `"name": "{index}_{name}"` verwenden. `{folder}` liefert den unmittelbaren Quellordner des jeweiligen Bilds. Bei `use_input_folder` können Bilder aus demselben Ordner dessen Zielbasis übernehmen. Bei Bildern aus verschiedenen Ordnern ist `--output` erforderlich.

Bei Ordnern und ZIPs bleiben relative Unterordner standardmäßig erhalten. Bei `"preserve_folders": false` liegen die Bilder direkt im jeweiligen Variantenordner. Verwenden zwei Quellen denselben Zielpfad, nennt die Vorschau beide Quellen und das gemeinsame Ziel. Ein im Quellordner liegender Ausgabeordner wird bei weiteren Läufen ausgelassen. Ist der Quellordner selbst als Ausgabeort gewählt, gilt das für die benannten Variantenordner.

Mit `"use_input_folder": true` kann `--output` entfallen. Bei einem Ordner dient dieser selbst als Zielbasis, bei einem ZIP der Ordner, in dem das Archiv liegt. Ein ausdrücklich angegebener Ausgabeordner hat Vorrang. Das folgende Rezept schreibt beispielsweise `Fotos/Reise/DSC.png` nach `Fotos/Komprimiert/Reise/DSC.png`, wenn der Aufruf `--input Fotos` verwendet.

```json
{
  "schema_version": 1,
  "use_input_folder": true,
  "skip_if_larger": true,
  "outputs": [{"folder": "Komprimiert"}]
}
```

`skip_if_larger` vergleicht die fertige Ausgabe in Bytes mit der einzelnen Quelldatei. Bei einem ZIP zählt die entpackte Größe des Bildeintrags. Kleinere und gleich große Ergebnisse werden gespeichert. Für ein größeres Ergebnis meldet der Bericht `status: "skipped"`, `reason: "larger_than_original"`, die Quellgröße in `plan.input_bytes` und die Größe der verworfenen Ausgabe in `output_bytes`. Die übrigen Varianten laufen weiter. Beide Rezeptoptionen sind standardmäßig ausgeschaltet. Jede Variante kann `skip_if_larger` überschreiben. In einem Auftrag mit `--job` gehört die Einstellung direkt zur jeweiligen Ausgabe. Die Vorschau zeigt die gewählte Regel, der Export ermittelt die tatsächliche Größe. [Referenztest für Ausgabeoptionen](../tests/integration/output_options_cli.py)

Dateien mit den Eingabe-Endungen PNG, JPEG, WebP, TIFF, HEIC/HEIF, JPEG XL, GIF und PSD werden rekursiv erfasst. Der Ordnerimport folgt keinen Verzeichnisverknüpfungen. Unterstützt werden unverschlüsselte ZIPs mit gespeicherten oder Deflate-komprimierten Bildern. Die Bilddateien werden direkt aus dem Archiv gelesen. Liegen alle Bilder unter einem einzigen obersten Ordner mit dem Namen des ZIPs ohne Endung, beginnt der relative Pfad darunter. Ordnerangaben im Rezept verwenden `/` zwischen den Namen.

Mit `name` lässt sich der Dateiname für das ganze Rezept oder eine einzelne Ausgabe vorgeben. Die Dateiendung ergänzt die CLI automatisch. Beim Muster `{name}_{original_width}x{original_height}_{width}x{height}` wird aus `motiv.png` beispielsweise `motiv_512x384_256x192.png`. Das optionale Feld `label` je Ausgabe gibt der Variante im Rezepteditor einen Anzeigenamen, etwa `Shop-Vorschau`. Der Export verwendet für den Zielpfad weiterhin `folder` und das Dateinamensmuster.

Rezepte mit `label` benötigen auch bei der Verarbeitung über CLI oder MCP eine Version mit Unterstützung für Variantennamen. Ältere Rezepte lassen sich direkt im neuen Editor öffnen.

| Baustein | Wert |
| --- | --- |
| `{name}`, `{folder}` | Ursprünglicher Name ohne Endung und unmittelbarer Quellordner. Bei Dateien auf oberster Ebene gilt der Name des Packs. |
| `{original_width}`, `{original_height}` | Sichtbare Breite und Höhe vor der Verarbeitung. |
| `{width}`, `{height}`, `{format}` | Sichtbare Zielmaße und Dateiendung der Ausgabe. |
| `{index}` | Nummer der Quelle ab eins. Bei einzelnen Bildern gilt die Auswahlreihenfolge, bei Ordnern und ZIPs die Sortierung nach relativem Pfad. Alle Größen derselben Quelle teilen sich die Nummer. |
| `{date}`, `{time}` | Datum als `JJJJ-MM-TT` und Zeit als `HH-MM-SS` in UTC, einmal während der Planung bestimmt. |
| `{batch_title}`, `{title}` | Im Rezept eingetragener Stapeltitel (`batch_title`) und Bildtitel des einzelnen Fotos. |
| `{capture_date}`, `{capture_time}` | Aufnahmedatum als `JJJJ-MM-TT` und Ortszeit der Kamera als `HH-MM-SS`. Ein im Foto gespeicherter Zeitzonenversatz verschiebt den Tag im Dateinamen nicht. |
| `{created_date}`, `{accessed_date}` | Erstellungsdatum und letzter Zugriff der Quelldatei als `JJJJ-MM-TT` in UTC. |
| `{size_bytes}`, `{size_kb}` | Größe der ursprünglichen Bilddatei als Zahl in Byte oder dezimalen Kilobyte (1 kB = 1.000 Byte). |
| `{size_auto}` | Größe mit Einheit, z. B. `999B`, `12.34kB` oder `1.5MB`. Die Einheit wechselt bei 1.000 und 1.000.000 Byte. Nachkommastellen mit Punkt erhalten den exakten Wert. |

Freitext und Trennzeichen können an jeder Stelle stehen. `{{` und `}}` ergeben geschriebene Klammern. [Reproduzierbarer Pack-Test](../tests/integration/recipe_cli.py)

Das Fotorezept erzeugt beispielsweise `Sommerreise_2024-02-29_Steg.jpg`. Bei fehlendem oder leerem Bildtitel setzt es für das zweite Foto `002` ein. Über `missing_title` lässt sich der Ersatz für den ganzen Stapel speichern. [Fotorezept zum Anpassen](../examples/fotonamen.json)

| Einstellung im Rezept | Ersatz für den Titel von `DSC_4822.jpg` |
| --- | --- |
| `{"use":"original_name"}` (Voreinstellung) | `DSC_4822` |
| `{"use":"text","text":"Foto"}` | `Foto` |
| `{"use":"index","digits":3}` | `002`, wenn es das zweite Foto im Stapel ist. Die Mindestanzahl an Stellen ist einstellbar. |

Die CLI liest den XMP-Bildtitel (`dc:title`, bevorzugt `x-default`), danach den EXIF-Windows-Titel (`XPTitle`) und die EXIF-Bildbeschreibung (`ImageDescription`). Für die Aufnahme gilt zuerst EXIF `DateTimeOriginal`, danach XMP `exif:DateTimeOriginal` und `photoshop:DateCreated`. Die Namensbildung verwendet die Metadaten der Eingabe auch bei einem Export, der diese Angaben entfernt. Bei widersprüchlichen XMP-Namensfeldern gilt die XMP-Konfliktregel der Ausgabe.

Fehlt ein angefordertes Aufnahmedatum oder enthält das Foto nur ein Datum, obwohl das Rezept auch eine Uhrzeit verlangt, meldet die Vorschau die betroffene Datei. Ebenso zeigt sie unzulässige Zeichen und doppelte Zielnamen vor dem Schreiben an. [Referenztest für Fotorezepte](../tests/integration/photo_recipe_cli.py)

Das Muster `{name}_{created_date}_{size_auto}` ergibt für eine am 8. Juni 2024 erstellte Datei mit 12.340 Byte beispielsweise `Steg_2024-06-08_12.34kB.jpg`. Beim Einlesen eines Ordners erfasst das Programm die Dateidaten vor dem ersten Bildzugriff. Ein gespeicherter Plan hält den angezeigten Namen auch dann fest, wenn das Betriebssystem den letzten Zugriff später aktualisiert. Ein neuer Rezeptlauf liest die dann geltenden Angaben.

Bei ZIPs zählt die Größe der entpackten Bilddatei. Für Datumsbausteine liest die CLI die NTFS- und Unix-Zeitfelder des jeweiligen Eintrags. Fehlt das verlangte Datum im Archiv oder im Dateisystem, nennt die Vorschau das betroffene Foto. Rezepte mit Größenangaben allein funktionieren auch ohne Zeitfelder. [Referenztest mit Ordner und ZIP](../tests/integration/file_recipe_cli.py) · [Zeitfelder im ZIP-Format](https://libzip.org/specifications/extrafld.txt)

### Drehen und Zuschneiden pro Ausgabe

Ein optionales `outputs[].resize.photo_edit` beschreibt die Bearbeitung vor der Skalierung. Der folgende Ausschnitt aus einer Rezeptvariante dreht um 90° im Uhrzeigersinn und übernimmt ein Rechteck von 640 × 400 Pixeln ab (80, 20) im gedrehten Bild.

```json
{"resize":{"size":{"mode":"original"},"photo_edit":{"rotation":90,"order":"rotate_then_crop","crop":{"x":80,"y":20,"width":640,"height":400}}}}
```

Erlaubte Drehungen sind 0, 90, 180 und 270 Grad. Ohne Drehangabe gilt 0. Ohne `crop` entfällt der Ausschnitt. Bei `crop_then_rotate` gelten die Koordinaten vor der Drehung, bei `rotate_then_crop` (Standard) danach. Die gespeicherte Bildausrichtung und ein aktivierter Serienzuschnitt gelten vor diesen Schritten. Der Plan prüft die Grenzen je Quelle. Die vorhandenen Format-, Qualitäts- und Metadatenregeln gelten auch hier. Ein MCP-Aufruf mit `plan_job` verwendet dieselben Rezeptfelder. [Pixel- und Schnittstellentest](../tests/integration/photo_edit.py)

### Gemeinsamer Zuschnitt für Icon-Serien

Der optionale Rezeptschritt `"series_crop": {"padding": 2}` gilt für die ausgewählten, aufeinander ausgerichteten statischen PNG-Master eines Auftrags. Sie müssen in sichtbarer Ausrichtung dieselben Abmessungen haben. Die Planung bildet das kleinste Rechteck, das über alle ausgewählten Master hinweg jeden Pixel mit Alpha größer null enthält. Das gilt auch für Alpha 1 von 65.535 und für Transparenz in Paletten. Ein deckender Master belegt mit seiner gesamten Fläche den Rahmen.

Alle bearbeiteten Varianten kopieren denselben Ausschnitt und erhalten auf jeder Seite den eingestellten transparenten Rand. Ein Motiv am äußeren Bildrand bekommt den vollen Rand. Die Einheit ist ein Quellpixel vor der anschließenden Skalierung. Bei `padding: 0` bleibt nur der gemeinsame Motivrahmen. Eine vollständig transparente Variante erhält denselben Rahmen und wird als leer ausgewiesen. Eine ausschließlich transparente Serie hat keinen Motivrahmen und wird bei der Planung gemeldet. Die normalen Grenzen für Rastergröße und RAM gelten auch für den Rand.

Unter `resize.series_crop` zeigt die Vorschau die linke obere Ecke (`x`, `y`) und die Größe (`width`, `height`) des Motivrahmens. `padding` gibt den Rand an, `empty` kennzeichnet ein vollständig transparentes Motiv. Die Felder `output_width` und `output_height` enthalten die fertigen Maße. Die Bildauswahl bestimmt den Rahmen vor den Bedingungen der einzelnen Ausgabevarianten. Eine Variante mit `copy_original` liefert eine bytegleiche Masterkopie. Der gleiche Rezeptschritt ist in der Windows-App, über die CLI und mit MCP `plan_job` nutzbar.

```powershell
compression-tool plan --recipe examples/icon-serienzuschnitt.json --input Icons.zip --output Lieferung
compression-tool run --recipe examples/icon-serienzuschnitt.json --input Icons.zip --output Lieferung
```

[Beispielrezept](../examples/icon-serienzuschnitt.json) · [Pixelprüfung für Ordner und ZIP](../tests/integration/series_crop.py)

### Bedingungen pro Rezeptvariante

Ein optionales Objekt `outputs[].when` prüft die Eigenschaften der jeweiligen Quelle vor der Ausgabeplanung. Alle eingetragenen Bedingungen müssen zutreffen. Ein Rezept ohne `when` verarbeitet weiterhin alle ausgewählten Quellen.

| Feld | Bedeutung |
|---|---|
| `source_formats` | Eines der angegebenen Quellformate muss passen, zum Beispiel `["png", "webp"]` oder `["psd"]`. Bei PSD beziehen sich Transparenz und Mindestmaße auf das gespeicherte Gesamtbild. |
| `transparency` | `transparent` verlangt mindestens ein tatsächlich ganz oder teilweise transparentes Pixel. `opaque` verlangt vollständig deckende Bildpunkte. Ein vorhandener Alphakanal kann vollständig deckend sein. |
| `min_width`, `min_height` | Mindestbreite und Mindesthöhe des dargestellten Originals in Pixeln. Beide Grenzen lassen sich einzeln setzen. Ein Bild, das die Mindestmaße genau erreicht, erfüllt die Bedingung. Bei einem gedrehten Foto gelten die sichtbaren Maße. |

Als Quellformat kannst du PNG, JPEG, WebP, TIFF, GIF, HEIC/HEIF, JPEG XL und PSD angeben. Bei GIF zählt Transparenz in jedem fertig zusammengesetzten Animationsbild. Die Transparenzprüfung für PNG und WebP unterstützt Einzelbilder, bei JPEG XL ganzzahliges Alpha bis 16 Bit. Ein nicht prüfbarer Bildtyp wird bei der Planung gemeldet.

Im Plan stehen die ausführbaren Varianten unter `inputs[].outputs`. Für eine entfallene Variante enthält `omitted_variants` die Quelle, gegebenenfalls den ZIP-Eintrag, den nullbasierten `variant_index`, den optionalen Variantennamen und die Begründungen in `reasons`. Der Abschlussbericht übernimmt diese Einträge. Treffen für eine Quelle keine Varianten zu, entstehen für sie weder Ausgaben noch Originalaktionen. [Beispielrezept](../examples/fotos-und-transparente-icons.json)

### Verbindliche Dateigröße je JPEG- oder WebP-Ausgabe

Das optionale Feld `max_bytes` legt eine positive Obergrenze in Byte fest. Für 500 kB sind das `500000`. Das Limit aktiviert die verlustbehaftete Neukodierung der Variante. `min_quality` begrenzt die Suche nach unten, `quality` nach oben. Ohne eigene Werte durchsucht die App bei JPEG den Bereich 1 bis 100 und bei WebP 0 bis 100. Stimmen beide Grenzen überein, prüft sie genau diese Stufe. Bei „Wie Quelle“ muss das tatsächliche Zielformat JPEG oder WebP sein. Größenmodus, Metadatenregeln und übrige Varianten lassen sich wie gewohnt wählen.

Die Suche beginnt bei der höchsten erlaubten Qualität und grenzt den Bereich anhand der gemessenen Dateigrößen ein. Der Export übernimmt die fertigen Bytes der höchsten **getesteten** Stufe, die das Limit einschließlich Metadaten einhält. Ein Ergebnis exakt am Limit ist zulässig. Da die Dateilänge zwischen Qualitätsstufen schwanken kann, ist die Suche keine vollständige Prüfung aller Stufen.

Im Bericht nennt `byte_limit` die Grenzen, die Anzahl der getesteten Stufen (`tested`), die kleinste gemessene Größe (`smallest_bytes`) mit zugehöriger Qualität und bei passendem Kandidaten `selected_quality`. Passt keiner, meldet die Zeile `status: "skipped"` und `reason: "byte_limit_unmet"`. Es entsteht für diese Variante keine Datei. Automatische Originalaktionen setzen weiterhin voraus, dass alle Varianten der Quelle geschrieben und geprüft wurden. [Beispielrezept](../examples/shopfoto-500kb.json)

### Bytegleiche Originaldatei mitliefern

Eine Variante mit `copy_original: true` übernimmt alle Bytes des Quellbildes einschließlich der Metadaten. Bei ZIP-Quellen zählt der entpackte Eintrag. Den Zielordner und das Namensmuster kannst du frei wählen. Die Dateiendung folgt der Quelle. `name` je Variante hat Vorrang vor dem gemeinsamen Muster, ohne beide Angaben gilt `{name}`.

```json
{
  "schema_version": 1,
  "name": "{name}_{width}",
  "outputs": [
    {"folder": "Master", "name": "{name}", "copy_original": true},
    {"folder": "Web", "format": "png", "resize": {"size": {"mode": "width", "width": 64}}}
  ]
}
```

In einer Kopiervariante entfallen `format`, `quality`, `preset` und `resize`. Ein gemeinsamer Copyright-Auftrag gilt für die bearbeiteten Varianten. Bei `--job` setzt du `copy_original` direkt im Ausgabeobjekt neben `destination`. Die Vorschau zeigt `operation: "copy_original"` und `source_sha256`. Nach einer erfolgreichen Kopie meldet der Export `status: "original_copied"`, `verified: true` und `output_sha256`. Dieser Hash stimmt mit `plan.source_sha256` überein. Bereits belegte Ziele werden als übersprungen gemeldet. [Beispiel mit vier Ausgaben](../examples/icon-katalog-original-und-kleingroessen.json) · [Test mit Ordner und ZIP](../tests/integration/copy_original_cli.py)

### Copyright im Fotostapel

Mit diesem Rezept behalten die Ausgaben das Format und die Abmessungen der Fotos. Es verarbeitet JPEG, statisches PNG und statisches WebP. Der Copyright-Vermerk gilt für alle ausgewählten Fotos.

```json
{
  "schema_version": 1,
  "copyright": { "value": "© Foto Müller", "mode": "fill_missing" },
  "outputs": [{}]
}
```

Das Beispiel als `copyright.json` speichern. Die Vorschau liest jedes Foto und zeigt je Ausgabe den bisherigen Wert (`before`), den geplanten Wert (`after`) und die Aktion (`added`, `unchanged` oder `replaced`). Ein fehlender Wert erscheint als `null`.

```sh
compression-tool plan --recipe copyright.json --input "Fotos" --output "Fotos mit Vermerk" > plan.json
compression-tool run --plan plan.json
```

Für ein ZIP den Archivpfad als `--input` angeben. Einzelbilder lassen sich mit wiederholtem `--file` auswählen. Die Standardregel `fill_missing` ergänzt leere Felder und übernimmt vorhandene Vermerke. Mit `replace` ersetzt der Export einen abweichenden Vermerk durch den Rezepttext. Widersprechen sich die Angaben eines Fotos in den verschiedenen Metadatenfeldern, meldet die Vorschau das betroffene Foto.

Der Bildkern berücksichtigt EXIF-Copyright, XMP-Rechte, bei PNG das Textfeld `Copyright` und bei JPEG ältere IPTC-IIM-Vermerke. Beim Schreiben eines Unicode-Vermerks in JPEG ergänzt er die XMP-Angabe für den Windows-Explorer. Ein unverändert übernommener Vermerk behält seine ursprüngliche Speicherung und damit die Anzeigemöglichkeiten des jeweiligen Fotoprogramms.

Die Vorschau nennt das betroffene Foto, wenn der neue Text für das JPEG-Metadatensegment zu lang ist oder Zeichen enthält, die der vorhandene IPTC-Zeichensatz nicht darstellen kann. Auch das Umschreiben eines Extended-XMP-Pakets oder unterschiedlich übersetzter XMP-Rechte kann sie für das jeweilige Foto ablehnen.

Beim reinen Metadatenexport bleiben die kodierten Bilddaten, Bildtitel, Aufnahmezeit und Farbprofile erhalten. Bei einem übernommenen Vermerk ist die Ausgabedatei bytegleich zur Quelle. Mit einer Größen- oder Formatvorgabe verwendet die Variante die normalen Exportregeln für Bilddaten und übrige Metadaten. Der Copyright-Vermerk aus der Vorschau gilt auch für diese Ausgabe. [Test mit 1.000 JPEGs](../tests/integration/copyright_cli.py) · [PNG-, WebP- und Variantentest](../tests/integration/copyright_formats_cli.py)

### Umgang mit Originaldateien

`original_action` steht im Rezept auf der obersten Ebene und bei einem `--job` in der jeweiligen Quelle unter `inputs`. Die Vorschau nennt die gewählte Aktion je Quelle. Alte Rezepte und Pläne verwenden automatisch `keep`.

| Wert | Verhalten nach dem Export aller Varianten der Quelle |
| --- | --- |
| `keep` | Das Original bleibt erhalten (Standard). |
| `replace` | Genau eine Variante hat den ursprünglichen Dateipfad als Ziel. Sie wird im Quellordner temporär gespeichert. Nach der Prüfung ersetzt sie das Original atomar. |
| `trash` | Das Original wird in den Papierkorb des Betriebssystems verschoben. Über den Papierkorb kann es wiederhergestellt werden. |
| `delete` | Die Quelldatei wird dauerhaft gelöscht. |

Dieses Rezept optimiert eine Aufnahme an ihrem ursprünglichen Pfad und schreibt zusätzlich eine Vorschau in den Unterordner `Web`. Beide Varianten entstehen aus der ursprünglichen Aufnahme.

```json
{
  "schema_version": 1,
  "use_input_folder": true,
  "original_action": "replace",
  "outputs": [
    {},
    {"folder": "Web", "resize": {"size": {"mode": "long_edge", "length": 800}}}
  ]
}
```

Vor der Aktion prüft der Kern die Originaldatei sowie die Größe und SHA-256-Prüfsumme jeder erzeugten Variante. Bei einem Fehler, einem belegten Ziel, einer zu großen oder fehlenden Variante bleibt das Original erhalten. Bereits erfolgreich an anderen Pfaden geschriebene Varianten bleiben nutzbar. Auch bei der Wiederaufnahme zählt ein schon belegtes Ziel als übersprungen. Die Aktion gilt pro Quelle. Bei Abbruch behält die aktuelle Quelle ihr Original, bereits abgeschlossene Quellen behalten ihr Ergebnis. Für Einträge aus ZIP-Archiven gilt `keep`.

Der Stapelbericht führt Ersetzen, Papierkorb und Löschen unter `original_actions` mit Quelle, Aktion, Status und Grund auf. `applied` bestätigt die Ausführung, `retained` meldet einen Abbruch oder unvollständige Ausgaben. `error` enthält den Fehler der Abschlussprüfung oder der Dateioperation. Für eine vorbereitete Ersatzdatei meldet der Fortschrittskanal `staged`. Der Schlussbericht nennt das endgültige Ergebnis. [Referenztest](../tests/integration/original_actions_cli.py)

### Formate bei Größenänderungen

| Format | Quelle | Ziel |
| --- | --- | --- |
| PNG | Statische Graustufen-, Graustufen-Alpha-, RGB- und RGBA-Bilder bis 16 Bit pro Kanal sowie Palettenbilder. | Quellen bis 8 Bit ergeben normalerweise RGB8 oder RGBA8, bei einem Graustufenprofil Grau8 oder Grau-Alpha8. Die optionale Palettensuche kann geeignete Zielbilder indiziert speichern. Bei 16 Bit bleiben Farbtiefe und Graustufen- bzw. RGB-Farbmodell erhalten. |
| JPEG | Statische 8-Bit-DCT-JPEGs in RGB, YCbCr oder Graustufen, mit regulärem JFIF ohne Vorschaubild, Adobe-Farbraumkennung oder ICC-Profil. | Erneute Kodierung mit explizitem `quality` von 1 bis 100. RGB wird mit 4:4:4 geschrieben, profiliertes Grau als einkanaliges JPEG. `fast` schreibt sequenziell, `thorough` progressiv. Alpha und transparenter Rand führen zu einem Planungsfehler. |
| WebP | Statische VP8- und VP8L-Bilder, auch mit RGB-ICC-Profil. | Ohne `quality` verlustfrei, mit `quality` von 0 bis 100 verlustbehaftet mit validiertem Alpha. |
| AVIF | Derzeit nur Ausgabe. | Statische 8-Bit-Bilder in RGB oder Grau, auf Wunsch mit Alpha. Ohne Qualitätsangabe ist die Ausgabe pixelgenau. Ein explizites `quality` von 0 bis 100 aktiviert den Qualitätsmodus. Alle Alphawerte bleiben in beiden Modi exakt. |
| HEIC/HEIF | HEVC-kodierte 8-Bit-SDR-Einzelbilder, auch aus Kacheln zusammengesetzte Fotos und Bilder mit unassoziiertem Alpha. | Statische 8-Bit-Bilder mit optionalem Alpha als `.heic` oder `.heif`. Standardmäßig pixelgenau. `quality` von 0 bis 100 wählt verlustbehaftete Farbkodierung. |
| JPEG XL | Aus einer JXL-Datei mit JPEG-Rekonstruktionsdaten lässt sich das vollständige JPEG wiederherstellen. | Verlustfreier Export als `.jxl` mit 8 oder 16 Bit je Kanal, ICC, optionalem Alpha, EXIF und XMP. |
| GIF | Einzelbilder und Animationen mit globalen oder lokalen Paletten, transparenten Teilbildern und Interlacing. | Statische und animierte GIFs mit vollständig transparenten oder deckenden Pixeln. Die Anzeigedauer jedes Einzelbilds und die Wiederholung werden übernommen. |
| PSD | Photoshop-Dateien mit gespeichertem Gesamtbild in RGB, 8 Bit pro Kanal. Das Gesamtbild kann in Originalgröße oder skaliert exportiert werden. | PSD dient als Quelle. Ohne ausdrückliche Formatwahl ergibt ein Rezept eine WebP-Datei. |
| TIFF | Klassische TIFF-Dateien mit einer Seite. Graustufen und RGB mit 8 oder 16 Bit pro Kanal und optionalem unassoziiertem Alpha. Zusammenhängende Kanäle, unter anderem unkomprimiert, Deflate oder LZW. | `.tif` und `.tiff` verwenden verlustfreies Deflate. `fast` und `thorough` wählen den Kompressionsaufwand. Farbtiefe, Transparenz und eingebettete ICC-Profile bleiben erhalten. |

Für einen Scan in Originalgröße genügt `compression-tool run "Scan.tif" "Scan.png"`. Sobald Quelle oder Ziel TIFF ist, verwendet auch ein Auftrag ohne `resize` die Bildkonvertierung mit 100 Prozent. Die sichtbare Ausrichtung wird in die Pixel übernommen. Wer Aufnahmedaten benötigt, kann XMP über `resize.metadata.xmp` wählen. Der Export speichert das Paket in TIFF-Tag 700. Eine vollständige EXIF-Übernahme bei TIFF ist offen. Fordert ein Auftrag sie beim Lesen von TIFF oder für vorhandene EXIF-Daten beim Schreiben von TIFF an, meldet die Vorschau die Einschränkung. Druckauflösung und anwendungsspezifische Tags werden bei der Konvertierung verworfen.

Mehrseitige Scans, Unterbilder, Photoshop-Ebenendaten, BigTIFF, CMYK, vormultipliziertes Alpha und getrennte Kanalebenen werden bei der Planung gemeldet. [TIFF-Referenztest](../tests/integration/tiff_cli.py)

Für AVIF in Originalgröße genügt `compression-tool run "Foto.png" "Foto.avif"`. Mit `--avif-lossy 85` wählt man die Qualität für einen kleineren Export. In JSON-Aufträgen funktioniert das mit `quality: 85` je AVIF-Ziel. Ohne diese Angabe verwendet RGB ein verlustfreies AV1-Bild in 4:4:4 mit Identitätsmatrix und vollem Wertebereich. Der Kern dekodiert jede Ausgabe vor dem Speichern und vergleicht bei verlustfreiem Export alle Pixelwerte. Im Qualitätsmodus prüft er die Alphawerte exakt. Eingebettete ICC-Profile sowie ausgewählte EXIF- und XMP-Daten werden zurückgelesen und verglichen. Mehr als 8 Bit pro Kanal und Achsen über 32.768 Pixel meldet bereits die Planung. [AVIF-Referenztest](../tests/integration/avif_cli.py)

Bilder ohne Farbprofil werden als sRGB interpretiert. Bei einem PNG mit sRGB-Kennzeichnung übernimmt die PNG-Ausgabe die Wiedergabeabsicht. JFIF-Dichteangaben werden beim Skalieren verworfen. Für EXIF und XMP gelten die Metadatenschalter der jeweiligen Ausgabe.

Bei PNG-zu-PNG-Skalierung bleibt die Pixeldichte aus `pHYs` samt Einheit erhalten. Dreht die sichtbare Ausrichtung die Bildachsen, tauschen auch die beiden Dichtewerte die Achsen. PNGs mit eigenständigem `gAMA` und ohne `cHRM` lassen sich als PNG skalieren. Die Glättung berücksichtigt den Gammawert, der im Ziel erhalten bleibt. [PNG-Spezifikation zu pHYs](https://www.w3.org/TR/png-3/#11pHYs)

Für die Skalierung eines 16-Bit-PNGs genügt ein gewöhnliches `resize`-Ziel mit der Endung `.png`. Der Plan erkennt die Farbtiefe automatisch. JPEG- und WebP-Ziele werden für diese Quellen bereits bei der Planung abgewiesen. PNG-Transparenzfarben (`tRNS`) werden mit allen 16 Bits verglichen und in einen Alphakanal aufgelöst. Ein transparenter Rand ergänzt bei Bedarf einen Alphakanal in derselben Farbtiefe. [PNG-Transparenzfarben](https://www.w3.org/TR/png-3/#11tRNS)

Je Quelle entstehen alle Größen aus demselben unveränderten dekodierten Bild. Quelldateien und die RGBA-Zielpuffer einer Größenänderung sind auf je 128 MiB begrenzt. Der RGBA-Eingabepuffer für eine PNG-Verkleinerung darf bei ausreichendem RAM größer sein. In einen 128-MiB-Zielpuffer passen bei RGBA16 mit acht Bytes pro Pixel bis zu 16.777.216 Pixel, darunter 4000 × 4000. Die Achsengrenze liegt bei 65.535 Pixeln für PNG, 65.500 Pixeln für JPEG und 16.383 Pixeln für WebP-Ausgaben. Zusätzlich begrenzt der Plan die Faltungszwischenfläche auf 256 MiB und berücksichtigt dabei die Arbeitspräzision. Linearisierte Pixel, Alphagewichtung und Codecs benötigen weitere Arbeitspuffer.

### HEIC-Eingabe

Für ein Foto in Originalgröße genügt `compression-tool run "Aufnahme.heic" "Aufnahme.avif"`. Für JPEG wählt man die Qualität ausdrücklich, etwa mit `compression-tool run "Aufnahme.heic" "Aufnahme.jpg" --jpeg-quality 92`. In einem Stapel entspricht das `quality: 92` am JPEG-Ziel. Skalieren und die Auswahl von EXIF und XMP funktionieren wie bei den übrigen Quellen.

Die sichtbare Ausrichtung kommt aus dem HEIF-Container. Ein zusätzlich gespeicherter EXIF- oder XMP-Drehhinweis wird beim Export auf 1 gesetzt, wenn der zugehörige Metadatenblock übernommen wird. Ein eingebettetes RGB-ICC-Profil begleitet die dekodierten Farbwerte. Ohne ICC rechnet der Leser unterstützte Farbkennzeichnungen wie Display P3 nach sRGB um. Die Planung meldet höhere Farbtiefen, HDR-Kennzeichnungen, zusätzliche Tiefen- oder HDR-Bilder, Sammlungen und Sequenzen. [HEIC-Referenztest](../tests/integration/heic_cli.py)

### Statische und animierte GIFs

```sh
compression-tool run "Grafik.png" "Grafik.gif"
compression-tool run "Foto.png" "Foto.gif" --gif-lossy 90
compression-tool plan "Animation.gif" "Kopie.gif"
```

Ein statisches GIF kann auch als PNG oder in einem anderen unterstützten Einzelformat ausgegeben werden. Für Animationen wählt man ein GIF-Ziel. Ein Größenauftrag erzeugt jede Variante direkt aus der Quelle. Für scharfe transparente Kanten eignet sich `nearest`. Erzeugt `smooth` halbtransparente Pixel, meldet der Plan die Einschränkung. GIF kann je Pixel nur deckend oder vollständig transparent speichern.

Der Export verwendet standardmäßig eine exakte Palette. Für neu berechnete Bilder stehen je Einzelbild 256 Einträge zur Verfügung, bei reservierter Transparenz bleiben 255 für deckende Farben. Ein statisches GIF kann unter vollständig transparenten Pixeln genau eine RGB-Farbe speichern. Wenn eine exakte Palette zu klein ist, kann man mit `--gif-lossy 90` oder `quality: 90` im Rezept eine Farbreduktion erlauben. Die Transparenzmaske bleibt exakt. Für GIFs in Originalgröße bleiben im verlustfreien Modus die ursprünglichen Teilbilder und Paletten erhalten. Dadurch können mehrere Teilbilder zusammen auch mehr als 256 sichtbare Farben darstellen.

Der Plan enthält unter `resize.gif_timing.delays_cs` die Anzeigedauer jedes Bildes in Hundertstelsekunden. `repeat` ist bei einmaligem Abspielen `null`, bei Endloswiederholung `0` und sonst die Anzahl zusätzlicher Durchläufe. Beim Skalieren wird jedes sichtbare Bild einschließlich der vorherigen Teilbilder und ihrer Löschregeln berechnet. Zwei gleich aussehende Einzelbilder behalten ihre getrennten Standzeiten. Der Kern prüft die fertige Bildfolge vor dem Schreiben. RGB-ICC-Profile werden übernommen, XMP auf Wunsch. Die Planung meldet vorhandene EXIF-Daten bei angeforderter Übernahme, nichtquadratische Pixel, interaktive GIFs und sichtbare Textblöcke als Einschränkungen. Für die gesamte Folge gelten höchstens 65.535 Einzelbilder und 1 GiB an aufsummierten RGBA-Bilddaten je Eingabe und Ausgabe. [GIF89a-Spezifikation](https://www.w3.org/Graphics/GIF/spec-gif89a.txt) · [Referenztest mit Pillow](../tests/integration/gif_cli.py)

### JPEG XL und JPEG-Archive

`compression-tool run Original.jpg Archiv.jxl` archiviert ein unterstütztes 8-Bit-DCT-JPEG in Originalgröße. Vor dem Speichern rekonstruiert der Kern die JPEG-Datei im Speicher und vergleicht jedes Byte mit der Quelle. `compression-tool run Archiv.jxl Original-zurueck.jpg` stellt das JPEG samt Metadaten, Kommentaren und ursprünglicher Kodierung wieder her. Der Bericht meldet `jpeg_reconstruction_verified` beziehungsweise `jpeg_reconstructed`. Auch Archive anderer Encoder lassen sich wiederherstellen, wenn sie die JPEG-Rekonstruktionsdaten enthalten.

Ein expliziter `resize`-Abschnitt im Auftrag erzeugt auch bei 100 Prozent ein neues JPEG-XL-Bild aus Pixeln. Für andere unterstützte Quellformate genügt in Originalgröße die Zielendung `.jxl`. Der Pixelmodus prüft die dekodierten Farb- und Alphawerte einschließlich der RGB-Werte unter vollständig transparenten Pixeln. ICC wird automatisch übernommen, EXIF und XMP gemäß den Metadatenschaltern. Auch große ICC-Profile mit langen Folgen von Nullbytes bleiben bytegenau erhalten. Bei Bedarf verwendet der Export für das Profil eine weniger dichte Kodierung. Das gilt auch für JPEG-Archive. [Referenztest mit externem Decoder](../tests/integration/jxl_cli.py)

### HEIC-Ausgabe

```sh
compression-tool run "Foto.png" "Foto.heic"
compression-tool run "Foto.png" "Foto-klein.heic" --heic-lossy 85
```

Ohne Qualitätsangabe vergleicht die CLI vor dem Speichern jeden dekodierten Kanalwert mit dem Ergebnis der gewählten Größenänderung. Das schließt Farben unter vollständig transparenten Pixeln ein. Die Qualitätswahl im zweiten Beispiel entspricht `quality: 85` am HEIC-Ziel eines JSON-Auftrags. Ein vorhandener Alphakanal wird bei jeder Qualitätsstufe verlustfrei kodiert, auch wenn alle Pixel deckend sind.

Für RGB verwendet der Export HEVC mit voller Farbauflösung (4:4:4, Identitätsmatrix) und der Dateikennung `heix`. Ein Bildbetrachter braucht dafür einen Decoder mit HEVC Range Extensions. Profilierte Graustufen bleiben einkanalig. Der Export erhält eingebettete ICC-Profile und übernimmt EXIF und XMP gemäß den Schaltern im Rezept. Bei 16-Bit-Quellen nennt der Plan PNG, TIFF und JPEG XL als Ziele für die volle Farbtiefe. [HEIF-Dateikennungen](https://nokiatech.github.io/heif/technical.html) · [Unabhängiger Exporttest](../tests/integration/heic_export_cli.py)

### ICC beim Skalieren

Der Bildkern liest ICC-v2- und ICC-v4-Profile passend zu RGB- oder Graustufenquellen. Little CMS ist statisch eingebunden. Profile müssen sich relativ farbmetrisch in den Profilverbindungsraum transformieren lassen. Für geglättete Größenänderungen mit Farbtabellen wird zusätzlich die Rückrichtung benötigt. Ein reines Eingabeprofil lässt sich mit `nearest` verwenden. Unlesbare Profile, widersprüchliche PNG-Kennzeichnungen, fehlende JPEG-Profilteile und Farbmodelle, die den Bildkanälen widersprechen, meldet die Vorprüfung. [Little CMS](https://www.littlecms.com/)

Bei Matrixprofilen linearisieren `smooth` und `lanczos3` die Kanäle mit den Tonwertkurven des eingebetteten Profils. Bei Profilen mit Farbtabellen filtert der Kern in CIE XYZ mit D50-Weißpunkt und rechnet zurück ins Quellprofil. Die Filterung gewichtet Farben mit Alpha. Alphawerte selbst durchlaufen keine Farbtransformation. Jeder Gleitkomma-Arbeitspuffer für die ICC-Filterung ist auf 256 MiB begrenzt.

Der Plan und der Bericht nennen für jede profilierte Ausgabe unter `resize.icc_action` die Behandlung des Profils.

| Wert | Auswirkung |
| --- | --- |
| `preserve` | PNG und JPEG erhalten die ursprünglichen ICC-Bytes. Das gilt auch für RGB-Ausgaben nach WebP. PNG schreibt das Profil in iCCP, JPEG verteilt es bei Bedarf auf mehrere APP2-Segmente und WebP schreibt ICCP. Die Ausgabeprüfung vergleicht das eingebettete Profil mit der Quelle. |
| `gray_to_srgb` | Für ein WebP-Ziel wandelt Little CMS die fertig skalierten profilierten Grauwerte nach sRGB um. WebP verwendet sRGB als Standardfarbraum. Alpha wird in den RGB-Export übernommen. |

Die Regeln für Zielqualität und Farbtiefe gelten zusätzlich. Für profilierte 16-Bit-PNGs stehen PNG, TIFF und JPEG XL als Skalierungsziele zur Verfügung. [WebP-Farbraum](https://developers.google.com/speed/webp/docs/riff_container#color_profile)

### EXIF beim Skalieren

Für jedes Ziel mit `resize` liest der Kern die Orientierung des Hauptbildes aus PNG-eXIf, JPEG-APP1 oder WebP-EXIF. Er dreht oder spiegelt vollständige Pixel vor dem Skalieren. Bei den Orientierungen 5 bis 8 tauschen Breite und Höhe die Achsen. Ein mit 48 × 32 Pixeln gespeichertes JPEG mit Orientierung 6 hat daher sichtbare Maße von 32 × 48 Pixeln. Mit Zielbreite 16 entsteht ein 16 × 24 Pixel großes Bild. Sämtliche Größenmodi einschließlich Beschnitt und transparentem Rand arbeiten in diesen sichtbaren Koordinaten. [TIFF 6.0, Tag 274](https://www.itu.int/itudoc/itu-t/com16/tiff-fx/docs/tiff6.pdf)

Die Ausgabepixel stehen aufrecht. Die Voreinstellung lässt EXIF und XMP weg. ICC-Profil, Farbtiefe und Alpha folgen den jeweiligen Formatregeln. Bei Aufträgen zur Optimierung in Originalgröße bleibt der vorhandene EXIF-Block erhalten.

Die Orientierung des Hauptbildes in EXIF (IFD0) hat Vorrang. Fehlt dieser Eintrag, verwendet der Kern die TIFF-Orientierung aus XMP, andernfalls den Standardwert 1, wenn beide Angaben fehlen. Die Orientierung eines Vorschaubilds gilt nur für die Vorschau. `resize.exif_orientation` nennt den EXIF-Wert (Standardwert 1 bei vorhandenem EXIF ohne Eintrag). Bei vorhandenem XMP-Drehhinweis zeigen `resize.xmp_orientation` und `resize.applied_orientation` den XMP-Wert und die tatsächlich verwendete Orientierung. Die Quellmaße in Plan und Bericht beziehen sich auf die sichtbare Ausrichtung. [TIFF-Eigenschaften in XMP](https://developer.adobe.com/xmp/docs/xmp-namespaces/tiff/)

### Metadaten je Skalierungsziel

Dieses Ausgabeziel übernimmt EXIF und XMP in eine WebP-Datei. Für eine Webversion mit Bildbeschreibung und ohne Kamera-EXIF genügt `"metadata": {"xmp": true}`. Fehlende Schalter haben den Wert `false`.

```json
{
  "destination": "export/aufnahme.webp",
  "resize": {
    "size": {"mode": "width", "width": 1200},
    "metadata": {"exif": true, "xmp": true}
  }
}
```

Bei gewählter Übernahme nennt `resize.metadata_output` im Plan die tatsächlich verfügbaren Blöcke. Fehlende Metadaten werden auch bei aktivem Schalter ausgelassen. Die CLI liest die kodierten Metadaten zur Prüfung zurück, bevor sie die Datei veröffentlicht.

| Block | Übernahme beim Formatwechsel |
| --- | --- |
| EXIF | PNG-eXIf, JPEG-APP1 und WebP-EXIF transportieren den TIFF-Block. Ein vorhandener Orientierungseintrag in IFD0 wird auf 1 gesetzt. Vorhandene Felder für Breite und Höhe in IFD0 sowie PixelXDimension und PixelYDimension im EXIF-Unterverzeichnis erhalten die Ausgabemaße. Kameradaten, Aufnahmezeit und private Felder bleiben erhalten. Werte, auf die ein TIFF-Offset verweist, behalten ihre Position. Der Verweis auf die ursprüngliche Vorschau (IFD1) entfällt, da sie einen anderen Ausschnitt zeigen kann. Ihre Bytes können im EXIF-Block verbleiben. |
| XMP | PNG liest komprimiertes oder unkomprimiertes iTXt mit dem Schlüssel `XML:com.adobe.xmp` und schreibt unkomprimiertes iTXt. JPEG verwendet Standard-XMP und bei Bedarf Adobe Extended XMP in APP1. WebP verwendet den XMP-Chunk. Der Kern normalisiert vorhandene TIFF-Orientierungs- und Bildmaßfelder sowie die EXIF-Pixelmaße der Bildbeschreibung. Andere Inhalte einschließlich Namen, Rechteangaben, Sprachvarianten und eigener Namensräume behält das Paket. [PNG-Textmetadaten](https://www.w3.org/TR/png-3/#11keywords) |

Die Planung prüft das zusammengeführte UTF-8-XMP bis 8 MiB mit bis zu 250.000 XML-Knoten. Sie meldet beschädigte Verzeichnisse und ungültige Drehhinweise. JPEG-EXIF muss einschließlich Kennung in ein APP1-Segment mit höchstens 65.533 Nutzbytes passen.

#### XMP in EXIF-Tag 700

Enthält das TIFF-Hauptverzeichnis (IFD0) ein UTF-8-Paket in Tag 700 vom Typ `BYTE` oder `UNDEFINED`, steuert `resize.metadata.xmp` dessen Übernahme. Ein gewähltes Ziel erhält das Paket im XMP-Feld seines Bildformats. Bei gewählter EXIF-Übernahme entfernt der Kern den Tag und seine Paketbytes aus dem TIFF-Block. War Tag 700 der einzige Eintrag, entfällt der leere EXIF-Block. [Adobe XMP Specification, Part 3, Abschnitt 1.1.6](https://developer.adobe.com/xmp/docs/xmp-specifications/)

Enthält die Quelle beide Pakete, gleicht die CLI die Angaben vor der Anpassung von Drehhinweis und Bildmaßen ab. Eine Eigenschaft wird durch RDF-Subjekt (`rdf:about`), Namensraum-URI und lokalen Feldnamen bestimmt. Abweichende XML-Präfixe, Attribut- und Elementschreibweisen sowie die Reihenfolge der Felder sind dabei gleichwertig. Relative RDF-Verweise werden anhand von `xml:base` aufgelöst. Ein JPEG-Eingang mit Adobe Extended XMP liefert zunächst das vollständige XMP des Bildformats. [XMP-Datenmodell und RDF-Schreibweisen](https://developer.adobe.com/xmp/docs/xmp-specifications/)

| Inhalt desselben Feldes | Zusammenführung bei der Voreinstellung `error` |
| --- | --- |
| Text oder URI | Gleiche Werte erscheinen einmal. Widersprüche meldet die Planung mit Feldname und Wertauszügen. Text und URI sind unterschiedliche Werttypen. |
| Struktur oder qualifizierter Wert | Fehlende Unterfelder und Qualifikatoren werden ergänzt. Abweichende Angaben im selben Unterfeld lösen einen Konflikt aus. |
| Sprachalternativen, etwa `dc:title` | Jede Sprache erhält ihren eigenen Eintrag. Sprachkennungen werden ohne Beachtung der Großschreibung verglichen. Ein Widerspruch nennt die betroffene Sprache. |
| Ungeordnete Liste (`rdf:Bag`), etwa Stichwörter | Alle Einträge werden übernommen. Bei Wiederholungen gilt je Wert die höhere Anzahl aus den beiden Paketen. |
| Geordnete Liste (`rdf:Seq`), etwa Autoren, und Alternativen ohne Sprachschlüssel | Inhalt, Reihenfolge und Länge müssen übereinstimmen. Die Fehlermeldung nennt die erste abweichende Position oder die unterschiedlichen Längen. |

Mit `resize.metadata.xmp_conflict` wählt jedes Ziel seine Regel. `error` ist die Voreinstellung und meldet einen Konflikt bei der Planung. `prefer_native` übernimmt bei einem Widerspruch den Wert aus dem XMP-Feld des Bildformats, `prefer_tag_700` den Wert aus dem TIFF-Tag 700. Beide Regeln erhalten ergänzende Angaben aus beiden Quellen. Bei einer Übersetzung entscheidet der Vorrang für die betroffene Sprache, bei einer Struktur für das betroffene Unterfeld. Eine widersprüchliche geordnete Liste wird als Ganzes aus der bevorzugten Quelle übernommen. Ist nur ein Paket vorhanden, verwendet die CLI dieses.

Dieser Auftrag erzeugt zwei gleich große Exporte desselben Originals und wählt für jeden eine andere XMP-Quelle bei Konflikten.

```json
{
  "schema_version": 1,
  "inputs": [{
    "source": "aufnahme.jpg",
    "outputs": [
      {"destination": "bildformat.webp", "resize": {"size": {"mode": "box", "width": 600, "height": 600, "fit": "pad"}, "metadata": {"xmp": true, "xmp_conflict": "prefer_native"}}},
      {"destination": "tag-700.webp", "resize": {"size": {"mode": "box", "width": 600, "height": 600, "fit": "pad"}, "metadata": {"xmp": true, "xmp_conflict": "prefer_tag_700"}}}
    ]
  }]
}
```

Bei gewählter XMP-Übernahme nennt `resize.xmp_conflicts_resolved` in Plan und Bericht die Anzahl der durch Vorrang entschiedenen RDF-Wertkonflikte, sobald mindestens einer vorliegt. Eine Liste zählt als ein Wert. Die Drehung richtet sich zuerst nach einem vorhandenen EXIF-Hauptbild-Drehhinweis. Fehlt er, entscheidet bei widersprüchlichen XMP-Drehhinweisen die Regel des jeweiligen Ziels, auch bei abgeschalteter XMP-Übernahme. Mit `error` erfordert diese Drehung eindeutige XMP-Angaben. Der Plan weist die daraus berechneten sichtbaren Quellmaße und Zielmaße aus.

Die Vorrangwahl gilt für Widersprüche zwischen den beiden Quellen. Fehler beim Lesen oder Zusammenführen, etwa fehlerhaftes XML, widersprüchliche Angaben innerhalb eines der zu vergleichenden Pakete oder eine Überschreitung der 8-MiB-Grenze, meldet die CLI weiterhin. Für die Zusammenführung verschiedener Pakete unterstützt sie XMP-Bildbeschreibungen in RDF/XML mit bis zu 63 verschachtelten Elementebenen. Nicht unterstützte RDF-Konstrukte, etwa dokumentlokale Blank-Node-Verweise über `rdf:nodeID`, führen bei gewählter XMP-Übernahme zu einer Fehlermeldung.

Beim Entfernen eines Pakets am Blockende wird der EXIF-Block kürzer. Liegen weitere Daten dahinter, überschreibt der Kern die Paketbytes mit Nullen, damit vorhandene Offsets etwa zu Herstellerdaten gültig bleiben. Übersteigt der verbleibende EXIF-Block die JPEG-Segmentgrenze, meldet die Planung das bei gewählter EXIF-Übernahme.

#### XMP-Konfliktbericht

Für jedes Ziel mit aufgelösten Feldkonflikten enthält der Plan `resize.xmp_conflicts`. Im Laufbericht steht dieselbe Liste unter `outputs[].plan.resize.xmp_conflicts`. Im folgenden Eintrag gewinnt für den deutschen Titel der Wert aus EXIF-Tag 700.

```json
{
  "subject": "",
  "path": ["{http://purl.org/dc/elements/1.1/}title"],
  "language": "de",
  "native": {"literal": {"text": "Küste"}},
  "tag_700": {"literal": {"text": "Hafen"}},
  "selected_source": "tag_700",
  "selected_value": {"literal": {"text": "Hafen"}}
}
```

`subject` bezeichnet die RDF-Bildbeschreibung. Jeder Schritt in `path` enthält den Namensraum und den lokalen Feldnamen. Bei qualifizierten Werten kann der Pfad bis zu `rdf:value` reichen. `language` bezeichnet bei Sprachalternativen die betroffene Übersetzung. Beide Quellwerte erscheinen vollständig als RDF-Werte. Text kann Sprache, Leerraumbehandlung und Datentyp tragen. Relative Verweise werden anhand der XML-Basis aufgelöst. URI, Struktur und Listen haben eigene JSON-Schlüssel. Bei einer geordneten Liste bleiben alle Einträge in ihrer Reihenfolge sichtbar.

Bei einem Konflikt um Ausrichtung oder Bildmaße zeigt `selected_value` den gewählten Quellwert. `normalized_text` nennt den Wert für die Zieldatei, etwa `"1"` nach einer Drehung oder `"600"` für die neue Breite. Bei zwei verschiedenen XMP-Drehhinweisen zeigt `resize.xmp_orientation_conflict` beide Zahlen, auch wenn das Ziel XMP entfernt. `resize.applied_orientation` gibt die angewandte Ausrichtung an.

Blockiert die Regel `error` ein Ziel, prüfen `plan --job` und `run --job` auch die weiteren Ziele und Quellen. Die Fehlerantwort führt die betroffenen Ziele in Auftragsreihenfolge unter `blocked_outputs` auf. Jeder Eintrag enthält den absoluten Quellpfad `source`, den absoluten Zielpfad `destination` und die Ursache in `message`. Bei gewählter XMP-Übernahme listet `xmp_conflicts` alle widersprüchlichen RDF-Felder der beiden gültigen Pakete für dieses Ziel. `selected_source` und `selected_value` sind dann `null`. Blockiert allein die sichtbare Ausrichtung ein Ziel ohne XMP-Übernahme, enthält sein Eintrag `xmp_orientation_conflict` mit beiden Drehhinweisen und eine leere Liste `xmp_conflicts`.

Andere Hindernisse wie eine fehlende Quelle oder ein ungeeignetes Zielformat stehen mit ihrer Ursache beim jeweiligen Ziel. Die bisherigen Felder auf oberster Ebene beschreiben weiterhin den ersten Fehler. Ist das ein XMP-Konflikt, lassen sich daher auch `destination` und `xmp_conflicts` wie bisher auslesen. Bei blockierter Planung schreibt der Auftrag keine Bilddateien. Fehler am Auftrag selbst, etwa doppelte Zielpfade, meldet die CLI vor der Einzelprüfung.

Ältere gespeicherte Pläne mit Konfliktanzahl lassen sich weiter ausführen. Der Lauf ergänzt die Details aus der geprüften Quelldatei.

#### Adobe Extended XMP

Mit `resize.metadata.xmp` übernimmt jedes Ziel die Eigenschaften des gesamten Pakets. Ein JPEG-Ziel schreibt bis 65.502 Byte Standard-XMP. Bei größeren Paketen entfernt der Kern zuerst äußere Füllzeichen. Reicht der Platz weiterhin nicht, verschiebt er die größten vollständigen RDF-Eigenschaften in das Erweiterungspaket. Listen, Sprachvarianten und strukturierte Werte bleiben dabei zusammen. Das Standardpaket erhält die Kennung `xmpNote:HasExtendedXMP`. Bei einer einzelnen sehr großen Eigenschaft kann der Verweis allein im Standardpaket stehen. Programme mit Extended-XMP-Unterstützung lesen beide Teile. [Adobe XMP Specification, Part 3, Abschnitt 1.1.3.1](https://developer.adobe.com/xmp/docs/xmp-specifications/)

Beim Einlesen ordnet der Kern die JPEG-Segmente nach Byteoffset, prüft ihre Gesamtlänge und vergleicht den MD5-Wert der zusammengesetzten Daten mit der Kennung im Standardpaket. Lücken, Überlappungen, widersprüchliche Verweise und dieselbe Eigenschaft desselben RDF-Subjekts in beiden Teilpaketen führen zu einem Planungsfehler. Ein PNG- oder WebP-Ziel speichert ein gemeinsames XMP-Paket. Der JPEG-Verweis entfällt beim Zusammenführen. Die bestehende Ausrichtungsregel gilt auch für Drehhinweise in der Erweiterung.

### Plan und Bericht

Der Stapelplan enthält `schema_version` und `inputs`. Jede Quelle hat eine Liste `outputs` mit Einzelplänen. Die Pläne speichern die absoluten Pfade, den Quellhash sowie unter `resize` die Einstellungen und die berechneten Zielmaße. Bei einer Originalaktion hält `original_output_count` die erwartete Variantenzahl fest. Jeder Zielpfad muss eindeutig sein. Eine Stapelquelle darf ausschließlich bei `replace` als Ziel ihrer eigenen Ersatzvariante dienen. Ein Planungsfehler schreibt keine Ausgaben.

Der Stapelbericht enthält `schema_version`, `status` und eine flache Liste `outputs` in Auftragsreihenfolge. Bei `completed` wurden alle Ziele geschrieben oder regulär übersprungen und alle angeforderten Originalaktionen ausgeführt. Bei `partial` oder `error` gilt Exitcode 1. Ausgabefehler enthalten ihren `plan` und eine `message`. Andere Ziele werden weiter verarbeitet und erfolgreiche Dateien bleiben erhalten. Ein älterer Einzelplan wird weiterhin mit `run --plan` ausgeführt.

Ein erfolgreich verarbeitetes Größenziel hat den Status `resized`. `resize_result` nennt Ein- und Ausgabeformat, Ein- und Ausgabemaße, `output_bit_depth` in Bit pro Kanal sowie `dimensions_changed`. `compression` nennt unabhängig davon Codec und Kodiermodus. `plan.input_bytes` und `output_bytes` zeigen beide Dateigrößen. Bei diesen Aufträgen bleibt `saved_bytes` leer, weil sich die Bildmaße oder die Kodierung ändern können.

Jede tatsächlich geschriebene Ausgabe enthält außerdem `size_change`. Darin ist `delta_bytes` die Ausgangsgröße minus Eingangsgröße. `delta_percent` bezieht diese Differenz auf die Eingangsgröße. Bei einer Ausgabe von 750 Byte aus 1.000 Byte sind die Werte −250 und −25. Übersprungene, fehlgeschlagene und abgebrochene Ausgaben haben kein `size_change`. Bei `larger_than_original` steht die Größe des verworfenen Kandidaten weiterhin in `output_bytes`.

Im Bericht eines ausgeführten Stapels enthält `size_totals` die Felder `input_bytes`, `output_bytes`, `delta_bytes` und `delta_percent`. Nur Quellen mit mindestens einer geschriebenen Variante gehen in die Eingangsgröße ein. Jede dieser Quellen zählt einmal, bei ZIPs mit dem jeweiligen Archiveintrag und seiner entpackten Dateigröße. Die Ausgangsgröße ist die Summe aller geschriebenen Varianten. Sind alle Ausgaben übersprungen oder fehlgeschlagen, stehen die Bytewerte auf 0 und `delta_percent` auf `null`. [Referenztest](../tests/integration/output_options_cli.py)

### Fortschritt, Abbruch und Wiederaufnahme

Mit einem gespeicherten Plan lässt sich ein unterbrochener Lauf mit denselben Quellen, Einstellungen und Zielpfaden fortsetzen.

```sh
compression-tool plan --job auftrag.json > plan.json
compression-tool run --plan plan.json --progress > bericht.json
```

Bei Bildstapeln kannst du `--progress` mit `run --job`, `run --recipe` und `run --plan` verwenden. Die Standardfehlerausgabe (`stderr`) meldet je begonnener Ausgabe eine JSON-Zeile mit `status: "started"` und danach eine mit dem Ergebnisstatus, etwa `resized`, `skipped` oder `error`. Jede Zeile enthält `schema_version`, die laufende Nummer `index` (beginnend bei 1), die Gesamtzahl `total` und die absoluten Pfade `source` und `destination`. Den Abschlussbericht erhältst du getrennt auf `stdout`, im Beispiel als `bericht.json`.

Strg+C fordert den Abbruch an. Die aktive Ausgabe durchläuft noch Kodierung, Prüfung und Veröffentlichung oder meldet ihren Fehler. Sobald ausstehende Ausgaben wegen des Abbruchs entfallen, lautet der Gesamtstatus `cancelled` und der Exitcode ist 130. Jeder ausstehende Eintrag enthält seinen `plan` und `status: "cancelled"`. Abgeschlossene Einträge behalten ihren tatsächlichen Status. Wenn die letzte Ausgabe bereits läuft und alle Ziele einen Ergebnisstatus erreichen, gilt der reguläre Abschlussstatus. Erkennt `run --job` den Abbruch bereits bei der Planung, enthält der Bericht `phase: "planning"` und eine leere Liste `outputs`.

Zum Fortsetzen denselben `run --plan`-Befehl erneut ausführen. Der Kern prüft den Quellhash und überspringt belegte Ziele. Das gilt auch für eine Zieldatei, die jemand zwischen den Läufen angelegt hat. Ist eine Quelle schon bei der Planung beschädigt, endet die Vorprüfung vor dem ersten Schreibvorgang. Ändert sich eine Quelle erst nach dem Speichern des Plans, erhalten ihre Ausgaben beim Lauf einen Fehler. Die übrigen Quellen werden verarbeitet. Sobald die ursprünglichen Quellbytes wieder vorliegen, lässt sich derselbe Plan erneut verwenden.
