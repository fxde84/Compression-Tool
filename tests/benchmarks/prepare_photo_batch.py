"""Prepare 1,000 JPEG inputs from the two pinned camera samples in tests/fixtures/README.md."""

import argparse
import hashlib
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory

import pillow_heif
from PIL import Image


def prepare_photo(source, expected_hash, destination):
    if hashlib.sha256(source.read_bytes()).hexdigest() != expected_hash:
        raise ValueError(f"Unexpected HEIC source: {source}")
    with Image.open(source) as image:
        # Use the displayed primary image at native size and retain its colour space.
        rgb = image.convert("RGB")
        rgb.save(destination, quality=95, subsampling=0, icc_profile=image.info["icc_profile"])
    print(destination.name, rgb.size, hashlib.sha256(destination.read_bytes()).hexdigest())


def prepare_inputs(iphone11, iphone13, directory):
    inputs = directory / "inputs"
    inputs.mkdir()
    pillow_heif.register_heif_opener()
    masters = [directory / "iphone11.jpg", directory / "iphone13.jpg"]
    prepare_photo(
        iphone11, "d9b9ebe21c4127080414f2b86f6ecb900dc2ca902be82b39be93b61ccb622680", masters[0]
    )
    prepare_photo(
        iphone13, "e760c80eed310e4f27c092d5487693ca8e104e7cc01d25ba4828deb28f679676", masters[1]
    )
    for index in range(1000):
        (inputs / f"photo-{index + 1:04d}.jpg").hardlink_to(masters[index % 2])
    variant = {
        "format": "jpeg",
        "quality": 85,
        "resize": {"size": {"mode": "long_edge", "length": 1600}, "resampling": "smooth"},
    }
    recipe = {"schema_version": 1, "outputs": [variant]}
    (directory / "recipe.json").write_text(json.dumps(recipe, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iphone11", type=Path, help="IMG_5195.HEIC from ianare/exif-samples")
    parser.add_argument("iphone13", type=Path, help="iphone_13_pro_max.HEIC from the same commit")
    parser.add_argument("destination", type=Path, help="New directory on a volume supporting hard links")
    args = parser.parse_args()
    target = args.destination
    if os.path.lexists(target):
        raise FileExistsError(target)
    target.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=target.parent, prefix=f".{target.name}-") as temporary:
        staging = Path(temporary) / "batch"
        staging.mkdir()
        prepare_inputs(args.iphone11, args.iphone13, staging)
        if os.path.lexists(target):
            raise FileExistsError(target)
        staging.rename(target)


if __name__ == "__main__":
    main()
