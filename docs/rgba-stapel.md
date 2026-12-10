# Große RGBA-Stapel und die 64er-Skalierung

**Deutsch** · [English](en/technical-notes.md#rgba-batches-and-resizing-to-64-pixels)

Diese Messung aus dem Icon-Katalog beantwortet zwei Fragen. Wie viel Rechenzeit spart ein schnelles PNG-Rezept? Und welcher Skalierungsfilter kommt den freigegebenen 64-Pixel-Icons am nächsten? „Master“ bezeichnet hier das 512 × 512 Pixel große Ausgangsbild. RGBA8 bedeutet, dass Rot, Grün, Blau und Deckkraft jeweils mit 8 Bit gespeichert sind.

## Laufzeit und Dateigröße

Am 1. Dezember 2026 wurde der lokale Windows-Release auf einem Ryzen 7 7800X3D mit Kopien freigegebener 512 × 512 RGBA8-Master gemessen. Jede Quelle lieferte drei PNGs in 64, 128 und 256 Pixeln, jeweils direkt aus dem Master mit `smooth`. Die Exportzeit reicht vom Aufruf `run_job` bis zur ersten Statusabfrage (`get_job_status`), die den Abschluss bestätigt. Planung, nachträgliche Prüfung und Kopieren der 512-Pixel-Originale sind in der Exportzeit nicht enthalten. Das Abfrageintervall von 50 ms fällt bei sehr kurzen Läufen ins Gewicht.

| Stichprobe | Preset | Planung | Export | Ausgaben/s | Größe aller Kleinbilder |
|---|---|---:|---:|---:|---:|
| 72 Master, 216 Ausgaben, Median aus drei Läufen | `fast` | 0,186 s | 6,20 s | 34,85 | 5.090.901 Byte |
| Dieselben 72 Master, 216 Ausgaben | `fast_rgba` | 0,155 s | 6,50 s | 33,22 | 5.090.901 Byte |
| Sechs Vergleichsmaster, 18 Ausgaben | `fast` | 0,040 s | 0,56 s | 32,13 | 415.802 Byte |
| Dieselben sechs Vergleichsmaster, 18 Ausgaben | `smallest_pixel_exact_rgba` | 0,015 s | 49,48 s | 0,36 | 406.931 Byte |

Die drei schnellen Wiederholungen umfassten je acht Master aus neun Kategorien, verteilt nach Quelldateigröße. Die Einstellung `fast_rgba` lieferte für alle 216 Bilder die gleichen Dateibytes wie `fast`. Bei den sechs direkt verglichenen Mastern brauchte die gründliche Suche rund 88-mal so lange und sparte weitere 8.871 Byte (2,13 % der schnellen Ausgabe). Die 18 Bildpaare hatten nach dem Dekodieren dieselben RGBA-Werte, auch bei vollständig transparenten Pixeln. Alle Ausgaben hatten die erwarteten Maße und den PNG-Farbtyp RGBA mit 8 Bit je Kanal.

Linear auf 1.296 gleichartige Master hochgerechnet ergeben die Messungen hier rund 117 Sekunden für `fast_rgba` und 2 Stunden 58 Minuten für `smallest_pixel_exact_rgba`. Die zweite Schätzung beruht auf sechs Mastern. Der vorangegangene vollständige Kataloglauf mit `fast` maß **170 Sekunden zwischen erster und letzter Datei** für 3.888 Ausgaben. Für die erweiterte Suche waren es 151 Sekunden zwischen erster und letzter der 51 geschriebenen Dateien, dann wurde abgebrochen. Für einen anderen Auftrag sind Motivinhalt, Zielgrößen und Rechner ausschlaggebend.

## Wann RGBA fest vorgeben?

`fast` erhält RGBA bei einem RGBA-Master, auch bei vollständig deckenden Pixeln. Ein RGB-Master ergibt mit dem getesteten PNG-Rezept RGB. Ein opakes Paletten-PNG mit Größenänderung ergibt RGB, eines mit transparenter Palette ergibt beim Verkleinern RGBA. Bei einer reinen Optimierung in Originalgröße bleiben beide Palettenbilder indiziert.

Wer vier getrennte Kanäle in jeder PNG-Ausgabe braucht, kann `fast_rgba` im Rezept setzen oder im Windows-Rezepteditor **Schnell · RGBA beibehalten** wählen. Bereits die Vorschau meldet ein ungeeignetes Ziel. Der Export prüft den PNG-Farbtyp vor dem Schreiben. Der schnelle Modus verwendet dieselbe Kompression wie `fast`. [Kleingrößenrezept](../examples/icon-katalog-kleingroessen-schnell.json)

`plan_job` zeigt unter `workload.pending_png`, wie viele freie PNG-Ziele pro Preset zu verarbeiten sind. Bei der erweiterten Suche liefert der Plan einen Aufwandshinweis. Für eine eigene Hochrechnung einen kleinen, nach Motiv und Größe repräsentativen Teil mit demselben Rezept exportieren. Gemessene Exportzeit × Gesamtzahl Master ÷ Zahl der Testmaster ergibt bei gleicher Größenmischung einen ersten Richtwert. [MCP-Anleitung](mcp.md)

## Welcher Filter passt für 64 Pixel?

Der Vorversuch vom 1. Dezember 2026 verglich an einem freigegebenen Button und einem synthetischen Testmotiv zwei Filter mit demselben linearen 16-Bit-Arbeitspuffer. Die bilineare Kontrollrechnung war pixelgleich mit `smooth` aus der Release-CLI. Das Vergleichsziel war der vom Katalog gewählte 64er-Nachtrag mit Pillow 13.0.0, `Image.resize((64, 64), Image.Resampling.LANCZOS)` auf dem RGBA-Master.

| Vorversuch mit dem gewählten 64er-Button | `smooth` (bilinear) | Lanczos3-Prototyp (U16) |
|---|---:|---:|
| Mittlerer RGB-Kanalabstand auf Weiß und Schwarz (Skala 0–255) | 2,58 | 1,44 |
| Größter einzelner Kanalabstand | 44 | 51 |
| Pixel mit Alpha-Abweichung über vier Stufen | 281 | 0 |
| Sichtbar abweichende Pixel von 4.096 | 3.498 | 3.340 |

Der Detailkontrast des synthetischen Streifenmusters stieg im Vorversuch mit Lanczos3 von 66 auf 88 Graustufen. An einem Helligkeitssprung von 80 auf 176 traten Werte von 77 bis 177 auf.

### Lanczos3 in der App

Im Rezepteditor lässt sich **Detailbetont (Lanczos 3)** pro Ausgabegröße wählen. Der Bildkern führt beide Filterdurchgänge mit vorzeichenbehafteten Gleitkommazahlen aus. So bleiben an schrägen Konturen auch Zwischenwerte erhalten, die nach der ersten Filterrichtung außerhalb des darstellbaren Bereichs liegen. Eine unabhängige Rechnung prüft den vollständigen zweidimensionalen Filter. Weitere Referenzen prüfen Teiltransparenz, RGB unter Alpha null, gAMA, 16-Bit-Unterbits sowie ICC-Profile mit Tonwertkurven und Farbtabellen. [Filtertest](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/tests/integration/lanczos_cli.py) · [Mischrezept für 64, 128 und 256 Pixel](../examples/icon-katalog-lanczos-64.json)

Am 2. Dezember 2026 wurden alle 1.296 freigegebenen Originale (512 × 512 Pixel) mit der fertigen CLI auf 64 × 64 Pixel verkleinert. Die Vergleichsgruppe waren die bereits gelieferten 64er mit `smooth`. Die Prüfsummen ordneten jeder Quelle ihre Lieferung zu. Als Sollbild diente jeweils der tatsächlich freigegebene Pillow-64er. Ein erneuter Lauf mit Pillow 13.0.0 bestätigte dessen RGBA-Raster. Der Vergleich umfasst 5.308.416 Pixel (1.296 Bilder mit je 64 × 64 Pixeln).

| Vergleich mit den freigegebenen Pillow-64ern | `smooth` | `lanczos3` |
|---|---:|---:|
| Vollständig pixelgleiche RGBA-Dateien | 0 von 1.296 | 0 von 1.296 |
| Mittlerer absoluter RGB-Kanalabstand auf Weiß und Schwarz (0–255) | 2,89 | 1,70 |
| Größte einzelne RGB-Kanalabweichung auf Weiß oder Schwarz | 97 | 75 |
| Größte Alpha-Abweichung (0–255) | 21 | 8 |
| Pixel mit Alpha-Abweichung über vier Stufen | 364.176 (6,86 %) | 22.032 (0,42 %) |
| Sichtbare Pixel außerhalb des vom Katalog zugelassenen Kontursaums | 0 | 0 |

Der mittlere RGB-Abstand sank um 41 %. Alle finalen Lanczos-64er hatten gegenüber ihrem jeweiligen Sollbild noch Pixelabweichungen. Für eine pixelgenaue Katalogabnahme bleibt der freigegebene Pillow-Nachtrag die Referenz. Eine passende Neuberechnung muss zusätzlich zum Filter auch Farbraum, Alpha-Verarbeitung, Bittiefe und Rundung nachbilden. [Filterbeschreibung von Pillow](https://pillow.readthedocs.io/en/stable/handbook/concepts.html#filters)

## Windows-Freigaben

Ein frischer Codex-Prozess im vertrauenswürdigen Katalogprojekt hat die für den Katalog gespeicherte Konfiguration geladen. `get_capabilities` meldete die erwarteten Quell- und Zielwurzeln. `check_images` las einen echten 512er-Master mit unabhängig bestätigter Datei-SHA-256. Der Produktionszielordner war leer und lesbar. Den Schreibtest führten zwei neu gestartete Clients jeweils mit eigenen temporären Quell- und Zielordnern durch, einschließlich Exportbericht und erneutem Einlesen der Ausgabe.

Im separat eingeschränkten Windows-Prozess ließ sich für beide Produktionswurzeln das Auflösen des vollständigen Verzeichnispfads mit Fehler 5 reproduzieren. Die Startmeldung nennt das betroffene Argument, den absoluten Ordner, den fehlgeschlagenen Vorgang und die Windows-Ursache. Fehlt bei lesbarem Ziel allein das Schreibrecht, erreicht der Prozess die Vorschau. Der Exportbericht zeigt dann den betroffenen Ausgabepfad und den Fehler. [Prüfschritte unter Windows](mcp.md#windows-freigaben-nach-einem-pfadwechsel-prüfen)

## Messungen wiederholen

Führe die Befehle im Stammordner des Repositorys aus und passe den Beispielpfad `D:/Beispiele/Masterbilder` an. Ein Windows-Build der CLI und des MCP-Servers sowie Python 3.12 mit Pillow 13.0.0 genügen für die Durchsatzmessung. Der Test wählt aus einem angegebenen Ordner mit 512er-RGBA8-PNGs, arbeitet auf temporären Kopien und vergleicht Pixel, Farbtyp, Maße, tatsächliche Dateigrößen und Prüfsummen. Eine optionale lokale JSON-Datei enthält auch relative Quellnamen und Quellhashes. Für den Filterversuch benötigt das synthetische Testmuster zusätzlich Rust und die beim lokalen CLI-Build erzeugte Filterbibliothek.

```powershell
python tests/benchmarks/mcp_png_throughput.py target/release/compression-mcp.exe "D:/Beispiele/Masterbilder"
python tests/benchmarks/lanczos64.py target/release/compression-tool.exe
```
