# Roadmap für FX Compress & Convert

[English](docs/en/roadmap.md) · **Deutsch** · [Zurück zur Startseite](README.de.md) · [Veröffentlichte Versionen](https://github.com/fxde84/FX-Compress-and-Convert/releases)

Wie klein kann eine Datei werden, ohne dass feine Bildränder, gut lesbare Schrift oder die gewünschte Tonspur verloren gehen? Die nächsten Verbesserungen sollen dir diese Entscheidung direkt beim Export erleichtern.

| Reihenfolge | Schwerpunkt | Beispiel |
| --- | --- | --- |
| [Als Nächstes](#als-nächstes) | WebP, OBS und AVIF | Bei einer Aufnahme nur die gewünschte Tonspur behalten |
| [Danach](#danach) | Bildqualität, Video und Audio | In einem Stapel gezielt die Bilder mit auffälligen Kanten ansehen |
| [Später](#später) | Automatische Auswahl und gemeinsame Ausgaben | Einen Clip, Vorschaubilder und Ton zusammen unter ein Uploadlimit bringen |

Die Reihenfolge zeigt den aktuellen Plan. Termine und Versionsnummern stehen noch nicht fest. Welche Funktionen du schon nutzen kannst, erfährst du in den [Versionshinweisen](https://github.com/fxde84/FX-Compress-and-Convert/releases) und im [Handbuch](docs/handbuch.md).

## Als Nächstes

### WebP-Dateien verlustfrei verkleinern

Für ein transparentes Logo sollen mehrere Einstellungen zur Auswahl stehen. FX soll die Ergebnisse vergleichen und die kleinste geprüfte Datei behalten. Farben und Deckkraft müssen dabei bis zum letzten Pixel übereinstimmen, auch an weichen Rändern. Im Ergebnis sollst du sehen, wie viel Speicherplatz die zusätzliche Rechenzeit gespart hat.

### OBS-Aufnahmen ohne erneute Kodierung exportieren

Du möchtest aus einer Aufnahme den Spielton behalten und die Mikrofonspur weglassen. Wenn Bild und ausgewählter Ton zum MP4-Ziel passen, soll FX beide direkt übernehmen können. Passt die Datei anschließend nicht ins Uploadlimit, sollst du entscheiden können, ob FX neu kodieren darf.

### AVIF öffnen und mit Größenlimit speichern

AVIF gibt es bereits als Ausgabeformat. Als Erstes sollen sich auch einzelne AVIF-Bilder öffnen und etwa in PNG oder WebP umwandeln lassen. Danach sollst du beim AVIF-Export eine maximale Dateigröße festlegen können. Falls das Bild bei deinen Vorgaben zu groß bleibt, soll FX die kleinste getestete Größe anzeigen.

## Danach

| Bereich | Was du damit machen kannst |
| --- | --- |
| **Fotos und Grafiken** | Für Fotos, Bildschirmaufnahmen und Grafiken passende JPEG- und PNG-Einstellungen vergleichen. So kannst du bei einem Foto Platz sparen und bei einer Grafik kleine farbige Schrift schützen. |
| **Qualitätsprüfung** | Wichtige Stellen einmal markieren und über mehrere Ausgabegrößen hinweg prüfen. Eine Detailansicht soll zeigen, ob ein Rand beim Verkleinern oder erst beim Komprimieren auffällig wurde. |
| **Video** | Weitere Aufnahmen in AV1 und HEVC öffnen, AV1 als Ausgabe wählen und geeignete Grafikhardware für schnellere Exporte nutzen. Die verfügbaren Optionen hängen von deinem Gerät ab. |
| **Audio** | Tonspuren einzeln aus einer Aufnahme speichern, Lautheit und Spitzenpegel prüfen und die Lautstärke auf Wunsch angleichen. |

## Später

### Passende Einstellungen automatisch finden

Du legst fest, welche Formate erlaubt sind, was erhalten bleiben muss und wie groß die Datei sein darf. FX soll passende Varianten testen und die Auswahl begründen. Wenn keine Variante alle Vorgaben erfüllt, sollst du sehen, woran es liegt.

### Mehrere Ergebnisse aus einer Quelle

Ein einziger Auftrag soll aus derselben OBS-Aufnahme ein Video mit Spielton, die Mikrofonspur als Audiodatei und eine stumme Videofassung erzeugen können. Vor dem Start sollst du jede Spur und jeden Zielpfad prüfen können.

### Ein Größenlimit für das gesamte Paket

Wenn dein Upload insgesamt 25 MB umfassen darf, sollen Video, Bilder und Ton ein gemeinsames Größenlimit bekommen. Du bestimmst, welche Dateien unverändert bleiben müssen. Bei einem ZIP soll die Größe des fertigen Archivs zählen.

## Weitere Ideen

Diese Möglichkeiten werden geprüft. Ihre Reihenfolge ist offen.

- Überwachte Ordner und ein Schnellzugriff im Windows-Explorer für wiederkehrende Aufgaben
- Bildrezepte mit Spiegelung, Hintergrundfarbe, frei gewähltem Bildausschnitt und Wasserzeichen
- Mehr Optionen für animierte Bilder, JPEG XL, Videoschnitt und Untertitel
- Vor einem erneuten Export prüfen, welche Dateien sich durch neue Kompressionseinstellungen verändern würden
- Bilder für Webseiten in mehreren Größen mit passenden HTML-Beispielen ausgeben

## Was bleibt

Die Verarbeitung bleibt lokal. Bei Bildern bleibt verlustfreie Kompression die Voreinstellung. Änderungen an Bildmaßen, Qualität oder Tonspuren sollen für dich vor dem Export nachvollziehbar sein.

[Eine Idee oder einen Anwendungsfall vorschlagen](https://github.com/fxde84/FX-Compress-and-Convert/issues) · [Zum Handbuch](docs/handbuch.md)
