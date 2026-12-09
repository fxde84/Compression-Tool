"""Opt-in 84.5-megapixel regression test for lossless PNG jobs on a folder and ZIP."""
import hashlib
import struct
import sys
import tempfile
import zlib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from PIL import Image

from png_cli import chunk
from resize_cli import invoke, write_json


WIDTH, HEIGHT = 13_000, 6_500


def make_fixture(path, mode):
    """Stream distinct scanlines, keeping the memory for the fixture independent of its height."""
    colors = [(31, 82, 99, 0), (111, 21, 64, 0), (177, 42, 155, 1), (12, 144, 217, 255)]
    rows = []
    for shift in range(len(colors)):
        stripe = b"".join(bytes(colors[(shift + i) % len(colors)][:len(mode)]) for i in range(len(colors)))
        rows.append(stripe * (WIDTH // len(colors)))
    expected = hashlib.sha256()
    compressor = zlib.compressobj(1)
    header = struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, {"RGB": 2, "RGBA": 6}[mode], 0, 0, 0)
    with path.open("wb") as file:
        file.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header))
        for y in range(HEIGHT):
            row = rows[(y // 7) % len(rows)]
            expected.update(row)
            encoded = compressor.compress(b"\0" + row)
            if encoded:
                file.write(chunk(b"IDAT", encoded))
        file.write(chunk(b"IDAT", compressor.flush()) + chunk(b"IEND", b""))
    return expected.hexdigest()


def pixel_digest(path, mode):
    digest = hashlib.sha256()
    with Image.open(path) as image:
        assert image.mode == mode and image.size == (WIDTH, HEIGHT), (image.mode, image.size)
        for top in range(0, HEIGHT, 32):
            digest.update(image.crop((0, top, WIDTH, min(top + 32, HEIGHT))).tobytes())
    return digest.hexdigest()


def check(binary, root):
    recipe = root / "Original.json"
    write_json(recipe, {"schema_version": 1, "outputs": [{}]})
    for mode in ("RGB", "RGBA"):
        folder = root / mode
        folder.mkdir()
        image = folder / f"{mode}.png"
        digest = make_fixture(image, mode)
        source = folder
        if mode == "RGBA":
            source = root / "RGBA.zip"
            with ZipFile(source, "w", ZIP_DEFLATED) as archive:
                archive.write(image, image.name)
        assert image.stat().st_size < 128 * 2**20 < WIDTH * HEIGHT * len(mode)
        target = root / ("Export-" + mode)
        args = ["--recipe", recipe, "--input", source, "--output", target]
        refused = invoke(binary, "plan", *args, "--ram-mib", "128", code=1)
        assert "RAM" in refused["message"] and not target.exists(), refused

        plan = invoke(binary, "plan", *args)
        input_plan, = plan["inputs"]
        assert WIDTH * HEIGHT * len(mode) <= input_plan["estimated_ram_bytes"] <= plan["performance"]["ram_budget_bytes"]
        saved = root / "Plan.json"
        write_json(saved, plan)
        refused = invoke(binary, "run", "--plan", saved, "--ram-mib", "128", code=1)
        assert "RAM" in refused["message"] and not target.exists(), refused

        report = invoke(binary, "run", "--plan", saved)
        result, = report["outputs"]
        assert report["status"] == "completed" and result["verified"], result
        output = Path(result["plan"]["destination"])
        assert output.stat().st_size == result["output_bytes"] < image.stat().st_size
        assert pixel_digest(output, mode) == digest
        print(f"{mode} {WIDTH} × {HEIGHT} · {image.stat().st_size} → {output.stat().st_size} Byte · Pixel-SHA-256 {digest}", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temporary:
        check(Path(sys.argv[1]).resolve(), Path(temporary))
