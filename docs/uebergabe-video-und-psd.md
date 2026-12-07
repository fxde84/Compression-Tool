# Web-Export für OBS-Aufnahmen und Photoshop-Dateien

Entwicklungsübergabe vom 7. Dezember 2026 auf Basis von `0a632e5`. Der Nutzer möchte OBS-Aufnahmen für Web-Uploads verkleinern und Photoshop-Dateien direkt als WebP ausgeben. Vorbereitet sind zwei lokal ausgeführte Codecproben und die folgenden Arbeitspakete. Profile, unterstützte Teilmengen und Reihenfolge sind Vorschläge für die Umsetzung.

## 1. Erster Auftrag für den Technik-Chat

Beginne mit einem vollständigen lokalen Export einer OBS-Aufnahme. Der Nutzer zieht einen Clip hinein, sieht Laufzeit, Bildmaße und Tonspuren, wählt **MP4 für Web und Social Media** und erhält eine separat gespeicherte Datei mit Größenvergleich. Auflösung und Bildrate der unterstützten Quelle sind der Ausgangspunkt. Eine Verkleinerung der Bildmaße wählt der Nutzer ausdrücklich. Die Wahl des Web-Profils macht die verlustbehaftete Neukodierung sichtbar.

| Arbeitspaket | Lieferbares Ergebnis |
| --- | --- |
| 1. Video mit MP4-Ausgabe | MP4 einschließlich regulär beendeter OBS-Hybrid-MP4 sowie MKV untersuchen. Für den ersten durchgehenden Test H.264 in SDR mit AAC verwenden. Ausgabe als H.264 mit 8 Bit, 4:2:0 und AAC, MP4 mit Faststart für frühe Browserwiedergabe. Bei stummen Quellen eine stumme Ausgabe erlauben. |
| 2. Zweites Profil und Stapel | **WebM für die Website** mit VP9 und Opus. Plan, Fortschritt, Abbruch, Konfliktbehandlung und Größenbericht gelten für beide Profile und mehrere Quellen. Das Rezept beschreibt die gewünschte Tonspur. Fehlt sie in einem Clip, meldet der Plan den betroffenen Clip. |
| 3. PSD als Bildquelle | Dokument mit gespeichertem Gesamtbild auswählen und als WebP in Originalgröße oder einer gewählten Bildvariante ausgeben. Die bestehende grafische Bildvorschau sowie verlustfreie WebP-Ausgabe und optionale Größenlimits wiederverwenden. |

Beim ersten Videoexport zeigt die Spurwahl vorhandene Namen, Sprachangaben und Spurnummern. Bei mehreren Tonspuren wählt der Nutzer beispielsweise die fertige Mischung. Die Vorschau nennt die konkrete Spur je Quelle. Zusätzliche Video-, Ton- und Untertitelspuren, die das Profil auslässt, sind vor dem Start sichtbar. HEVC-, AV1-, HDR- und variable Bildraten können in OBS-Projekten vorkommen. Für jede Kombination erst nach einem eigenen Test Unterstützung ausweisen, sonst den Grund im Plan nennen. Ein hartes Uploadlimit für Videos ist eine spätere Erweiterung. Die tatsächliche Größe steht nach dem Kodieren fest. [OBS Hybrid MP4](https://obsproject.com/kb/hybrid-mp4) · [Web-Codecs und Container](https://developer.mozilla.org/en-US/docs/Web/API/WebCodecs_API/Codec_selection)

## 2. Einbau im vorhandenen Projekt

- **Videoquelle früh erkennen.** Der Bildkern liest bei der Planung jede Quelle vollständig in den Speicher und begrenzt sie auf 128 MiB. Video über einen eigenen dateibasierten Pfad untersuchen. FFprobe liest Streamdaten, FFmpeg verarbeitet die Datei fortlaufend. Auch den Fingerabdruck der Quelle blockweise berechnen und vor dem Lauf prüfen. Externe Prozesse erhalten lokalisierte Dateipfade als einzelne Argumente. Quellen und Ziele aus MCP durchlaufen die vorhandene Pfadfreigabe. [Bildquelle](../crates/core/src/lib.rs) · [Planung und Ausführung](../crates/core/src/job.rs) · [MCP-Pfadprüfung](../apps/mcp/src/access.rs) · [FFprobe](https://ffmpeg.org/ffprobe.html)
- **Einen gemeinsamen Vertrag für Desktop, CLI und MCP verwenden.** Videopläne eindeutig als solche kennzeichnen und versionieren. Im Plan Quelle, gewählten Video- und Audiostream, Codecprofil, Zielmaße, Zielpfad und Konflikte ausweisen. Im Ergebnis Ist-Codecs, Laufzeit, Maße, Bytezahlen und Status berichten. Bestehende v1-Bildrezepte und gespeicherte Bildpläne weiter einlesen. Quelle im Desktop vor der bildspezifischen Vorschau klassifizieren und verfügbare Profile über die Fähigkeiten des ausführenden Rechners melden. [CLI und gespeicherte Pläne](../apps/cli/src/main.rs) · [Desktop](../apps/desktop/src-tauri/src/desktop.rs) · [MCP-Aufträge](../apps/mcp/src/jobs.rs) · [Fähigkeiten](../crates/core/src/capabilities.rs)
- **Ausgaben zuverlässig abschließen.** Neben dem Ziel temporär kodieren. Nach Encoder-Erfolg Container, gewählte Streams, Laufzeit und Maße prüfen und das Ergebnis erst dann unter dem vorgesehenen Namen veröffentlichen. Vorhandene Ziele standardmäßig überspringen, Eingaben behalten und Namenskollisionen wie `clip.mkv` und `clip.mp4` im Plan anzeigen. Beim Abbruch den laufenden Kindprozess beenden und die temporäre Ausgabe entfernen. Bereits fertige Dateien bleiben im Bericht. [Bestehende Ausgaberegeln](../uebergabe-bildkompression.md)
- **Videowerkzeuge ausliefern.** Der Test nutzt lokal installierte Programme. Vor Auslieferung für Windows und Linux den konkreten FFmpeg-/FFprobe-Build, die aktivierten Encoder, Versionen, Lizenztexte und benötigten Bibliotheken festhalten. Auf sauberer Installation jeweils einen kurzen Export ausführen. Fehlt ein Encoder, nennt die App das betroffene Profil. [Windows-Paket](../apps/desktop/package_windows.py) · [Build-Matrix](../.github/workflows/build-manuell.yml) · [FFmpeg zu seinen Build- und Lizenzvarianten](https://ffmpeg.org/legal.html)
- **PSD über den Rasterpfad einlesen.** PSD-Signatur, Dateifilter, Ordnererkennung, Quellinspektion und `ResizeSettings::for_conversion` einschließlich Originalgröße ergänzen. `ResizeSource::read` übernimmt das dekodierte Raster und dessen Farbprofil in den vorhandenen Bildpfad. Für den Einstieg PSD v1 mit RGB, 8 Bit und verwertbarem Gesamtbild abnehmen. Transparenz des Gesamtbilds von einem separaten Alphakanal unterscheiden. PSB, höhere Bittiefen und weitere Farbmodelle mit konkreter Meldung behandeln. Einzelne Ebenen neu zu rendern ist ein eigener Ausbau. [Quellen im Rezept](../crates/core/src/recipe.rs) · [Rasterpfad](../crates/core/src/resize.rs) · [Bildprüfung](../crates/core/src/inspection.rs) · [PSD-Spezifikation](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/)

## 3. Reproduzierbare Vorversuche

Beide Skripte erzeugen ihre Referenzen in temporären Ordnern. Für Video werden Python 3, FFmpeg und FFprobe im Suchpfad benötigt, mit H.264 über libx264 oder libopenh264, AAC, libvpx-vp9 und libopus. Für die PSD-Probe werden Python 3, FFmpeg mit PSD-Decoder und Pillow mit WebP-Unterstützung benötigt. Aus dem Projektordner ausführen.

```text
python tests/codec/probe_web_video.py
python tests/codec/probe_psd_composite.py
```

**Video.** Lokal auf Windows mit FFmpeg n9.0.2-17 und libopenh264 bestanden. Die Quelle enthält vier Sekunden Testbild in 480 × 270 und zwei unterscheidbare Töne. Bei beiden Eingaben wurde im MP4 die zweite und im WebM die erste Tonspur durch Dekodieren nachgewiesen. Die Probe prüft außerdem Ausgabecodecs, Maße, Dauer und unveränderte Prüfsummen der beiden Quellen. Die Größen sind Einzelmessungen für diese Einstellungen. [Videoprobe](../tests/codec/probe_web_video.py)

| Eingabe | Quelle | MP4 mit H.264/AAC | WebM mit VP9/Opus |
| --- | ---: | ---: | ---: |
| MKV | 1.057.167 Byte | 269.566 Byte | 297.431 Byte |
| Fragmentiertes MP4 | 1.058.985 Byte | 269.777 Byte | 298.132 Byte |

**PSD.** Der Windows-Versuch mit einem künstlichen RGB8-Dokument belegt ein pixelgleiches 2 × 2-Raster einschließlich halber und vollständiger Transparenz bis zum verlustfreien WebP. Ein viertes Kanalbild ohne Kennzeichnung als Gesamtbildtransparenz bleibt beim Referenzexport opak. Eine zweite PSD mit `hasRealMergedData=false` lässt sich trotz des unbrauchbaren Gesamtbilds dekodieren. Dieser Fall muss im Import eine Meldung mit dem Hinweis auf „PSD- und PSB-Dateien maximal kompatibel speichern“ ergeben. Fehlt der gesamte Bilddatenabschnitt, liefert der Decoder einen Fehler. Die Probe legt noch keinen Produktdecoder fest. [PSD-Probe](../tests/codec/probe_psd_composite.py) · [Adobe zum gespeicherten Gesamtbild](https://helpx.adobe.com/photoshop/desktop/save-and-export/export-files-to-different-formats/image-file-formats-supported-in-photoshop.html)

## 4. Abnahme vor Freigabe

| Fall | Nachweis |
| --- | --- |
| Echte OBS-Hybrid-MP4 | In OBS einen kurzen Clip mit Bewegung und zwei unterscheidbaren Tonspuren aufnehmen und regulär beenden. Beide Profile in Desktop und über denselben gespeicherten Auftrag in CLI und MCP prüfen. Anfang und Ende in Browsern abspielen, Tonwahl, A/V-Synchronität, Seitenverhältnis und Größenbericht kontrollieren. Der synthetische Fragmenttest deckt die OBS-Finalisierung nicht ab. |
| Großer Stapel und Abbruch | Aufnahme über 128 MiB, stummer Clip und defekte Datei zusammen planen. Kollision, bestehendes Ziel und Änderung der Quelle zwischen Plan und Start prüfen. Während einer langen Ausgabe abbrechen und wiederholen. Keine unvollständige Zieldatei, nachvollziehbarer Teilbericht und identische Originalprüfsummen. |
| PSD mit Photoshop-Referenz | Dieselbe Grafik mit Ebeneneffekt, Text, Farbprofil und farbigem halbtransparentem Rand in Photoshop als PSD mit Gesamtbild und als PNG in identischem Profil speichern. WebP aus PSD neben dem PNG auf hellem und dunklem Grund vergleichen. Bei „verlustfrei“ dekodierte Farb- und Alphawerte gegen die Referenz prüfen. RAW und RLE als PSD-Kompressionsarten abdecken. Weitere Kodierungen nur nach Prüfung freigeben. |
| Ungeeignete PSD | Fehlendes oder als Platzhalter markiertes Gesamtbild, Zusatzkanal ohne Gesamtbildtransparenz, nicht unterstützter Farbmodus und abgeschnittene Datei gezielt prüfen. Eine verständliche Meldung nennt das Problem und, wenn anwendbar, die Photoshop-Speicheroption. Keine scheinbar gültige leere WebP schreiben. |
| Bestehende Bildaufträge und Pakete | Vorhandene Bildrezepte, Byte-Limit und grafischen Vorher-nachher-Vergleich weiterhin prüfen. Die neuen Aufträge auf Windows und Linux mit den tatsächlich vorgesehenen Programmpaketen testen. [Rezept-Kompatibilität](../tests/integration/recipe_compat_cli.py) · [Bild-Größenlimit](../tests/integration/byte_limit.py) |
