# Große RGBA-Stapel und die 64er-Skalierung

## Laufzeit und Dateigröße

Am 1. Dezember 2026 wurde der lokale Windows-Release auf einem Ryzen 7 7800X3D mit Kopien freigegebener 512 × 512 RGBA8-Master gemessen. Jede Quelle lieferte drei PNGs in 64, 128 und 256 Pixeln, jeweils direkt aus dem Master mit `smooth`. Die Zeit für den Export läuft von `run_job` bis zum ersten bestätigten Abschluss durch `get_job_status`. Planung, anschließende unabhängige Prüfung und Kopieren der 512er sind getrennt. Das Abfrageintervall von 50 ms fällt bei sehr kurzen Läufen ins Gewicht.

| Stichprobe | Preset | Planung | Export | Ausgaben/s | Größe aller Kleinbilder |
|---|---|---:|---:|---:|---:|
| 72 Master, 216 Ausgaben, Median aus drei Läufen | `fast` | 0,186 s | 6,20 s | 34,85 | 5.090.901 Byte |
| Dieselben 72 Master, 216 Ausgaben | `fast_rgba` | 0,155 s | 6,50 s | 33,22 | 5.090.901 Byte |
| Sechs Vergleichsmaster, 18 Ausgaben | `fast` | 0,040 s | 0,56 s | 32,13 | 415.802 Byte |
| Dieselben sechs Vergleichsmaster, 18 Ausgaben | `smallest_pixel_exact_rgba` | 0,015 s | 49,48 s | 0,36 | 406.931 Byte |

Die drei schnellen Wiederholungen umfassten je acht Master aus neun Kategorien, verteilt nach Quelldateigröße. Die neue Einstellung `fast_rgba` lieferte für alle 216 Bilder die gleichen Dateibytes wie `fast`. Bei den sechs direkt verglichenen Mastern brauchte die gründliche Suche rund 88-mal so lange und sparte weitere 8.871 Byte (2,13 % der schnellen Ausgabe). Die 18 dekodierten RGBA-Raster stimmten einschließlich der RGB-Werte vollständig transparenter Pixel überein. Alle Ausgaben hatten die erwarteten Maße und den PNG-Farbtyp RGBA mit 8 Bit je Kanal.

Linear auf 1.296 gleichartige Master hochgerechnet ergeben die Messungen hier rund 117 Sekunden für `fast_rgba` und 2 Stunden 58 Minuten für `smallest_pixel_exact_rgba`. Die zweite Schätzung beruht auf sechs Mastern. Der vorangegangene vollständige Kataloglauf mit `fast` maß **170 Sekunden zwischen erster und letzter Datei** für 3.888 Ausgaben. Für die erweiterte Suche waren es 151 Sekunden zwischen erster und letzter der 51 geschriebenen Dateien, dann wurde abgebrochen. Für einen anderen Auftrag sind Motivinhalt, Zielgrößen und Rechner ausschlaggebend.

## Wann RGBA fest vorgeben?

`fast` erhält RGBA bei einem RGBA-Master, auch bei vollständig deckenden Pixeln. Ein RGB-Master ergibt mit dem getesteten PNG-Rezept RGB. Ein opakes Paletten-PNG mit Größenänderung ergibt RGB, eines mit transparenter Palette ergibt beim Verkleinern RGBA. Bei einer reinen Optimierung in Originalgröße bleiben beide Palettenbilder indiziert.

Wer vier getrennte Kanäle in jeder PNG-Ausgabe braucht, kann `fast_rgba` im Rezept setzen oder im Windows-Rezepteditor **Schnell · RGBA beibehalten** wählen. Bereits die Vorschau meldet ein ungeeignetes Ziel. Der Export prüft den PNG-Farbtyp vor dem Schreiben. Der schnelle Modus verwendet dieselbe Kompression wie `fast`. [Kleingrößenrezept](../examples/icon-katalog-kleingroessen-schnell.json)

`plan_job` zeigt unter `workload.pending_png`, wie viele freie PNG-Ziele pro Preset zu verarbeiten sind. Bei der erweiterten Suche liefert der Plan einen Aufwandshinweis. Für eine eigene Hochrechnung einen kleinen, nach Motiv und Größe repräsentativen Teil mit demselben Rezept exportieren. Gemessene Exportzeit × Gesamtzahl Master ÷ Zahl der Testmaster ergibt bei gleicher Größenmischung einen ersten Richtwert. [MCP-Anleitung](mcp.md)

## Welcher Filter passt für 64 Pixel?

An einem freigegebenen Button und einem synthetischen Testmotiv wurde ausschließlich der Filter im RGBA8-Pfad gewechselt. Beide Rust-Varianten verwendeten denselben linearen Farbraum und dieselbe Alpha-Verarbeitung. Die bilineare Kontrollrechnung war pixelgleich mit `smooth` aus der Release-CLI. Das Vergleichsziel war der vom Katalog gewählte 64er-Nachtrag mit Pillow 13.0.0, `Image.resize((64, 64), Image.Resampling.LANCZOS)` auf dem RGBA-Master.

| Vergleich mit dem gewählten 64er-Button | `smooth` (bilinear) | Lanczos3 im linearen App-Farbraum |
|---|---:|---:|
| Mittlerer RGB-Kanalabstand auf Weiß und Schwarz (Skala 0–255) | 2,58 | 1,44 |
| Größter einzelner Kanalabstand | 44 | 51 |
| Pixel mit Alpha-Abweichung über vier Stufen | 281 | 0 |
| Sichtbar abweichende Pixel von 4.096 | 3.498 | 3.340 |

Der Detailkontrast des synthetischen Streifenmusters stieg mit Lanczos3 von 66 auf 88 Graustufen. An einem Helligkeitssprung von 80 auf 176 traten Werte von 77 bis 177 auf. Eine wählbare Lanczos-Option ist für feine 64er-Details sinnvoll. Vor dem Einsatz in allgemeinen Rezepten brauchen auch gegensätzliche Motive, 16-Bit- und ICC-Bilder eigene Referenzen.

Für eine pixelgenaue Katalogabnahme ein freigegebenes Sollbild in Zielgröße verwenden oder die Referenz mit exakt demselben Verfahren berechnen. Dazu gehören Filter, Farbraum, Alpha-Verarbeitung, Bittiefe und Rundung. Der lineare Lanczos3-Prototyp erzeugte auf dem gemessenen Button andere Pixel als Pillow. Eine spätere Katalog-Kompatibilitätsoption braucht deshalb einen eigenen Test gegen freigegebene RGBA-Raster. Der Versuch begründet die Filterwahl für diese Motive. [Filterbeschreibung von Pillow](https://pillow.readthedocs.io/en/stable/handbook/concepts.html#filters)

## Windows-Freigaben

Ein frischer Codex-Prozess im vertrauenswürdigen Katalogprojekt hat die Produktionskonfiguration von der Festplatte geladen. `get_capabilities` meldete die erwarteten Quell- und Zielwurzeln. `check_images` las einen echten 512er-Master mit unabhängig bestätigter Datei-SHA-256. Der Produktionszielordner war leer und lesbar. Den Schreibtest führten zwei neu gestartete Clients jeweils mit eigenen temporären Quell- und Zielordnern durch, einschließlich Exportbericht und erneutem Einlesen der Ausgabe.

Im separat eingeschränkten Windows-Prozess ließ sich für beide Produktionswurzeln das Auflösen des vollständigen Verzeichnispfads mit Fehler 5 reproduzieren. Die neue Startmeldung nennt das betroffene Argument, den absoluten Ordner, den fehlgeschlagenen Vorgang und die Windows-Ursache. Fehlt bei lesbarem Ziel allein das Schreibrecht, erreicht der Prozess die Vorschau. Der Exportbericht zeigt dann den betroffenen Ausgabepfad und den Fehler. [Prüfschritte unter Windows](mcp.md#windows-freigaben-nach-einem-pfadwechsel-prüfen)

## Messungen wiederholen

Ein Windows-Release der CLI und des MCP-Servers sowie Python 3.12 mit Pillow 13.0.0 genügen für die Durchsatzmessung. Der Test wählt aus einem angegebenen Ordner mit 512er-RGBA8-PNGs, arbeitet auf temporären Kopien und vergleicht Pixel, Farbtyp, Maße, tatsächliche Dateigrößen und Prüfsummen. Eine optionale lokale JSON-Datei enthält auch relative Quellnamen und Quellhashes. Für den Filterversuch benötigt das synthetische Testmuster zusätzlich Rust und die beim lokalen CLI-Build erzeugte Filterbibliothek.

```powershell
python tests/benchmarks/mcp_png_throughput.py target/release/compression-mcp.exe PFAD_ZU_DEN_MASTERN
python tests/benchmarks/lanczos64.py target/release/compression-tool.exe
```
