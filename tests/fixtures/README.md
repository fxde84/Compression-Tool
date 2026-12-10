# Referenzdateien für die Integrationstests

**Deutsch** · [English](README.en.md)

## Photoshop-Referenzen

Der Standardtest `tests/integration/psd_cli.py` erzeugt eine PSD mit Ebenen und das zugehörige Vergleichsbild in einem temporären Ordner. Für den Zusatztest mit `--photoshop-samples ORDNER` brauchst du drei PSD-Dateien und ein PNG aus dem öffentlichen Testarchiv von psd-tools. Lade die vier unten verlinkten Dateien herunter und speichere sie mit ihren ursprünglichen Namen im selben Ordner. Der Test gleicht ihre SHA-256-Prüfsummen ab und läuft dann offline.

- Das aus [adjustment_clipping.psd](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/adjustments/adjustment_clipping.psd) exportierte Gesamtbild wird mit dem [zugehörigen PNG](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/adjustments/adjustment_clipping.png) Pixel für Pixel verglichen.
- [knockout-deep-nobg.psd](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/transparency/knockout-deep-nobg.psd) enthält ein halbtransparentes blaues Motiv in einer Ebenengruppe. Der Test prüft die tatsächlichen RGBA-Werte nach dem Entfernen der weißen Mattierung.
- [background-red-opacity-80.psd](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/background-red-opacity-80.psd) dient zum Vergleich einer größeren Komposition mit der unabhängigen Dekodierung durch Pillow.

## OBS Hybrid MP4

`obs-hybrid-2spuren.mp4` wurde mit OBS Studio 33.0.3 im Format Hybrid-MP4 aufgenommen und regulär beendet. Als Quellen dienten ein generiertes bewegtes FFmpeg-Testbild mit 160 × 90 Pixeln bei 15 Bildern/s und zwei Sinustöne. Das Video ist in H.264 (SDR) kodiert. Die beiden AAC-Tonspuren enthalten unterschiedliche Töne. Anhand der Frequenz prüft der Test, ob die gewählte Spur im Export enthalten ist. „Spiel“ hat 440 Hz, „Mikrofon“ 880 Hz. [Lokaler Exporttest](../integration/video_cli.py)

## Fotoreferenzen für AVIF und HEIC

`avif-astronaut.png` zeigt die Astronautin Eileen Collins. scikit-image stellt dieses gemeinfreie NASA-Foto als Testbild bereit. Es dient als reproduzierbares RGB-Fotomotiv für Dateigröße und Farbabweichung. [Herkunft und Freigabe](https://scikit-image.org/docs/stable/api/skimage.data.html#skimage.data.astronaut) · [Originalbild aus scikit-image 0.24.0](https://raw.githubusercontent.com/scikit-image/scikit-image/v0.24.0/skimage/data/astronaut.png)

Die Originaldatei hat die SHA-256-Prüfsumme `88431cd9653ccd539741b555fb0a46b61558b301d4110412b5bc28b5e3ea6cb5`. Für die Testkopie wandelt Pillow 13.0.0 das Foto in RGB um und verkleinert es mit dem Lanczos-Filter auf 192 × 192 Pixel. Der Integrationstest liest die mitgelieferte Kopie offline.

```python
from PIL import Image

with Image.open("astronaut.png") as source:
    reference = source.convert("RGB").resize((192, 192), Image.Resampling.LANCZOS)
    reference.info.clear()
    reference.save("avif-astronaut.png")
```

## Kameraoriginale für den HEIC-Import

Der HEIC-Test erzeugt seine Orientierungs-, Farbprofil-, Transparenz- und Kachelreferenzen offline. Mit zwei zusätzlichen Kameraoriginalen prüft er den Formatwechsel für eine Aufnahme vom iPhone 11 Pro Max und die Meldung für ein Foto vom iPhone 13 Pro Max mit zusätzlichem Bild. Die Prüfsummen beider Quelldateien sind im Test hinterlegt. GitHub Actions bezieht beide Dateien aus der festgelegten Revision des öffentlichen EXIF-Beispielarchivs. [iPhone 11 Pro Max](https://github.com/ianare/exif-samples/blob/5332a9cf0220e9c6c93f88a187daa90808051e10/heic/IMG_5195.HEIC) · [iPhone 13 Pro Max](https://github.com/ianare/exif-samples/blob/5332a9cf0220e9c6c93f88a187daa90808051e10/heic/mobile/iphone_13_pro_max.HEIC)

```sh
python tests/integration/heic_cli.py target/release/compression-tool.exe --camera-samples IMG_5195.HEIC iphone_13_pro_max.HEIC
```

## Prüfbogen der Windows-App

`pruefbogen-windows.png` zeigt den Prüfbogen mit den generierten Testbildern aus `desktop_proof.py`. Der [Leistungsvergleich für die PNG-Kompression](../benchmarks/adaptive_png.py) verwendet diese Aufnahme als Beispiel für einen Screenshot. Mit der gebauten Windows-App kannst du den Prüfbogen erneut aufnehmen.

```powershell
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe --proof-only --screenshot target/pruefbogen-windows.png
```
