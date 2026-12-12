# FX Compress & Convert

[English](README.md) · **Deutsch**

Mit FX Compress & Convert kannst du Bilder, Videos und Audiodateien auf deinem Windows-PC verkleinern und umwandeln. Exportiere zum Beispiel mehrere Photoshop-Grafiken als WebP oder bereite eine OBS-Aufnahme mit der gewünschten Tonspur für ein Uploadlimit von 25 MB vor.

**[Für Windows herunterladen](https://github.com/fxde84/FX-Compress-and-Convert/releases/latest)** · [Handbuch öffnen](docs/handbuch.md) · **[Roadmap](ROADMAP.md)**

Die Downloadseite bietet die stabile Windows-Version. Die Aufnahmen unten zeigen den Entwicklungsstand. [Screenshot-Galerie](docs/screenshots/README.de.md)

![Bildvorschau mit PNG-Original und verlustfreier WebP-Variante](docs/screenshots/development/comparison-de.png)

## Was möchtest du exportieren?

| Bereich | Was du damit machen kannst | Screenshots |
| --- | --- | --- |
| **Bilder** | Die Dateigröße eines PNG bei gleicher Auflösung reduzieren, das Gesamtbild einer Photoshop-Datei (PSD) als WebP speichern oder ein Bild in mehreren Größen ausgeben. Die Vorschau zeigt Original und Ausgabe nebeneinander. | [Ansehen](docs/screenshots/development/images-de.png) |
| **Video** | H.264-Aufnahmen aus OBS im MP4- oder MKV-Format einzeln oder gemeinsam als MP4 oder WebM exportieren. Pro Aufnahme kannst du eine Tonspur und eine maximale Dateigröße in MB festlegen. Nach dem Export siehst du, wie groß die fertige Datei ist. | [Ansehen](docs/screenshots/development/video-de.png) |
| **Audio** | Eine Sprachaufnahme, etwa eine 16-Bit-WAV-Datei mit PCM-Ton, verlustfrei als FLAC speichern. Für kleinere Dateien stehen MP3, M4A (AAC) und Opus zur Wahl. Für die Weiterbearbeitung kannst du unkomprimiertes WAV ausgeben. | [Ansehen](docs/screenshots/development/audio-de.png) |

Du arbeitest von links nach rechts. Wähle zuerst deine Dateien aus. Lege in der Mitte Format und Ziel fest. Rechts prüfst und startest du den Export. Wenn du den Reiter wechselst, bleiben deine Auswahl und Einstellungen erhalten.

**Im Entwicklungsstand:** Drehe Bilder und bestimme den Ausschnitt je Ausgabevariante. Bearbeite Angaben im gemeinsamen Metadatenreiter und exportiere eine separate Kopie. [Drehen und zuschneiden](docs/screenshots/development/rotate-and-crop-de.png) · [Metadaten](docs/screenshots/development/metadata-de.png)

## Unter Windows starten

- **Für deinen eigenen PC** wählst du auf der Downloadseite die Datei, deren Name auf `Windows-x64-Setup.exe` endet. Starte das Setup und folge dem Assistenten. Danach findest du **FX Compress & Convert** im Startmenü. Die App lässt sich unter **Einstellungen → Apps** deinstallieren. Deine Einstellungen und exportierten Dateien bleiben dabei erhalten.
- **Für einen USB-Stick oder die Nutzung ohne Installation** wählst du die Datei, deren Name auf `Windows-x64-portabel.zip` endet. Entpacke das ZIP vollständig in einen Ordner, in dem du Dateien speichern kannst. Öffne dort `compression-desktop.exe`. Wenn du die App mitnehmen möchtest, beende sie und kopiere den ganzen Ordner. Er enthält auch deine Einstellungen und Protokolle im Unterordner `Daten`.

Beide Downloads enthalten die Medienwerkzeuge FFmpeg und FFprobe. Für die Oberfläche nutzt die App die **Microsoft Edge WebView2 Runtime**. Fehlt sie auf deinem PC, kannst du über den Starthinweis die Downloadseite von Microsoft öffnen.

## Anleitungen und Entwicklung

- [Handbuch für die Windows-App](docs/handbuch.md) – Rezepte anlegen, Vorschauen vergleichen und Stapelaufträge verarbeiten.
- [Kommandozeile für Windows und Linux](docs/cli.md) – dieselben Aufträge in Skripten ausführen und Berichte auswerten.
- [Lokaler MCP-Server](docs/mcp.md) – Medienverarbeitung automatisieren und die erlaubten Quell- und Zielordner festlegen.
- [Windows-App bauen](docs/handbuch.md#windows-app-bauen-und-prüfen) und [lokal testen](docs/handbuch.md#lokal-testen) – vom Quellcode zur geprüften Anwendung.

## Lizenz

Der eigene Programmcode von FX Compress & Convert steht unter der [MIT-Lizenz](LICENSE). Die Lizenzhinweise für mitgelieferte Komponenten wie FFmpeg und FFprobe findest du im Ordner `licenses` der Windows-Version.
