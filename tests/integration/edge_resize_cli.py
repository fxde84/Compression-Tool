"""Check both visible-edge modes in a single mixed-orientation photo export."""
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageOps

from photo_recipe_cli import PHOTO, PROJECT
from recipe_cli import recipe
from resize_cli import color_pattern, invoke, write_json


def test_photo_recipe(binary, root):
    album = root / "Fotos"
    album.mkdir()
    with Image.open(PHOTO) as photo:
        samples = {
            "Quer": photo.crop((0, 0, 192, 144)).resize((40, 30)),
            "Hoch": photo.crop((48, 0, 192, 192)).resize((30, 40)),
        }
    for name, ref in samples.items():
        # Each sample fills a 100 x 100 block. Its center remains the same
        # color even with smooth resampling; this checks framing as well as size.
        ref.resize((ref.width * 100, ref.height * 100), Image.Resampling.NEAREST).save(album / f"{name}.png")

    expected = {
        ("Quer", "short_edge"): (1600, 1200), ("Quer", "long_edge"): (1200, 900),
        ("Hoch", "short_edge"): (1200, 1600), ("Hoch", "long_edge"): (900, 1200),
    }
    out = root / "Export"
    plan = recipe(binary, "plan", PROJECT / "examples/fotokanten.json", album, out)
    assert not out.exists()
    targets = {}
    for group in plan["inputs"]:
        for row in group["outputs"]:
            name = Path(row["source"]).stem
            size = row["resize"]["settings"]["size"]
            key = (name, size["mode"])
            w, h = expected[key]
            assert size["length"] == 1200
            assert (row["width"], row["height"]) == (samples[name].width * 100, samples[name].height * 100)
            assert (row["resize"]["output_width"], row["resize"]["output_height"]) == (w, h)
            folder = "Kurze Kante" if size["mode"] == "short_edge" else "Lange Kante"
            path = Path(row["destination"])
            assert path == out / folder / f"{name}_{w}x{h}.png"
            targets[path] = key
    assert set(targets.values()) == expected.keys()
    saved = root / "Plan.json"
    write_json(saved, plan)
    report = invoke(binary, "run", "--plan", saved)
    assert report["status"] == "completed" and len(report["outputs"]) == len(expected)
    for row in report["outputs"]:
        path = Path(row["plan"]["destination"])
        name, mode = targets.pop(path)
        result = row["resize_result"]
        assert row["verified"] and (result["output_width"], result["output_height"]) == expected[name, mode]
        with Image.open(path) as image:
            assert image.size == expected[name, mode]
            centers = image.convert("RGB").resize(samples[name].size, Image.Resampling.NEAREST)
            assert centers.tobytes() == samples[name].tobytes()
    assert not targets


def test_limits_and_orientation(binary, root):
    album = root / "Kleine Bilder"
    album.mkdir()
    exif = Image.Exif()
    exif[274] = 6
    color_pattern((13, 7)).save(album / "Kamera.jpg", quality=95, subsampling=0, exif=exif)
    color_pattern((9, 9)).save(album / "Quadrat.png")
    color_pattern((17, 1)).save(album / "Schmal.png")
    variants = [
        (mode, length, upscale)
        for length, upscale in ((5, False), (24, False), (24, True))
        for mode in ("short_edge", "long_edge")
    ]
    expected = {
        "Kamera": [(5, 9), (3, 5), (7, 13), (7, 13), (24, 45), (13, 24)],
        "Quadrat": [(5, 5), (5, 5), (9, 9), (9, 9), (24, 24), (24, 24)],
        "Schmal": [(17, 1), (5, 1), (17, 1), (17, 1), (408, 24), (24, 1)],
    }
    configs = [
        {"folder": str(i), "format": "png", "resize": {
            "size": {"mode": mode, "length": length}, "allow_upscale": upscale, "resampling": "nearest"}}
        for i, (mode, length, upscale) in enumerate(variants)
    ]
    settings = root / "Grenzen.json"
    write_json(settings, {"schema_version": 1, "outputs": configs})
    out = root / "Kleine Ausgaben"
    report = recipe(binary, "run", settings, album, out)
    assert report["status"] == "completed" and len(report["outputs"]) == len(expected) * len(variants)
    for name, sizes in expected.items():
        for i, size in enumerate(sizes):
            with Image.open(out / str(i) / f"{name}.png") as image:
                assert image.size == size, (name, i, size, image.size)
                if name == "Kamera" and size == (7, 13):
                    with Image.open(album / "Kamera.jpg") as original:
                        assert image.convert("RGB").tobytes() == ImageOps.exif_transpose(original).tobytes()

    invalid = root / "Ungültig"
    for mode, length in [("short_edge", 0), ("long_edge", 0), ("short_edge", 65536),
                         ("long_edge", 65536), ("short_edge", 4000)]:
        # At 4000 px on the short side the 17:1 image would exceed the axis limit.
        write_json(settings, {"schema_version": 1, "outputs": [{"format": "png", "resize": {
            "size": {"mode": mode, "length": length}, "allow_upscale": True, "resampling": "nearest"}}]})
        error = recipe(binary, "run", settings, album, invalid, code=1)
        assert "65535" in error["message"] and not invalid.exists(), error


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    assert {"short_edge", "long_edge"} <= set(invoke(binary, "capabilities")["resize"]["size_modes"])
    with tempfile.TemporaryDirectory() as tmp:
        test_photo_recipe(binary, Path(tmp))
        test_limits_and_orientation(binary, Path(tmp))
    print("Kurze und lange Kante in Vorschau und Export mit gemischten Fotoformaten bestätigt.")
