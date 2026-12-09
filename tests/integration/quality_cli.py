"""Compare PNG presets in original precision and exercise batch input failures."""

import hashlib
import json
import statistics
import struct
import sys
import tempfile
import time
import zlib
from pathlib import Path

import png
from PIL import Image, PngImagePlugin

from png_cli import chunk
from resize_cli import invoke, job, target, write_json


def preset_reference(path, depth):
    width, height = 257, 129
    maximum = (1 << depth) - 1
    rows = []
    raw = bytearray()
    for y in range(height):
        samples = []
        for x in range(width):
            # Hidden RGB, hard alpha transitions and a ramp with nonzero low bits.
            alpha = (0, maximum, (x * 127 + y * 17) & maximum)[(x // 25) % 3]
            samples.extend(((x * 89 + y * 17) & maximum, (x ^ y) * 37 & maximum,
                            (x * 5 + y * 139) & maximum, alpha))
        rows.append(samples)
        raw.append(0)  # PNG filter None
        raw.extend(bytes(samples) if depth == 8 else struct.pack(f">{len(samples)}H", *samples))
    header = struct.pack(">IIBBBBB", width, height, depth, 6, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"sRGB", b"\x00")
                     + chunk(b"IDAT", zlib.compress(raw, level=0)) + chunk(b"IEND", b""))
    return rows


def compare_presets(binary, root):
    for depth in (8, 16):
        source = root / f"rgba{depth}.png"
        expected = preset_reference(source, depth)
        original = source.read_bytes()
        for preset in ("fast", "adaptive", "thorough"):
            times = []
            encoded = None
            for trial in range(3):
                destination = root / f"rgba{depth}-{preset}-{trial}.png"
                started = time.perf_counter()
                report = invoke(binary, "run", source, destination, "--preset", preset)
                times.append((time.perf_counter() - started) * 1000)
                result = destination.read_bytes()
                assert encoded is None or result == encoded
                encoded = result
                assert report["verified"] and report["status"] == "optimized"
                assert report["plan"]["source_sha256"] == hashlib.sha256(original).hexdigest()
                assert report["plan"]["preset"] == preset and report["output_bytes"] == len(result)
                assert report["saved_bytes"] == len(original) - len(result) > 0
            width, height, rows, info = png.Reader(bytes=encoded).read()
            assert (width, height, info["planes"], info["bitdepth"]) == (257, 129, 4, depth)
            assert info["alpha"] and not info["greyscale"]
            assert [list(row) for row in rows] == expected
            with Image.open(destination) as image:
                assert image.info["srgb"] == 0
            assert source.read_bytes() == original
            print(json.dumps({"fixture": source.name, "preset": preset, "input_bytes": len(original),
                              "output_bytes": len(encoded), "median_ms": round(statistics.median(times), 1)}))


def check_resize_limits(binary, root):
    exif = Image.Exif()
    exif[274] = 9
    xmp = PngImagePlugin.PngInfo()
    xmp.add_itxt("XML:com.adobe.xmp", "<broken>")
    recipe = root / "resize.json"
    for name, metadata, reason in [
        ("icc", {"icc_profile": b"invalid ICC profile"}, "ICC"),
        ("orientation", {"exif": exif}, "EXIF-Ausrichtung"),
        ("xmp", {"pnginfo": xmp}, "XMP"),
    ]:
        source = root / f"{name}.png"
        Image.new("RGB", (9, 5), "blue").save(source, **metadata)
        write_json(recipe, job((source.name, [
            {"destination": "blocked/original.png"},
            target("blocked/small.png", "width", width=2),
            target("blocked/small.webp", "width", width=2),
        ])))
        result = invoke(binary, "run", "--job", recipe, code=1)
        assert reason in result["message"] and source.name in result["message"], result
        blocked = result["blocked_outputs"]
        assert [Path(d["destination"]).name for d in blocked] == ["small.png", "small.webp"]
        assert all(reason in d["message"] and "xmp_conflicts" not in d for d in blocked)
        assert not (root / "blocked").exists()


def check_damaged_inputs(binary, root):
    image = Image.new("RGB", (39, 21), "orange")
    for ext, file_format in (("png", "PNG"), ("jpg", "JPEG"), ("webp", "WEBP")):
        source = root / f"quelle.{ext}"
        image.save(source, format=file_format)
        original = source.read_bytes()
        targets = [f"batch-{ext}/{name}.{ext}" for name in ("a", "b")]
        good = f"batch-{ext}/gut.png"
        recipe, saved = root / "batch.json", root / "plan.json"
        write_json(recipe, job(
            (source.name, [{"destination": name} for name in targets]),
            ("rgba8.png", [{"destination": good}]),
        ))
        write_json(saved, invoke(binary, "plan", "--job", recipe))
        source.write_bytes(original[:len(original) // 2])
        preflight = invoke(binary, "run", "--job", recipe, code=1)
        assert preflight["status"] == "error" and source.name in preflight["message"]
        assert not (root / good).parent.exists()
        report = invoke(binary, "run", "--plan", saved, code=1)
        assert report["status"] == "partial"
        assert [r["status"] for r in report["outputs"]] == ["error", "error", "optimized"]
        assert all("Quelle geändert" in r["message"] for r in report["outputs"][:2])
        assert all(not (root / name).exists() for name in targets)
        good_bytes = (root / good).read_bytes()
        source.write_bytes(original)
        retry = invoke(binary, "run", "--plan", saved)
        assert retry["status"] == "completed" and retry["outputs"][-1]["status"] == "skipped"
        assert all(r["verified"] for r in retry["outputs"][:2])
        assert (root / good).read_bytes() == good_bytes and source.read_bytes() == original


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        compare_presets(binary, root)
        check_resize_limits(binary, root)
        check_damaged_inputs(binary, root)
