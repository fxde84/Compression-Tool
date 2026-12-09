# FX Compress & Convert

Mit FX Compress & Convert bereitest du Bilder, OBS-Aufnahmen und Audiodateien für den Upload vor. Du kannst zum Beispiel einen Ordner mit Photoshop-Grafiken als WebP ausgeben oder aus einer Aufnahme nur die gewünschte Tonspur ins fertige Video übernehmen. Die App verarbeitet deine Dateien lokal auf deinem Windows-PC.

[Windows-Versionen auf GitHub](https://github.com/fxde84/Compression-Tool/releases) · [Handbuch](docs/handbuch.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/vergleich-dunkel.png">
  <img src="docs/screenshots/vergleich-hell.png" alt="Das Motiv Abendlicht als PNG und WebP nebeneinander im Bildvergleich. Beide Bilder sind 1536 × 864 Pixel groß.">
</picture>

Beim Beispielbild „Abendlicht“ sinkt die Dateigröße durch den verlustfreien WebP-Export von 11.080 auf 3.282 Byte. Das Bild behält seine 1536 × 864 Pixel. [Vergleich in Hell](docs/screenshots/vergleich-hell.png) · [Vergleich in Dunkel](docs/screenshots/vergleich-dunkel.png)

## Was möchtest du exportieren?

| Bereich | Was du damit machen kannst | Fenster in voller Größe |
| --- | --- | --- |
| **Bilder** | PNGs verkleinern, das gespeicherte Gesamtbild einer Photoshop-Datei als WebP exportieren oder pro Bild mehrere Größen erzeugen. In der Vorschau kannst du Original und Ausgabe vergleichen. | [Hell](docs/screenshots/bilder-hell.png) · [Dunkel](docs/screenshots/bilder-dunkel.png) |
| **Video** | OBS-Aufnahmen aus MP4 oder MKV einzeln oder im Stapel als MP4 oder WebM exportieren. Für jede Aufnahme kannst du eine Tonspur wählen und ein Uploadlimit in MB setzen. Nach dem Export siehst du die tatsächliche Dateigröße. | [Hell](docs/screenshots/video-hell.png) · [Dunkel](docs/screenshots/video-dunkel.png) |
| **Audio** | Sprachaufnahmen als FLAC verlustfrei speichern oder für kleinere Dateien MP3, M4A (AAC) oder Opus wählen. WAV steht für die Weiterbearbeitung zur Verfügung. | [Hell](docs/screenshots/audio-hell.png) · [Dunkel](docs/screenshots/audio-dunkel.png) |

<p>
  <a href="docs/screenshots/video-dunkel.png"><img src="docs/screenshots/video-dunkel.png" width="49%" alt="Video in Dunkel. Eine OBS-Aufnahme mit Mikrofonspur und einem Limit von 2 MB wurde als WebM exportiert."></a>
  <a href="docs/screenshots/audio-hell.png"><img src="docs/screenshots/audio-hell.png" width="49%" alt="Audio in Hell. Die App zeigt den Größenvergleich für den Export einer WAV-Aufnahme als MP3 mit 128 kbit/s."></a>
</p>

Links wählst du die Dateien, in der Mitte legst du Format und Ziel fest, rechts prüfst und startest du den Export. Wenn du zwischen den drei Bereichen wechselst, bleiben deine Auswahl und Einstellungen erhalten.

## Unter Windows starten

- **Setup für den eigenen PC.** Lade im Release die Datei mit der Endung `Windows-x64-Setup.exe` herunter und führe sie aus. Sie installiert die App für dein Windows-Konto. Danach öffnest du **FX Compress & Convert** über das Startmenü. Unter **Einstellungen → Apps** kannst du sie deinstallieren. Deine Einstellungen und Exporte bleiben erhalten.
- **Portables ZIP für einen Ordner oder USB-Stick.** Entpacke die Datei mit der Endung `Windows-x64-portabel.zip` vollständig in einen beschreibbaren Ordner und öffne `compression-desktop.exe`. Zum Mitnehmen beendest du die App und kopierst den ganzen Ordner. Einstellungen und Protokolle liegen darin unter `Daten`.

Beide Downloads enthalten FFmpeg und FFprobe. Die Oberfläche benötigt die **Microsoft Edge WebView2 Runtime**. Fehlt sie, führt dich der Hinweis beim Start zur Downloadseite von Microsoft. Ziehe deine Dateien ins Fenster, um den passenden Arbeitsbereich zu öffnen.

## Anleitungen und Entwicklung

- [Handbuch für die Windows-App](docs/handbuch.md) – Rezepte anlegen, Vorschauen vergleichen und Stapelaufträge verarbeiten.
- [Kommandozeile für Windows und Linux](docs/cli.md) – dieselben Aufträge in Skripten ausführen und Berichte auswerten.
- [Lokalen MCP-Server einrichten](docs/mcp.md) – einem kompatiblen Assistenten Zugriff auf ausgewählte Arbeitsordner geben.
- [Windows-App bauen](docs/handbuch.md#windows-app-bauen-und-prüfen) und [lokal testen](docs/handbuch.md#lokal-testen) – vom Quellcode zur geprüften Anwendung.

## Lizenz

Der eigene Programmcode von FX Compress & Convert steht unter der [MIT-Lizenz](LICENSE). Die Lizenzhinweise für mitgelieferte Komponenten wie FFmpeg und FFprobe findest du im Ordner `licenses` der Windows-Version.
