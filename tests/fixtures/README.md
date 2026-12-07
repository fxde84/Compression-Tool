# Referenzdateien für die Integrationstests

## OBS Hybrid MP4

`obs-hybrid-2spuren.mp4` ist eine regulär finalisierte Aufnahme des Hybrid-MP4-Muxers von OBS Studio 33.0.3. Als Quellen dienten ein generiertes bewegtes FFmpeg-Testbild mit 160 × 90 Pixeln bei 15 Bildern/s und zwei Sinustöne. OBS kodierte H.264 in SDR und zwei AAC-Spuren, „Spiel“ mit 440 Hz und „Mikrofon“ mit 880 Hz. Sie lassen sich nach dem Export anhand der dekodierten Frequenz voneinander unterscheiden. [Lokaler Exporttest](../integration/video_cli.py)

## Fotoreferenzen für AVIF und HEIC

`avif-astronaut.png` zeigt die Astronautin Eileen Collins. Das NASA-Foto gehört zur gemeinfreien Bildsammlung von scikit-image. Es dient als reproduzierbares RGB-Fotomotiv für Dateigröße und Farbabweichung. [Herkunft und Freigabe](https://scikit-image.org/docs/stable/api/skimage.data.html#skimage.data.astronaut) · [Originalbild aus scikit-image 0.24.0](https://raw.githubusercontent.com/scikit-image/scikit-image/v0.24.0/skimage/data/astronaut.png)

Die Originaldatei hat die SHA-256-Prüfsumme `88431cd9653ccd539741b555fb0a46b61558b301d4110412b5bc28b5e3ea6cb5`. Für die Testkopie verwendet Pillow 13.0.0 RGB und Lanczos. Der Integrationstest liest die mitgelieferte Kopie offline.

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
