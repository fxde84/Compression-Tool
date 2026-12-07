"""Verify exact PNG search and its per-output guarantees through the public CLI."""
import json
import random
import struct
import tempfile
import sys
import zlib
from zipfile import ZipFile
from pathlib import Path

import png
from PIL import Image, ImageCms, PngImagePlugin

from png_cli import chunk, invoke


SEARCH = "smallest_pixel_exact"
RGBA = "smallest_pixel_exact_rgba"


def check_output(report, path, color):
    header = path.read_bytes()[24:26]
    assert report["verified"] and report["output_bytes"] == path.stat().st_size
    assert report["png_output"] == {"color_type": color, "bit_depth": header[0]}
    assert header[1] == {"Indexed": 3, "Rgba": 6, "Grayscale": 0}[color]


def pattern():
    rng = random.Random(4637)
    colors = [(31, 45, 59, 0), (89, 113, 127, 0), (31, 45, 59, 1), (31, 45, 59, 2)]
    colors.extend((i, rng.randrange(256), rng.randrange(256), 254) for i in range(252))
    pixels = colors + rng.choices(colors, k=96 * 64 - len(colors))
    image = Image.frombytes("RGBA", (96, 64), bytes(v for p in pixels for v in p))
    return image


def check_palette(binary, root):
    image = pattern()
    source = root / "256.png"
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    exif = Image.Exif()
    exif[274] = 6
    tags = PngImagePlugin.PngInfo()
    tags.add_text("Kommentar", "256 Farben")
    tags.add_itxt("XML:com.adobe.xmp", "<xmp/>")
    image.save(source, compress_level=0, icc_profile=profile, exif=exif, pnginfo=tags, dpi=(144, 144))
    original = source.read_bytes()
    sizes = {}
    for preset, color in [(RGBA, "Rgba"), (SEARCH, "Indexed"), ("adaptive", None)]:
        target = root / f"{preset}.png"
        plan = invoke(binary, "plan", source, target, "--preset", preset)
        assert plan["preset"] == preset and not target.exists()
        saved = root / "plan.json"
        saved.write_text(json.dumps(plan), encoding="utf-8")
        report = invoke(binary, "run", "--plan", saved)
        check_output(report, target, color or report["png_output"]["color_type"])
        with Image.open(target) as output, Image.open(source) as reference:
            assert output.size == image.size and output.convert("RGBA").tobytes() == image.tobytes()
            for key in ("icc_profile", "exif", "Kommentar", "XML:com.adobe.xmp", "dpi"):
                assert output.info[key] == reference.info[key]
        sizes[preset] = target.stat().st_size
    assert sizes[SEARCH] < sizes[RGBA] and source.read_bytes() == original
    image.putpixel((95, 63), (0, 0, 0, 253))
    image.save(source)
    assert len(image.getcolors(maxcolors=257)) == 257
    target = root / "257-out.png"
    report = invoke(binary, "run", source, target, "--preset", SEARCH)
    check_output(report, target, "Rgba")
    with Image.open(target) as output:
        assert output.tobytes() == image.tobytes()
    for suffix in ("webp", "jpg"):
        for preset in [SEARCH, "adaptive"]:
            error = invoke(binary, "plan", source, root / f"bad.{suffix}", "--preset", preset, success=False)
            assert error["status"] == "error"
    error = invoke(binary, "plan", root / f"{SEARCH}.png", root / "rgba.png", "--preset", RGBA, success=False)
    assert "RGBA" in error["message"]


def check_guards(binary, root):
    tiny = root / "tiny.png"
    Image.new("L", (1, 1)).save(tiny, optimize=True)
    small = root / "tiny-optimized.png"
    invoke(binary, "run", tiny, small, "--preset", SEARCH)
    copy = root / "tiny-copy.png"
    assert invoke(binary, "run", small, copy, "--preset", SEARCH)["status"] == "original_copied"
    assert small.read_bytes() == copy.read_bytes()

    src = root / "private.png"
    pattern().save(src, compress_level=0)
    encoded = src.read_bytes()
    src.write_bytes(encoded[:33] + chunk(b"prIV", b"private offsets") + encoded[33:])
    dest = root / "private-copy.png"
    assert invoke(binary, "run", src, dest, "--preset", SEARCH)["status"] == "original_copied"
    assert src.read_bytes() == dest.read_bytes()

    src = root / "16.png"
    header = struct.pack(">IIBBBBB", 3, 1, 16, 6, 0, 0, 0)
    samples = (1, 65534, 439, 0, 613, 29, 439, 0, 765, 3, 4444, 6222)
    data = zlib.compress(b"\0" + struct.pack(">12H", *samples))
    src.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", data) + chunk(b"IEND", b""))
    dest = root / "16-out.png"
    check_output(invoke(binary, "run", src, dest, "--preset", SEARCH), dest, "Rgba")
    width, height, rows, info = png.Reader(filename=str(dest)).asRGBA()
    assert (width, height, info["bitdepth"]) == (3, 1, 16) and tuple(next(iter(rows))) == samples


def check_resize(binary, root):
    src = root / "resize-source.png"
    pattern().save(src)
    outputs = []
    for width in (72, 39):
        for preset in ("thorough", SEARCH, RGBA, "adaptive"):
            outputs.append({"destination": f"w{width}-{preset}.png", "preset": preset,
                            "resize": {"size": {"mode": "width", "width": width}, "resampling": "nearest"}})
    job = root / "resize.json"
    job.write_text(json.dumps({"schema_version": 1, "inputs": [{"source": src.name, "outputs": outputs}]}), encoding="utf-8")
    report = invoke(binary, "run", "--job", job)
    assert report["status"] == "completed" and len(report["outputs"]) == len(outputs)
    for row in report["outputs"]:
        plan = row["plan"]
        width = plan["resize"]["output_width"]
        path = Path(plan["destination"])
        if plan["preset"] != "thorough":
            color = row["png_output"]["color_type"]
            check_output(row, path, color)
            assert row["resize_result"]["output_bit_depth"] == row["png_output"]["bit_depth"]
            with Image.open(path) as output, Image.open(root / f"w{width}-thorough.png") as baseline:
                assert output.size == baseline.size
                assert output.convert("RGBA").tobytes() == baseline.convert("RGBA").tobytes()


def check_fast_rgba(binary, root):
    caps = invoke(binary, "capabilities")
    assert "fast_rgba" in caps["presets"] and "fast_rgba" in caps["png"]["require_rgba_presets"]
    assert "fast_rgba" not in caps["png"]["lossless_search_presets"]
    opaque = Image.new("RGBA", (18, 12), (31, 82, 166, 255))
    palette = Image.new("P", opaque.size)
    palette.putpalette([31, 82, 166, 89, 49, 201])
    palette.info["transparency"] = bytes([180, 0])
    palette.putpixel((0, 0), 1)
    for label, image, direct_type, scaled_type in [
        ("opaque", opaque, 6, 6), ("rgb", opaque.convert("RGB"), 2, 2), ("pal", palette, 3, 6),
    ]:
        source = root / f"fast-rgba-{label}.png"
        image.save(source)
        for scaled, kind in [(False, direct_type), (True, scaled_type)]:
            baseline = None
            for preset in ["fast", "fast_rgba"]:
                folder = root / f"{label}-{preset}-{int(scaled)}"
                target = folder / source.name
                if scaled:
                    recipe = root / "fast-rgba-recipe.json"
                    recipe.write_text(json.dumps({"schema_version": 1, "outputs": [{
                        "format": "png", "preset": preset, "resize": {
                            "size": {"mode": "width", "width": 9}, "resampling": "smooth"}}]}), encoding="utf-8")
                    args = ["--recipe", recipe, "--file", source, "--output", folder]
                else:
                    args = [source, target, "--preset", preset]
                if preset == "fast_rgba" and kind != 6:
                    error = invoke(binary, "plan", *args, success=False)
                    assert "RGBA" in error["message"] and not folder.exists()
                    continue
                result = invoke(binary, "run", *args)
                row = result["outputs"][0] if scaled else result
                assert row["verified"] and target.read_bytes()[25] == kind
                with Image.open(target) as output:
                    assert output.size == ((9, 6) if scaled else image.size)
                    if not scaled:
                        assert output.convert("RGBA").tobytes() == image.convert("RGBA").tobytes()
                if preset == "fast":
                    baseline = target.read_bytes()
                else:
                    check_output(row, target, "Rgba")
                    assert target.read_bytes() == baseline


def check_requested_copyright(binary, root):
    source = root / "copyright-source.png"
    original = pattern()
    original.save(source)
    target = root / "copyright-result.png"
    output = {"destination": target.name, "preset": SEARCH, "copyright": {"value": "Teststudio"}}
    job = root / "copyright.json"
    job.write_text(json.dumps({"schema_version": 1, "inputs": [{"source": source.name, "outputs": [output]}]}), encoding="utf-8")
    report = invoke(binary, "run", "--job", job)["outputs"][0]
    check_output(report, target, "Indexed")
    with Image.open(target) as encoded:
        assert encoded.convert("RGBA").tobytes() == original.tobytes()
        assert encoded.getexif()[33432] == "Teststudio"


def check_builtin_recipe(binary, root):
    source_dir = root / "pack"
    source_dir.mkdir()
    source = source_dir / "icon.png"
    pattern().save(source)
    archive = root / "pack.zip"
    with ZipFile(archive, "w") as pack:
        pack.write(source, source.name)
    settings = Path(__file__).resolve().parents[2] / "examples/kleinste-pixelgleiche-png.json"
    results = []
    for label, inputs in (("file", ["--file", source]), ("folder", ["--input", source_dir]), ("zip", ["--input", archive])):
        args = ["--recipe", settings, *inputs, "--output", root / label]
        plan = invoke(binary, "plan", *args)
        planned, = plan["inputs"][0]["outputs"]
        assert planned["preset"] == SEARCH and not Path(planned["destination"]).exists()
        row, = invoke(binary, "run", *args)["outputs"]
        target = Path(row["plan"]["destination"])
        check_output(row, target, "Indexed")
        results.append(target.read_bytes())
    assert results[0] == results[1] == results[2]


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        check_palette(binary, root)
        check_guards(binary, root)
        check_resize(binary, root)
        check_fast_rgba(binary, root)
        check_requested_copyright(binary, root)
        check_builtin_recipe(binary, root)
    print("Exact PNG search verified for 256/257 RGBA values, metadata, RGBA lock, 16-bit samples and two sizes.")
