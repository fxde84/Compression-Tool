# Adaptive verlustfreie PNG-Optimierung

Im Windows-Rezepteditor steht **Adaptiv · verlustfreies PNG** bei der Komprimierung einer PNG-Variante zur Wahl. In der CLI heißt das Preset `--preset adaptive`, in Rezepten für Desktop, CLI und MCP `"preset": "adaptive"`. Die Messung unten verwendet PNGs in Originalgröße. Bei einer skalierten Variante gilt die Verlustfreiheit gegenüber dem bereits skalierten Bild.

Adaptiv startet mit dem Ergebnis von **Schnell** und übernimmt einen weiteren Kandidaten nur, wenn er weniger Bytes benötigt. Bis einschließlich 4.194.304 Pixel prüft es bei geeigneten PNGs eine exakte Palette mit höchstens 256 verschiedenen RGBA-Werten. Auch unterschiedliche RGB-Werte hinter vollständig transparenten Pixeln zählen als unterschiedliche Farben. Wenn die Palette keinen Vorteil bringt, kann bei gut komprimierbaren Daten ein zusätzlicher Filterversuch folgen. Oberhalb der Pixelgrenze verwendet Adaptiv direkt das schnelle Ergebnis. Wer für eine Lieferung den PNG-Farbtyp RGBA braucht, wählt `fast_rgba` oder `smallest_pixel_exact_rgba`.

## Messung vom 7. Dezember 2026

Je Zelle stehen die gesamte Dateigröße des Stapels in Byte und die Laufzeit in Sekunden. Gemessen wurde der Median aus sechs Durchläufen je Kombination nach einem Aufwärmlauf. Jede Kombination lief einzeln mit einem Verarbeitungsthread und einem RAM-Budget von 1.024 MiB. Die Zeit umfasst CLI-Start, Planung, Einlesen, Kompression, Ausgabeprüfung und Schreiben in einen frischen Ordner. Der Dateisystemcache blieb zwischen den Durchläufen aktiv.

Gemessen unter Windows 11 auf einem AMD Ryzen 7 7800X3D.

| Stapel | Schnell | Adaptiv | Gründlich |
| --- | ---: | ---: | ---: |
| 7 Icons | 215.158 B · 0,502 s | 206.564 B · 1,445 s | 205.237 B · 1,933 s |
| 3 Screenshots | 211.350 B · 0,236 s | 209.558 B · 0,443 s | 199.589 B · 1,081 s |
| 3 Fotos | 1.079.778 B · 0,477 s | 1.078.989 B · 0,543 s | 1.070.672 B · 1,898 s |

- **Icons.** Adaptiv spart gegenüber Schnell 8.594 Byte (3,99 %) und benötigt gegenüber Gründlich 25 % weniger Zeit. Beim App-Icon mit exakter Palette unterbietet Adaptiv beide anderen Presets mit 1.085 Byte gegenüber 2.443 Byte (Schnell) und 1.394 Byte (Gründlich). Bei den drei Soft-Pastell-Mastern erzielt Gründlich jeweils die kleinste Datei.
- **Screenshots.** Adaptiv spart 1.792 Byte (0,85 %) gegenüber Schnell. Beim echten Prüfbogen liefern beide dieselben Dateibytes. Gründlich verkleinert gerade diesen Screenshot von 76.315 auf 68.368 Byte und erzielt damit den größten zusätzlichen Gewinn des Stapels.
- **Fotos.** Die Einsparung gegenüber Schnell beträgt 789 Byte (0,07 %) und stammt allein vom Papageienfoto. Schnell benötigt für den gesamten Fotostapel 0,477 Sekunden. Gründlich erzielt mit 1.070.672 Byte die kleinste Gesamtgröße und braucht 1,898 Sekunden. Die Messung umfasst Fotos von 192 × 192 bis 1.280 × 720 Pixeln.

## Pixel- und Alphaprüfung

Ein vom Bildkern unabhängiger Decoder (PyPNG) entpackt jede Ein- und Ausgabe als RGBA. Der Vergleich berücksichtigt alle vier Kanäle in voller Präzision, auch bei Paletten, 16-Bit-PNG und vollständig transparenten Pixeln. Bei allen 13 Bildern und allen drei Presets waren sämtliche 3.877.120 Pixel je Preset gleich. Darunter waren 653.559 teiltransparente Pixel und 217.360 vollständig transparente Pixel mit Farbwerten ungleich null. Die geprüften PNG-Zusatzdaten einschließlich des vorhandenen ICC-Profils stimmten ebenfalls überein. Alle Wiederholungen derselben Datei mit demselben Preset lieferten identische SHA-256-Prüfsummen.

## Nachmessen

Die Referenzen umfassen das App-Icon, drei erzeugte Prüfmotive und drei unveränderte 512er-Master aus Soft Pastell r002. Die Bildschirmansichten bestehen aus einem echten Windows-Prüfbogen und zwei generierten Oberflächen mit Text. Als Fotomotive dienen die Astronautin, Papageien und ein See. Die beiden letzten Bildquellen liegen als JPEG in den festgeschriebenen Rust-Abhängigkeiten. Das Skript bereitet sie einmal als PNG für alle drei Presets vor.

Für einen Wiederholungslauf den Release-Build der CLI, die Cargo-Abhängigkeiten aus `Cargo.lock` und Python mit Pillow, NumPy und PyPNG bereitstellen. Die Messdaten enthalten Versionen, CPU, CLI-Prüfsumme, alle Einzelzeiten und Eingabe- und Ausgabeprüfsummen. Ohne den optionalen Katalogordner verwendet das Skript die zehn übrigen Referenzen.

```powershell
python tests/benchmarks/adaptive_png.py .\target\release\compression-tool.exe .\bericht.json --catalog-icons 'D:\Pfad\zum\PNG-512-Ordner'
```

[Messdaten als JSON](messdaten/png-adaptiv-2026-12-07.json) · [Messskript](../tests/benchmarks/adaptive_png.py) · [Herkunft der mitgelieferten Referenzen](../tests/fixtures/README.md)
