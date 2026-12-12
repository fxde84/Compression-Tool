# Referenznamen für gespeicherte Rezepte

[English](README.en.md) · **Deutsch**

In `referenz.json` steht für jedes Testfoto, welche Zielpfade frühere Windows-Versionen in der Vorschau angezeigt und beim Export verwendet haben. Der Test verwendet diese gespeicherten Ergebnisse als Referenz und läuft offline.

| Rezept | Herkunft und geprüfte Eigenschaften |
| --- | --- |
| `mehrgroessen.json` | Unveränderte Kopie des ursprünglichen Beispielrezepts. Vier Größen behalten Namen und Unterordner. [Build 298f142](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46182619915) |
| `masse-uhr.json` | Namensmuster aus dem damaligen Referenztest. Zwei Varianten kombinieren sichtbare Originalmaße, Zielmaße, Dateiendung und Exportzeit. Eine dritte verwendet eine eigene Vorlage mit wörtlichen Klammern um später eingeführte Bausteine. [Build 298f142](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46182619915) |
| `fotonamen.json` | Unveränderte Kopie des damaligen Fotorezepts. Es kombiniert Stapeltitel, Aufnahmedatum und Bildtitel. Beim zweiten Foto übernimmt es die laufende Nummer `002`. [Build fe462ef](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46190228083) |
| `dateiangaben.json` | Die Quellordner werden beim Export weggelassen. Die Varianten landen in `Original` und `Web`. Die Namen prüfen unter anderem laufende Nummer, Dateidatum und Dateigröße. [Build 363ccf6](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/46192602671) |

Der Fall `foto-mit-groesse` lädt `fotonamen.json` und speichert eine Kopie mit `{size_bytes}` vor dem Aufnahmedatum. Auch dafür liegen die tatsächlich exportierten Namen aus dem Build `363ccf6` vor.

## Referenzfotos

`Sommerreise.zip` enthält zwei unterschiedliche Ausschnitte des mitgelieferten NASA-Fotos. Beide heißen `DSC_4822.jpg`. Die Fotos liegen in verschiedenen Unterordnern und unterscheiden sich in Ausrichtung und Aufnahmedatum. Der Test sortiert nach Pfad. Dadurch wird das zuerst im ZIP gespeicherte Foto als zweites verarbeitet. Es hat keinen Bildtitel. Die ZIP-Einträge enthalten feste Erstellungs- und Zugriffsdaten. Das mitgelieferte Archiv hält auch die JPEG-Bytegrößen plattformübergreifend fest. [Herkunft des Fotomotivs](../README.md#fotoreferenzen-für-avif-und-heic)

Das Archiv lässt sich mit dem im Projekt verwendeten Pillow 13.0.0 nachbauen. Die Prüfsumme der Referenz steht in `referenz.json`.

```sh
python tests/fixtures/recipe-compat/make_album.py Sommerreise.zip
```

## Vergleich ausführen

`cargo test --release --locked --workspace` prüft das Uhrzeit-Rezept mit genau der UTC-Sekunde des historischen Exports. Der reguläre CLI-Test liest alle Rezepte ein und vergleicht je Foto die geplanten, gemeldeten und auf der Festplatte vorhandenen Zielpfade. Bei Namensmustern mit Exportzeit müssen alle Ausgaben eines Laufs denselben Zeitstempel enthalten. Er muss zwischen Beginn und Ende der Planung liegen.

```sh
python tests/integration/recipe_compat_cli.py target/release/compression-tool.exe
```

Für einen erneuten Direktvergleich kann je ein ausführbares Programm aus den verlinkten Builds unter `VERZEICHNIS/<siebenstellige Commit-ID>/` abgelegt und `--history-dir VERZEICHNIS` angehängt werden. Unter Linux lautet der Programmname `compression-tool`.
