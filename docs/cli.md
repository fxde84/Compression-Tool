# Kommandozeile für PNG-Optimierung

Der erste CLI-Stand bearbeitet pro Auftrag ein statisches PNG in seiner Originalgröße. Die Befehle sind lokal nutzbar. Die Beispiele setzen voraus, dass `compression-tool` über den Suchpfad erreichbar ist. Unter PowerShell kann auch `.\target\release\compression-tool.exe` verwendet werden.

```sh
compression-tool capabilities
compression-tool plan "input/Bild.png" "output/Bild.png" --preset fast > plan.json
compression-tool run --plan plan.json
compression-tool run "input/Bild.png" "output/Bild-gruendlich.png" --preset thorough
```

Den gespeicherten Plan als UTF-8 ohne BOM schreiben (z. B. mit PowerShell 7 oder Bash). `plan` liest und prüft die Quelle. Er legt keine Zielordner an. `run --plan` überprüft die Quelldaten mit SHA-256 und kontrolliert den Zielzustand erneut. Wird das Ziel nach der Planung belegt, wird die Ausgabe übersprungen. Wird ein ursprünglich belegtes Ziel frei, muss der Auftrag neu geplant werden.

## JSON-Vertrag 1

Alle drei Befehle liefern ein JSON-Objekt auf stdout, auch bei Auftragsfehlern. `--help` gibt eine Textübersicht aus. Exitcode 0 bedeutet abgeschlossener Auftrag, gültiger Plan, Funktionsauskunft oder übersprungene Datei. Exitcode 1 bedeutet Eingabe-, Auftrags- oder Ausgabefehler.

| Ergebnis | Felder und Bedeutung |
| --- | --- |
| Funktionsauskunft | `schema_version`, `commands`, `operations`, `presets`, Vorgaben, Codec und technische Größenlimits. |
| Plan | `schema_version: 1`, `operation: "optimize_png_lossless"`, absolute Pfade `source` und `destination`, `source_sha256`, `input_bytes`, `width`, `height`, `bit_depth`, `color_type`, `preset` und `destination_exists`. |
| Bericht | `schema_version`, der ausgeführte `plan`, `status`, `reason`, `output_bytes`, `saved_bytes` und `verified`. Bei einer übersprungenen Ausgabe sind die beiden Ergebnisgrößen `null`. |
| Fehler | `schema_version: 1`, `status: "error"` und `message` mit der Ursache. |

| Status | Bedeutung |
| --- | --- |
| `optimized` | Die Datei ist kleiner. Der Kern hat die Pixel mit einem von Oxipng unabhängigen Decoder in Originalpräzision geprüft und alle übrigen PNG-Blöcke einschließlich ICC, Palette und Transparenz mit der Quelle verglichen. |
| `original_copied` | Die zuvor geprüften Originalbytes wurden ausgegeben. `no_savings` steht für fehlende Ersparnis, `properties_changed` für Abweichungen am ansonsten lesbaren Optimierungsergebnis. |
| `skipped` | Der Zielpfad ist belegt. Bereits vorhandene Daten bleiben erhalten. |

`fast` verwendet Oxipng-Stufe 1, `thorough` Stufe 4. Die Voreinstellung ist `fast`. Beide erhalten Farbtyp, Farbtiefe, Interlacing, Alpha und unsichtbare RGB-Werte. Der optimierte Kandidat wird nur verwendet, wenn er kleiner ist und die Validierung besteht. Die Ausgabe wird im Zielordner temporär geschrieben und ohne Überschreiben eines konkurrierenden Ziels veröffentlicht.

Quelldatei und dekodierter Pixelpuffer sind jeweils auf 128 MiB begrenzt. Decoder und Optimierer benötigen zusätzliche Arbeitspuffer. Ein RGBA8-Bild mit 4000 × 4000 Pixeln belegt als Pixelpuffer 64.000.000 Bytes. Der Integrationstest erzeugt eine eigene Referenz dieser Größe mit transparenten, halbtransparenten und deckenden Pixeln, ICC, EXIF und Text. Animierte PNGs werden in dieser Version bei der Eingabe abgewiesen.

## Erster geprüfter Lauf

Unter Windows x64 und Ubuntu x64 schrumpfte die bewusst unkomprimiert gespeicherte, synthetische RGBA-Referenz von 64.023.765 auf 73.384 Bytes. Alle 16 Millionen Pixel und der SHA-256 der Quelle stimmten überein. Der unabhängige Test prüfte auch ICC, EXIF-Orientierung und Text. Die Ersparnis von 63.950.381 Bytes gilt für dieses regelmäßige Testmuster. [Prüflauf beider Systeme](https://github.com/fxde84/Compression-Tool/actions/runs/46000362898)
