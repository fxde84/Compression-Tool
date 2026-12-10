# FX Compress & Convert

**Deutsch** · [English](README.en.md)

Mit FX Compress & Convert kannst du Bilder, Videos und Audiodateien auf deinem Windows-PC verkleinern und umwandeln. Exportiere zum Beispiel mehrere Photoshop-Grafiken als WebP oder bereite eine OBS-Aufnahme mit der gewünschten Tonspur für ein Uploadlimit von 25 MB vor.

**[Für Windows herunterladen](https://github.com/fxde84/FX-Compress-and-Convert/releases/latest)** · [Handbuch öffnen](docs/handbuch.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/vergleich-dunkel.png">
  <img src="docs/screenshots/vergleich-hell.png" alt="Das Motiv Abendlicht als PNG und WebP nebeneinander im Bildvergleich. Beide Bilder sind 1536 × 864 Pixel groß.">
</picture>

Beim Beispielbild „Abendlicht“ sinkt die Dateigröße durch den verlustfreien WebP-Export von 11.080 auf 3.282 Byte. Das Bild behält seine 1536 × 864 Pixel. [Vergleich in Hell](docs/screenshots/vergleich-hell.png) · [Vergleich in Dunkel](docs/screenshots/vergleich-dunkel.png)

## Was möchtest du exportieren?

| Bereich | Was du damit machen kannst | Screenshots |
| --- | --- | --- |
| **Bilder** | Die Dateigröße eines PNG bei gleicher Auflösung reduzieren, das Gesamtbild einer Photoshop-Datei (PSD) als WebP speichern oder ein Bild in mehreren Größen ausgeben. Die Vorschau zeigt Original und Ausgabe nebeneinander. | [Hell](docs/screenshots/bilder-hell.png) · [Dunkel](docs/screenshots/bilder-dunkel.png) |
| **Video** | H.264-Aufnahmen aus OBS im MP4- oder MKV-Format einzeln oder gemeinsam als MP4 oder WebM exportieren. Pro Aufnahme kannst du eine Tonspur und eine maximale Dateigröße in MB festlegen. Nach dem Export siehst du, wie groß die fertige Datei ist. | [Hell](docs/screenshots/video-hell.png) · [Dunkel](docs/screenshots/video-dunkel.png) |
| **Audio** | Eine Sprachaufnahme, etwa eine 16-Bit-WAV-Datei mit PCM-Ton, verlustfrei als FLAC speichern. Für kleinere Dateien stehen MP3, M4A (AAC) und Opus zur Wahl. Für die Weiterbearbeitung kannst du unkomprimiertes WAV ausgeben. | [Hell](docs/screenshots/audio-hell.png) · [Dunkel](docs/screenshots/audio-dunkel.png) |

<p>
  <a href="docs/screenshots/video-dunkel.png"><img src="docs/screenshots/video-dunkel.png" width="49%" alt="Video in Dunkel. Eine OBS-Aufnahme mit Mikrofonspur und einem Limit von 2 MB wurde als WebM exportiert."></a>
  <a href="docs/screenshots/audio-hell.png"><img src="docs/screenshots/audio-hell.png" width="49%" alt="Audio in Hell. Die App zeigt den Größenvergleich für den Export einer WAV-Aufnahme als MP3 mit 128 kbit/s."></a>
</p>

Du arbeitest von links nach rechts. Wähle zuerst deine Dateien aus. Lege in der Mitte Format und Ziel fest. Rechts prüfst und startest du den Export. Wenn du den Reiter wechselst, bleiben deine Auswahl und Einstellungen erhalten.

## Unter Windows starten

- **Für deinen eigenen PC** wählst du auf der Downloadseite die Datei, deren Name auf `Windows-x64-Setup.exe` endet. Starte das Setup und folge dem Assistenten. Danach findest du **FX Compress & Convert** im Startmenü. Die App lässt sich unter **Einstellungen → Apps** deinstallieren. Deine Einstellungen und exportierten Dateien bleiben dabei erhalten.
- **Für einen USB-Stick oder die Nutzung ohne Installation** wählst du die Datei, deren Name auf `Windows-x64-portabel.zip` endet. Entpacke das ZIP vollständig in einen Ordner, in dem du Dateien speichern kannst. Öffne dort `compression-desktop.exe`. Wenn du die App mitnehmen möchtest, beende sie und kopiere den ganzen Ordner. Er enthält auch deine Einstellungen und Protokolle im Unterordner `Daten`.

Beide Downloads enthalten die Medienwerkzeuge FFmpeg und FFprobe. Für die Oberfläche nutzt die App die **Microsoft Edge WebView2 Runtime**. Fehlt sie auf deinem PC, kannst du über den Starthinweis die Downloadseite von Microsoft öffnen.

## Anleitungen und Entwicklung

- [Handbuch für die Windows-App](docs/handbuch.md) – Rezepte anlegen, Vorschauen vergleichen und Stapelaufträge verarbeiten.
- [Kommandozeile für Windows und Linux](docs/cli.md) – dieselben Aufträge in Skripten ausführen und Berichte auswerten.
- [Automatisierung mit einem KI-Assistenten](docs/mcp.md) – den lokalen MCP-Server einrichten und die Ordner auswählen, auf die der Assistent zugreifen darf.
- [Windows-App bauen](docs/handbuch.md#windows-app-bauen-und-prüfen) und [lokal testen](docs/handbuch.md#lokal-testen) – vom Quellcode zur geprüften Anwendung.

## Lizenz

Der eigene Programmcode von FX Compress & Convert steht unter der [MIT-Lizenz](LICENSE). Die Lizenzhinweise für mitgelieferte Komponenten wie FFmpeg und FFprobe findest du im Ordner `licenses` der Windows-Version.
