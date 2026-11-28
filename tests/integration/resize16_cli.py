"""Independent full-precision checks for the 16-bit PNG resize pipeline."""

import struct
import sys
import tempfile
import zlib
from pathlib import Path

import png
from PIL import Image

from png_cli import chunk
from resize_cli import invoke, job, target, write_json


def write_png(path, rows, gray=False, alpha=True, key=None, interlace=False):
    writer = png.Writer(len(rows[0]), len(rows), greyscale=gray, alpha=alpha,
                        bitdepth=16, transparent=key, interlace=interlace)
    with path.open("wb") as out:
        writer.write(out, ([v for pixel in row for v in pixel] for row in rows))
    data = path.read_bytes()
    path.write_bytes(data[:33] + chunk(b"sRGB", b"\x02") + data[33:])


def read_png(path, gray, alpha):
    w, h, rows, info = png.Reader(bytes=path.read_bytes()).read()
    assert (info["bitdepth"], info["greyscale"], info["alpha"]) == (16, gray, alpha)
    with Image.open(path) as image:
        assert image.info["srgb"] == 2
    channels = info["planes"]
    pixels = [[tuple(row[i:i + channels]) for i in range(0, len(row), channels)] for row in rows]
    assert len(pixels) == h and all(len(row) == w for row in pixels)
    return pixels


def check_layouts(binary, root):
    # Both pixels have identical high bytes. Only the first matches the transparency key.
    colors = [(0x1234, 0x4567, 0x789a), (0x1235, 0x4567, 0x789a), (65535, 1, 4095)]
    for name, gray, alpha, keyed in [
        ("gray", True, False, False), ("ga", True, True, False),
        ("rgb", False, False, False), ("rgba", False, True, False),
        ("gray-key", True, False, True), ("rgb-key", False, False, True),
    ]:
        source = root / f"{name}.png"
        values = [p[:1] if gray else p for p in colors]
        rows = [[p + ((a,) if alpha else ()) for p, a in zip(values, [0, 3, 65534])]]
        rows.append(list(reversed(rows[0])))
        key = values[0] if keyed else None
        write_png(source, rows, gray, alpha, key, interlace=(name == "rgba"))
        original = source.read_bytes()
        expected = [[p + ((0 if p == key else 65535,) if keyed else ()) for p in row] for row in rows]
        has_alpha = alpha or keyed
        recipe, saved = root / "job.json", root / "plan.json"
        paths = [root / f"{name}-{label}.png" for label in ("double", "pad", "same", "crop")]
        write_json(recipe, job((source.name, [
            target(str(paths[0]), "percent", percent=200, allow_upscale=True, resampling="nearest"),
            target(str(paths[1]), "box", width=3, height=4, fit="pad"),
            target(str(paths[2]), "width", width=3),
            target(str(paths[3]), "box", width=1, height=2, fit="crop", resampling="nearest"),
        ])))
        plan = invoke(binary, "plan", "--job", recipe)
        assert all(p["bit_depth"] == 16 for p in plan["inputs"][0]["outputs"])
        write_json(saved, plan)
        report = invoke(binary, "run", "--plan", saved)
        assert report["status"] == "completed" and source.read_bytes() == original
        for entry in report["outputs"]:
            assert entry["status"] == "resized" and entry["verified"]
            assert entry["resize_result"]["output_bit_depth"] == 16
            assert entry["compression"]["mode"] == "lossless"
        assert read_png(paths[0], gray, has_alpha) == [
            [p for p in row for _ in range(2)] for row in expected for _ in range(2)]
        clear = [(0,) * (2 if gray else 4)] * 3
        padded = [[p if has_alpha else p + (65535,) for p in row] for row in expected]
        assert read_png(paths[1], gray, True) == [clear, *padded, clear]
        assert read_png(paths[2], gray, has_alpha) == expected
        assert read_png(paths[3], gray, has_alpha) == [[row[1]] for row in expected]


def linear(value):
    n = value / 65535
    return n / 12.92 if n <= 0.04045 else ((n + 0.055) / 1.055) ** 2.4


def check_smooth(binary, root):
    pairs = [
        ((65535, 0, 0, 0), (23, 777, 34567, 2)),  # the output alpha is just 1
        ((0, 0, 0, 65535), (65535, 65535, 65535, 65535)),
        ((33, 2003, 50001, 1234), (37, 55001, 10003, 7654)),
        ((123, 456, 789, 0), (60000, 50000, 39999, 0)),
    ]
    recipe = root / "smooth.json"
    for i, (left, right) in enumerate(pairs):
        source, dest = root / f"pair-{i}.png", root / f"mean-{i}.png"
        write_png(source, [[left, right]])
        write_json(recipe, job((source.name, [target(dest.name, "width", width=1)])))
        invoke(binary, "run", "--job", recipe)
        [[pixel]] = read_png(dest, False, True)
        total = left[3] + right[3]
        assert pixel[3] == (total + 1) // 2
        for c in range(3):
            light = (linear(left[c]) * left[3] + linear(right[c]) * right[3]) / total if total else 0
            srgb = 12.92 * light if light <= 0.0031308 else 1.055 * light ** (1 / 2.4) - 0.055
            assert abs(pixel[c] - round(65535 * srgb)) <= 1, (i, c, pixel, srgb)
        if not total:
            assert pixel == (0, 0, 0, 0)


def check_limits(binary, root):
    recipe = root / "limits.json"
    source = root / "column.png"
    write_png(source, [[(50001,)]] * 4096, gray=True, alpha=False)
    for output, reason in [
        (target("bad/out.webp", "height", height=2), "16-Bit"),
        (target("bad/out.jpg", "height", height=2, quality=85), "16-Bit"),
        (target("bad/out.png", "box", width=8192, height=2049, fit="pad"), "128 MiB"),
        (target("bad/out.png", "box", width=4097, height=1, fit="stretch", allow_upscale=True), "256 MiB"),
    ]:
        write_json(recipe, job((source.name, [target("bad/first.png", "height", height=2), output])))
        result = invoke(binary, "run", "--job", recipe, code=1)
        assert reason in result["message"] and not (root / "bad").exists(), result


def solid_rgba16(path, width, height, sample, color_chunk):
    # Stream identical scanlines to keep the fixture generator's memory small.
    row = b"\0" + struct.pack(">4H", *sample) * width
    compressor = zlib.compressobj(level=1)
    data = b"".join(compressor.compress(row) for _ in range(height)) + compressor.flush()
    header = struct.pack(">IIBBBBB", width, height, 16, 6, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + color_chunk
                     + chunk(b"IDAT", data) + chunk(b"IEND", b""))


def check_large_export(binary, root):
    source, dest = root / "export.png", root / "preview.png"
    sample = (31, 1777, 30003, 3)
    recipe = root / "large.json"
    write_json(recipe, job((source.name, [target(dest.name, "width", width=125)])))
    for width, height in [(4000, 4000), (4097, 4096)]:
        solid_rgba16(source, width, height, sample, chunk(b"sRGB", b"\x02"))
        if width == 4000:
            report = invoke(binary, "run", "--job", recipe)
            assert report["outputs"][0]["verified"]
            assert read_png(dest, False, True) == [[sample] * 125] * 125
        else:
            error = invoke(binary, "plan", "--job", recipe, code=1)
            assert "128 MiB" in error["message"], error


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    caps = invoke(binary, "capabilities")["resize"]["png_16bit"]
    assert caps["output_bit_depth"] == 16 and caps["output_formats"] == ["png", "tiff", "jxl"]
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_layouts(binary, root)
        check_smooth(binary, root)
        check_limits(binary, root)
        check_large_export(binary, root)
    print("16-bit PNG: channel layouts, transparency keys, nearest, linear-light alpha, padding and limits verified")
