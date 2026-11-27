"""Measure Pillow's AVIF quality presets on a known straight-alpha raster."""

from io import BytesIO
from pathlib import Path
import sys

from PIL import Image, features

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "integration"))
from icc_resize_cli import make_profile


def main():
    profile, _ = make_profile()
    pixels = [((17*x + 7*y) % 256, (43*x + 3*y) % 256, (11*x + 51*y) % 256,
               (0, 1, 127, 255)[(x + y) % 4]) for y in range(16) for x in range(16)]
    image = Image.new("RGBA", (16, 16))
    image.putdata(pixels)
    print(f"Pillow {Image.__version__}, libavif {features.version('avif')}, {len(pixels)} pixels")
    for quality in (80, 100):
        out = BytesIO()
        image.save(out, format="AVIF", quality=quality, subsampling="4:4:4", range="full",
                   icc_profile=profile, max_threads=1)
        out.seek(0)
        with Image.open(out) as restored:
            actual = restored.convert("RGBA").get_flattened_data()
            color_changes = sum(a[:3] != b[:3] for a, b in zip(actual, pixels, strict=True))
            alpha_changes = sum(a[3] != b[3] for a, b in zip(actual, pixels, strict=True))
            print(f"quality={quality}: RGB changed={color_changes}, alpha changed={alpha_changes}, "
                  f"ICC identical={restored.info.get('icc_profile') == profile}")


if __name__ == "__main__":
    main()
