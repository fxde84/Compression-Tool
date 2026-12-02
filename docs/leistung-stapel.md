# Laufzeit und RAM für 1.000 Icons und 1.000 Fotos

## Parallelverarbeitung mit 1, 8 und 16 Threads

Ein kompletter Ordnerexport pro Tabellenzeile, am 2. Dezember 2026 auf demselben Ryzen 7 7800X3D unter Windows 11. Alle sechs Messungen nutzten dieselbe Release-EXE, dieselben Quelldateien und Rezepte wie unten beschrieben und jeweils einen neuen Ausgabeordner. Die EXE hat die SHA-256 `d0de7f329269c497714de69ba3597aa115b2186b1d360e4d1d2e2b9c7cd2d2bf`. Alle Läufe fanden nacheinander bei aktivem Dateicache statt. Das fest gewählte RAM-Budget von 12 GiB ließ bei beiden Rezepten alle 16 Worker zu. Pro Lauf entsprach die höchste gleichzeitig bearbeitete Bildzahl der angegebenen Threadzahl.

| Stapel | Threads | Gesamtlaufzeit | Eingabebilder/s | Höchster Prozess-RAM | Höchste RAM-Reservierung | Durchsatz gegenüber 1 Thread |
|---|---:|---:|---:|---:|---:|---:|
| 1.000 Icons → 3.000 PNGs | 1 | 109,57 s | 9,13 | 41,61 MiB | 28,54 MiB | 1,00× |
| 1.000 Icons → 3.000 PNGs | 8 | 38,48 s | 25,99 | 73,32 MiB | 228,00 MiB | 2,85× |
| 1.000 Icons → 3.000 PNGs | 16 | 30,72 s | 32,55 | 137,75 MiB | 455,38 MiB | 3,57× |
| 1.000 Fotoeingaben → 1.000 JPEGs | 1 | 633,50 s | 1,58 | 354,91 MiB | 534,04 MiB | 1,00× |
| 1.000 Fotoeingaben → 1.000 JPEGs | 8 | 254,77 s | 3,93 | 1.210,89 MiB | 4.014,38 MiB | 2,49× |
| 1.000 Fotoeingaben → 1.000 JPEGs | 16 | 224,65 s | 4,45 | 2.731,14 MiB | 8.028,76 MiB | 2,82× |

Die Zeit schließt die serielle Planung sowie Dekodieren, Skalieren, Kodieren, Prüfen, Schreiben und Rückgabe des Berichts ein. Beim Fotoexport sparten 16 gegenüber acht Threads weitere 30,12 Sekunden. Dafür stieg die gemessene RAM-Spitze um 1.520,26 MiB. Der Fotostapel enthält dieselben zwei Kameramotive unter je 500 Namen. Die Ergebnisse beziehen sich auf einen vollständigen Durchgang je Einstellung und diese Hardware.

**Bytevergleich.** Für alle sechs Läufe stimmten die relativen Ausgabepfade, die SHA-256 der Eingaben und die Rezeptprüfsummen mit der Ausgangsmessung überein. Alle 12.000 erzeugten Dateien wurden nach dem Zeitnehmen zusätzlich Datei für Datei direkt mit den Bytes der seriellen Referenz verglichen. Jede der sechs Ausgabenlisten war vollständig. Die beiden SHA-256-Werte der Ausgabesätze stehen unter „Kontrolle der Ausgaben“.

**Test mit engem RAM-Budget.** Für die ersten 16 Fotoeingaben blieben 16 Threads erlaubt, das Budget wurde auf 768 MiB gesenkt. Die Vorschau ließ ein gleichzeitig aktives Bild erwarten, der Lauf bestätigte genau eines. Die größte Reservierung betrug 534,04 MiB, Windows maß 351,17 MiB Prozess-RAM. Alle 16 Ergebnisse entsprachen dem Referenzsatz. Das Budget begrenzt die Summe der geschätzten Bildpuffer. Der tatsächliche Arbeitssatz umfasst zusätzlich Programmcode, Verwaltungsdaten und Codec-Bibliotheken. [Bedienung und Grenzen](cli.md#parallelverarbeitung-und-ram-budget) · [Regression für Ordner, ZIP, gespeicherte Pläne und RAM-Limit](../tests/integration/parallel_cli.py)

## Ausgangsmessung mit dem seriellen Bildkern

| Ordnerexport | Eingaben | Verifizierte Ausgaben | Gesamtlaufzeit | Eingabebilder/s | Ausgaben/s | Maximaler Prozess-RAM |
|---|---:|---:|---:|---:|---:|---:|
| PNG-Icons von 512 px auf drei Größen | 1.000 | 3.000 PNGs | 110,53 s | 9,05 | 27,14 | 41,02 MiB |
| Kamera-JPEGs auf 1.600 px lange Kante | 1.000 | 1.000 JPEGs | 644,49 s | 1,55 | 1,55 | 354,63 MiB |

Je Rezept wurde ein vollständiger Lauf gemessen, zuerst Icons, dann Fotos. Bei gleicher Zahl an Eingaben dauerte der Fotoauftrag rund 5,8-mal so lange und erreichte das 8,6-Fache der RAM-Spitze. Die Messung liefert einen Ausgangswert für die geplante Parallelverarbeitung. Die Laufzeitschwankung zwischen Wiederholungen wurde hier nicht ermittelt.

## Messaufbau am 2. Dezember 2026

Gemessen wurde der lokale Windows-x64-Release der CLI aus Commit `6e19dd772633b3c454591fba13f23d9ac578f194` auf einem AMD Ryzen 7 7800X3D mit 8 Kernen, 16 logischen Prozessoren und 63,6 GiB für Windows nutzbarem RAM (Windows 11, Build 26300). Der Bildkern bearbeitet in dieser Version ein Eingabebild nach dem anderen. Die Codecs liefen mit den Standardeinstellungen des jeweiligen Rezepts.

Für jeden Stapel startete ein neuer CLI-Prozess mit einem freien Zielordner. Die Uhr lief unmittelbar vor dem Prozessstart bis zum Prozessende. Darin enthalten sind Ordnerplanung, Lesen, Skalieren, Kodieren, die Prüfung durch den Bildkern, Schreiben der Dateien und Ausgabe des JSON-Berichts. Die Vorbereitung der Bildstapel und die nachträgliche Kontrolle des Berichts liegen außerhalb dieser Zeit. Die Durchsatzangabe zählt Eingabebilder pro Sekunde.

Windows führt über die gesamte Prozesslaufzeit Buch über den größten gleichzeitig im physischen Speicher residenten Arbeitssatz. Das Messskript liest diesen Höchstwert (`PeakWorkingSetSize`) über das offene Prozesshandle aus. Die Angabe umfasst den CLI-Prozess einschließlich seiner geladenen Bibliotheken. Datenträgercache und RAM anderer Programme sind keine eigenen Messgrößen. Für beide Läufe blieb der Windows-Dateicache aktiv.

### Icons

Aus 1.296 freigegebenen Soft-Pastell-r002-Mastern wurden 1.000 unterschiedliche PNGs mit 512 × 512 Pixeln und RGBA8 ausgewählt. Alle neun Kategorien sind proportional vertreten. Das Vorbereitungsskript prüft die SHA-256 jeder Datei gegen das Freigabemanifest. Das Rezept erzeugt je Master drei PNGs mit 64, 128 und 256 Pixeln, jeweils direkt aus dem Master, mit `smooth` und `fast_rgba`. Die 512er zählen nur als Eingaben. [Auswahlskript](../tests/benchmarks/prepare_icon_batch.py) · [Icon-Rezept](../examples/icon-katalog-kleingroessen-schnell.json)

### Fotos

Als Quellen dienen zwei öffentliche Kamerafotos aus der für die Codec-Tests festgelegten Revision von `exif-samples`. Das Vorbereitungsskript speichert das Hauptbild jedes HEIC vor der Messung als JPEG mit Qualität 95, 4:4:4 und dem eingebetteten ICC-Profil. Beide Aufnahmen behalten ihre nativen Maße von 2.566 × 3.313 bzw. 3.024 × 4.032 Pixeln. Je 500 verschiedene Dateinamen verweisen per Hardlink auf dieselben zwei JPEGs. Die CLI öffnet und verarbeitet jeden Pfad einzeln. Sie skaliert mit `smooth` auf 1.600 Pixel an der langen Kante und schreibt ein JPEG mit Qualität 85. [Vorbereitungsskript und Fotorezept](../tests/benchmarks/prepare_photo_batch.py) · [Herkunft der Kamerafotos](../tests/fixtures/README.md)

Die Wiederholung der Motive hält die Bildinhalte für spätere Vergleiche konstant und begünstigt den Dateicache. Ein Fotoordner mit 1.000 verschiedenen Aufnahmen kann andere Laufzeiten ergeben. Auch die Zahl und das Format der Ausgaben unterscheiden sich zwischen den Rezepten. Der Vergleich gilt für diese beiden Exportaufträge.

## Kontrolle der Ausgaben

Alle **3.000 PNGs** stimmten per Datei-SHA-256 mit den entsprechenden Kleinbildern der ursprünglichen, mit `smooth` erstellten r002-Lieferung überein. Je 1.000 PNG-Header bestätigten 64 × 64, 128 × 128 bzw. 256 × 256 Pixel und durchgehend RGBA mit 8 Bit je Kanal.

Alle **1.000 JPEGs** wurden von der CLI verifiziert. Die unabhängige Prüfung dekodierte je Motiv eine Ausgabe mit Pillow und bestätigte die Zielmaße von 1.239 × 1.600 bzw. 1.200 × 1.600 Pixeln, RGB und das bytegleiche ICC-Profil der jeweiligen JPEG-Quelle. Alle 500 Ausgaben pro Motiv hatten dieselbe Datei-SHA-256.

| Kennzahl zur Wiederholung | Icons | Fotos |
|---|---:|---:|
| Logische Summe der Eingabedateien | 116.878.470 B | 3.499.425.500 B |
| Geschriebene Bilddateien | 70.305.370 B | 406.192.000 B |
| Exakter Spitzenwert des Arbeitssatzes | 43.008.000 B | 371.851.264 B |
| SHA-256 des Ausgabesatzes | `0bd1d022d67689abc474dabb64320a7f96a782dd8e10425de8be886bad7dd0b0` | `34c1e4e942a8b2f39b1eb512fe31cfa61172c2ae5a3b215afd385f85616027f7` |

Für die SHA-256 des Ausgabesatzes alle relativen POSIX-Dateipfade lexikografisch sortieren. Pro Eintrag den UTF-8-Pfad, ein Nullbyte und den 32 Byte langen SHA-256-Dateihash aneinanderhängen und darüber SHA-256 bilden. Damit lassen sich auch künftige parallele Läufe auf identische Dateinamen und Inhalte prüfen. Die SHA-256 der gemessenen EXE lautet `1568d29f12d479e124460de75c2cd002ef196dc1df5d63089b1d2a5a9e5b3a1c`.

## Messung wiederholen

Benötigt werden die Release-CLI, CPython ab 3.11 und für die Vorbereitung der Kamerafotos Pillow 13.0.0 und pillow-heif 1.9.0. Die Katalogquellen liegen lokal. Die beiden HEIC-Dateien sind im verlinkten Herkunftsnachweis mit ihrer Revision angegeben. Für jede Wiederholung einen neuen Laufordner verwenden und die beiden Aufrufe nacheinander ausführen.

```powershell
python tests/benchmarks/prepare_icon_batch.py "D:\Icon Katalog" target/vergleich/icons
python tests/benchmarks/prepare_photo_batch.py IMG_5195.HEIC iphone_13_pro_max.HEIC target/vergleich/kamera
$cli = 'target/release/compression-tool.exe'
python tests/benchmarks/cli_batch.py --cli $cli --recipe examples/icon-katalog-kleingroessen-schnell.json --input target/vergleich/icons --run-dir target/vergleich/lauf-icons --expected-inputs 1000 --outputs-per-input 3
python tests/benchmarks/cli_batch.py --cli $cli --recipe target/vergleich/kamera/recipe.json --input target/vergleich/kamera/inputs --run-dir target/vergleich/lauf-fotos --expected-inputs 1000 --outputs-per-input 1
```

In jedem Laufordner liegen die Bilder unter `export`. `cli-report.json` enthält den vollständigen CLI-Bericht. Das Messskript prüft den Abschlussstatus, die Zahl der Quellen, die Zahl verifizierter Ausgaben je Quelle und die Dateigrößen auf dem Datenträger. Ein erfolgreicher Lauf enthält außerdem `metrics.json` mit Zeit, Durchsatz, Speichermaximum in Bytes und MiB sowie den SHA-256-Werten von CLI, Rezept und Ausgabesatz. [Messskript](../tests/benchmarks/cli_batch.py)

## Parallelmessung wiederholen

Mit dem neuen Release im selben Verzeichnis wie oben die vorbereiteten Quellen verwenden. Die Skriptoption `--expected-output-sha256` prüft alle geschriebenen Dateinamen und Inhalte gegen den Referenzsatz. Eine Abweichung beendet den jeweiligen Versuch mit einem Fehlercode.

```powershell
foreach ($n in 1, 8, 16) {
    python tests/benchmarks/cli_batch.py --cli $cli --recipe examples/icon-katalog-kleingroessen-schnell.json --input target/vergleich/icons --run-dir "target/vergleich/icons-$n" --expected-inputs 1000 --outputs-per-input 3 --threads $n --ram-mib 12288 --expected-output-sha256 0bd1d022d67689abc474dabb64320a7f96a782dd8e10425de8be886bad7dd0b0
    if ($LASTEXITCODE) { throw "Icon-Lauf fehlgeschlagen" }
}
foreach ($n in 1, 8, 16) {
    python tests/benchmarks/cli_batch.py --cli $cli --recipe target/vergleich/kamera/recipe.json --input target/vergleich/kamera/inputs --run-dir "target/vergleich/fotos-$n" --expected-inputs 1000 --outputs-per-input 1 --threads $n --ram-mib 12288 --expected-output-sha256 34c1e4e942a8b2f39b1eb512fe31cfa61172c2ae5a3b215afd385f85616027f7
    if ($LASTEXITCODE) { throw "Foto-Lauf fehlgeschlagen" }
}
```
