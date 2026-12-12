# Integration test reference files

**English** · [Deutsch](README.md)

## Photoshop references

The default `tests/integration/psd_cli.py` test generates a layered PSD and a matching reference image in a temporary directory. To run the optional `--photoshop-samples DIRECTORY` test, download the following PSDs and PNG from the public psd-tools test archive into one folder, using their original filenames. The test verifies their SHA-256 digests and then runs offline.

- Compares the composite from [adjustment_clipping.psd](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/adjustments/adjustment_clipping.psd) against the [reference PNG](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/adjustments/adjustment_clipping.png), pixel by pixel.
- [knockout-deep-nobg.psd](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/transparency/knockout-deep-nobg.psd) has a semitransparent blue shape in a layer group. The test checks its RGBA values after removing the white matte.
- [background-red-opacity-80.psd](https://github.com/psd-tools/psd-tools/blob/a0c34362c58ed76847bf0fd2979c4592d74f643b/tests/psd_files/background-red-opacity-80.psd) checks a larger composite against Pillow's independent decoding.

## OBS Hybrid MP4

`obs-hybrid-2spuren.mp4` is a finalized OBS Studio 33.0.3 Hybrid MP4 recording. It contains a moving FFmpeg test pattern at 160 × 90 pixels and 15 fps, encoded as H.264 SDR, and two AAC audio tracks. The test identifies the chosen track by its tone. `Spiel` is 440 Hz and `Mikrofon` is 880 Hz. [Local video export test](../integration/video_cli.py)

## AVIF and HEIC photo references

`avif-astronaut.png` shows astronaut Eileen Collins. scikit-image distributes this public-domain NASA photo as a fixture. It provides reproducible RGB colors and content for size and pixel comparisons. [Provenance and license](https://scikit-image.org/docs/stable/api/skimage.data.html#skimage.data.astronaut) · [Original from scikit-image 0.24.0](https://raw.githubusercontent.com/scikit-image/scikit-image/v0.24.0/skimage/data/astronaut.png)

The original SHA-256 is `88431cd9653ccd539741b555fb0a46b61558b301d4110412b5bc28b5e3ea6cb5`. Pillow 13.0.0 converts the fixture to RGB and downsamples it to 192 × 192 with Lanczos. The integration test reads the bundled copy offline.

```python
from PIL import Image

with Image.open("astronaut.png") as source:
    reference = source.convert("RGB").resize((192, 192), Image.Resampling.LANCZOS)
    reference.info.clear()
    reference.save("avif-astronaut.png")
```

## Camera originals for HEIC import

The HEIC test generates fixtures for orientation, color profiles, transparency, and image tiles offline. Optional camera files check conversion for an iPhone 11 Pro Max photo and the message shown for an iPhone 13 Pro Max file containing an additional image. The test pins both input digests. GitHub Actions fetches the originals from the pinned EXIF samples revision. [iPhone 11 Pro Max](https://github.com/ianare/exif-samples/blob/5332a9cf0220e9c6c93f88a187daa90808051e10/heic/IMG_5195.HEIC) · [iPhone 13 Pro Max](https://github.com/ianare/exif-samples/blob/5332a9cf0220e9c6c93f88a187daa90808051e10/heic/mobile/iphone_13_pro_max.HEIC)

```sh
python tests/integration/heic_cli.py target/release/compression-tool.exe --camera-samples IMG_5195.HEIC iphone_13_pro_max.HEIC
```

## Windows proof sheet

`pruefbogen-windows.png` shows the proof sheet for the generated inputs in `desktop_proof.py`. The [PNG compression benchmark](../benchmarks/adaptive_png.py) uses it as a screenshot example. To regenerate it, run the Windows integration test.

```powershell
python tests/integration/desktop_windows.py target/release/compression-desktop.exe target/release/compression-tool.exe --proof-only --screenshot target/pruefbogen-windows.png
```
