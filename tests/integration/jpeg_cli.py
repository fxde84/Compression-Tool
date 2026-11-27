"""Vergleicht die JPEG-Ausgaben der CLI mit einem separaten DCT-Leser."""

import hashlib
import json
import struct
import sys
import tempfile
from pathlib import Path

import jpeglib
import numpy as np
from PIL import Image, ImageCms

from png_cli import invoke


def assert_same_jpeg(source, destination):
    a, b = (jpeglib.read_dct(str(path)) for path in (source, destination))
    for field in ("Y", "Cb", "Cr", "K", "qt", "samp_factor", "quant_tbl_no"):
        np.testing.assert_array_equal(getattr(a, field), getattr(b, field))
    with Image.open(source) as original, Image.open(destination) as result:
        assert (original.size, original.mode) == (result.size, result.mode)
        assert original.tobytes() == result.tobytes()
        assert original.getexif()[274] == result.getexif()[274] == 6
        assert original.info.get("icc_profile") == result.info.get("icc_profile")
        assert original.applist == result.applist


def check(binary, folder):
    assert "optimize_jpeg_lossless" in invoke(binary, "capabilities")["operations"]
    y, x = np.indices((157, 259))
    image = Image.fromarray(np.stack((x % 256, y % 256, (x + y) % 256), axis=-1).astype("uint8"))
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    exif = Image.Exif()
    exif[274] = 6
    for mode, progressive in [("RGB", False), ("L", True), ("CMYK", False)]:
        source = folder / f"{mode}.jpg"
        image.convert(mode).save(source, quality=86, progressive=progressive,
                                icc_profile=profile if mode == "RGB" else None,
                                exif=exif, comment=b"original comment")
        digest = hashlib.sha256(source.read_bytes()).hexdigest()
        for preset in ("fast", "thorough"):
            out = folder / f"{mode}-{preset}.jpg"
            plan = invoke(binary, "plan", source, out, "--preset", preset)
            assert plan["operation"] == "optimize_jpeg_lossless"
            assert (plan["width"], plan["height"], plan["bit_depth"]) == (259, 157, 8)
            planfile = folder / "plan.json"
            planfile.write_text(json.dumps(plan), encoding="utf-8")
            report = invoke(binary, "run", "--plan", planfile)
            assert report["verified"] and report["output_bytes"] == out.stat().st_size
            assert report["saved_bytes"] == source.stat().st_size - out.stat().st_size >= 0
            if mode == "RGB":
                assert report["status"] == "optimized", report
            if report["status"] == "original_copied":
                assert out.read_bytes() == source.read_bytes()
            if preset == "fast":
                assert report["jpeg_scan_mode"] == ("progressive" if progressive else "sequential")
            assert_same_jpeg(source, out)
            assert invoke(binary, "run", source, out)["status"] == "skipped"
            print(f"{mode} {preset}: {source.stat().st_size} -> {out.stat().st_size} bytes; DCT/metadata verified")
        assert hashlib.sha256(source.read_bytes()).hexdigest() == digest

    dest = folder / "invalid.jpg"
    data = (folder / "RGB.jpg").read_bytes()
    for invalid in (data[:-9], data[:-100] + b"\xff\xd9", data + data,
                    data[:2] + b"\xff\xe2" + struct.pack(">H", 6) + b"MPF\0" + data[2:]):
        source = folder / "invalid-input.jpg"
        source.write_bytes(invalid)
        invoke(binary, "run", source, dest, success=False)
        assert not dest.exists()
    invoke(binary, "run", folder / "RGB.jpg", folder / "wrong.png", success=False)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check(Path(sys.argv[1]).resolve(), Path(folder))
