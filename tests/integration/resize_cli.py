import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw


def invoke(binary, *args, code=0):
    result = subprocess.run([binary, *args], capture_output=True, encoding="utf-8")
    assert result.returncode == code, (result.returncode, result.stdout, result.stderr)
    return json.loads(result.stdout)


def write_json(path, value):
    path.write_text(json.dumps(value), encoding="utf-8")


def job(*inputs):
    return {
        "schema_version": 1,
        "inputs": [{"source": source, "outputs": outputs} for source, outputs in inputs],
    }


def target(path, mode, *, allow_upscale=False, resampling="smooth", quality=None, **size):
    output = {
        "destination": path,
        "resize": {
            "size": {"mode": mode, **size},
            "allow_upscale": allow_upscale,
            "resampling": resampling,
        },
    }
    if quality is not None:
        output["quality"] = quality
    return output


def color_pattern(size):
    w, h = size
    image = Image.new("RGB", size)
    image.putdata([
        ((x * 31 + y * 17) % 256, (x * 109 + y * 3) % 256, (x + y * 71) % 256)
        for y in range(h)
        for x in range(w)
    ])
    return image


def read_image(path):
    with Image.open(path) as image:
        image.load()
        return image


def test_sizes(binary, root):
    photo_folder = root / "Fotos"
    photo_folder.mkdir()
    reference = color_pattern((48, 30))
    reference.save(root / "Muster.png")
    reference.save(photo_folder / "Quer.jpg")
    color_pattern((53, 91)).save(photo_folder / "Hoch.jpg")
    checked_sources = ("Muster.png", "Fotos/Quer.jpg", "Fotos/Hoch.jpg")
    source_hash = {name: hashlib.sha256((root / name).read_bytes()).hexdigest() for name in checked_sources}
    recipe = root / "groessen.json"
    plan_file = root / "plan.json"
    request = job(
        ("Muster.png", [
            target("out/breite.png", "width", width=18, resampling="nearest"),
            target("out/klein.png", "width", width=6, resampling="nearest"),
            target("out/prozent.webp", "percent", percent=73),
            target("out/rand.png", "box", width=16, height=16, fit="pad"),
            target("out/mitte.png", "box", width=16, height=16, fit="crop"),
            target("out/einpassen.webp", "box", width=12, height=12),
            target("out/begrenzt.png", "width", width=96),
            target("out/gross.png", "width", width=96, allow_upscale=True),
            {"destination": "out/original.png"},
        ]),
        ("Fotos/Quer.jpg", [
            target("out/quer.webp", "height", height=12),
            target("out/quer.jpg", "box", width=10, height=16, fit="stretch", quality=85),
        ]),
        ("Fotos/Hoch.jpg", [
            target("out/hoch.png", "width", width=30),
            target("out/hoch.webp", "width", width=20, quality=75),
        ]),
    )
    write_json(recipe, request)
    plan = invoke(binary, "plan", "--job", recipe)
    assert not (root / "out").exists()
    for input_plan, source in zip(plan["inputs"], checked_sources, strict=True):
        assert all(output["source_sha256"] == source_hash[source] for output in input_plan["outputs"])
    write_json(plan_file, plan)
    report = invoke(binary, "run", "--plan", plan_file)
    assert report["status"] == "completed"
    expected_sizes = [
        (18, 11), (6, 4), (35, 22), (16, 16), (16, 16), (12, 8),
        (48, 30), (96, 60), (48, 30), (19, 12), (10, 16), (30, 52), (20, 34),
    ]
    for output, size in zip(report["outputs"], expected_sizes, strict=True):
        file = Path(output["plan"]["destination"])
        assert output["verified"] and output["output_bytes"] == file.stat().st_size
        assert read_image(file).size == size
        if output["status"] == "resized":
            result = output["resize_result"]
            assert (result["output_width"], result["output_height"]) == size
            assert result["dimensions_changed"] == (size != (result["input_width"], result["input_height"]))
            assert output["saved_bytes"] is None
    assert report["outputs"][10]["resize_result"]["output_format"] == "jpeg"
    assert report["outputs"][10]["compression"] == {"codec": "libjpeg-turbo", "mode": "lossy"}
    assert report["outputs"][12]["compression"] == {"codec": "libwebp", "mode": "lossy"}
    assert report["outputs"][2]["compression"]["mode"] == "lossless"
    small = read_image(root / "out/klein.png")
    bigger = read_image(root / "out/breite.png")
    direct = reference.resize(small.size, Image.Resampling.NEAREST)
    assert small.tobytes() == direct.tobytes()
    assert small.tobytes() != bigger.resize(small.size, Image.Resampling.NEAREST).tobytes()
    padded = read_image(root / "out/rand.png")
    assert padded.getpixel((8, 0)) == (0, 0, 0, 0)
    assert padded.getpixel((8, 3))[3] == 255
    original = read_image(root / "out/original.png")
    assert original.tobytes() == reference.tobytes()
    repeated = invoke(binary, "run", "--plan", plan_file)
    assert all(output["status"] == "skipped" for output in repeated["outputs"])
    assert source_hash == {name: hashlib.sha256((root / name).read_bytes()).hexdigest() for name in checked_sources}


def test_alpha_and_color(binary, root):
    edge = Image.new("RGBA", (4, 2))
    edge.putdata([(255, 0, 0, 0), (255, 0, 0, 0), (0, 0, 255, 100), (0, 0, 255, 255)] * 2)
    edge.save(root / "Kante.png")
    gradient = Image.new("RGB", (2, 1))
    gradient.putdata([(0, 0, 0), (255, 255, 255)])
    gradient.save(root / "Licht.png")
    stripes = Image.new("RGB", (12, 4))
    stripes.paste((0, 0, 255), (4, 0, 8, 4))
    stripes.save(root / "Streifen.webp", lossless=True)
    recipes = root / "Rezepte"
    recipes.mkdir()
    recipe = recipes / "farbe.json"
    write_json(recipe, job(
        ("../Kante.png", [
            target("../out/weich.png", "width", width=2),
            target("../out/weich.webp", "width", width=2),
            target("../out/pixel.png", "width", width=2, resampling="nearest"),
        ]),
        ("../Licht.png", [
            target("../out/linear.png", "width", width=1),
        ]),
        ("../Streifen.webp", [
            target("../out/ausschnitt.png", "box", width=4, height=4, fit="crop"),
        ]),
    ))
    invoke(binary, "run", "--job", recipe)
    smooth = read_image(root / "out/weich.png")
    assert smooth.mode == "RGBA" and smooth.size == (2, 1)
    for x in range(2):
        r, g, b, a = smooth.getpixel((x, 0))
        assert r == g == 0 and 254 <= b <= 255 and 0 < a < 255, (r, g, b, a)
    assert read_image(root / "out/weich.webp").tobytes() == smooth.tobytes()
    assert read_image(root / "out/pixel.png").getpixel((0, 0)) == (255, 0, 0, 0)
    assert read_image(root / "out/linear.png").getpixel((0, 0)) == (188, 188, 188)
    cropped = read_image(root / "out/ausschnitt.png")
    assert cropped.size == (4, 4) and cropped.getextrema() == ((0, 0), (0, 0), (255, 255))


def test_transparent_icon_sizes(binary, root):
    icon = Image.new("P", (512, 512), 0)
    # Hidden magenta surrounds blue rings and a thin blue stroke.
    icon.putpalette([255, 0, 255] + [0, 0, 255] * 3)
    icon.info["transparency"] = bytes([0, 32, 128, 255])
    draw = ImageDraw.Draw(icon)
    for inset, index in ((49, 1), (52, 2), (55, 3)):
        draw.ellipse((inset, inset, 511 - inset, 511 - inset), fill=index)
    draw.line((61, 425, 421, 470), fill=3, width=2)
    master = icon.convert("RGBA")
    alpha = master.getchannel("A")
    sizes = (256, 128, 64)
    inputs = []
    for image in (icon, master):
        source = f"master-{image.mode}.png"
        image.save(root / source)
        inputs.append((source, [
            target(f"out/{image.mode}-{size}.png", "width", width=size) for size in sizes
        ]))
    recipe = root / "icon-sizes.json"
    write_json(recipe, job(*inputs))
    report = invoke(binary, "run", "--job", recipe)
    assert report["status"] == "completed" and len(report["outputs"]) == 2 * len(sizes)
    for size in sizes:
        result = read_image(root / f"out/RGBA-{size}.png")
        assert result.size == (size, size) and result.mode == "RGBA"
        assert result.tobytes() == read_image(root / f"out/P-{size}.png").tobytes()
        # Independent single-channel resize directly from the master, with 8-bit rounding.
        reference = alpha.resize(result.size, Image.Resampling.BILINEAR)
        coverage = result.getchannel("A").tobytes()
        assert max(abs(a - b) for a, b in zip(coverage, reference.tobytes(), strict=True)) <= 1
        assert any(0 < a < 255 for a in coverage)
        for red, green, blue, opacity in result.get_flattened_data():
            if opacity:
                assert (red, green, blue) == (0, 0, 255)


def test_preflight_and_partial_failure(binary, root):
    recipe = root / "pruefung.json"
    plan_file = root / "plan-fehler.json"
    cases = [
        (job(("Muster.png", [
            target("noch-nicht/bild.png", "width", width=8),
            target("noch-nicht/./bild.png", "width", width=4),
        ])), "dasselbe Ziel"),
        (job(("Kante.png", [target("out/alpha.jpg", "width", width=2, quality=90)])), "Alphakanal"),
        (job(("Muster.png", [target("out/zu-gross.png", "box", width=55, height=55, fit="crop")])), "Hochskalieren"),
        (job(("Muster.png", [target("Fotos/Quer.jpg", "width", width=9, quality=85)]),
             ("Fotos/Quer.jpg", [{"destination": "aus.jpg"}])), "Quelle des Auftrags"),
        (job(("Muster.png", [target("out/ohne-qualitaet.jpg", "width", width=9)])), "JPEG-Ausgabe erfordert"),
    ]
    for request, message in cases:
        write_json(recipe, request)
        result = invoke(binary, "run", "--job", recipe, code=1)
        assert result["status"] == "error" and message in result["message"], result
    assert not (root / "noch-nicht").exists()

    exif = Image.Exif()
    exif[274] = 6
    color_pattern((40, 25)).save(root / "Orientierung.jpg", exif=exif)
    write_json(recipe, job(("Orientierung.jpg", [target("out/orientiert.png", "width", width=5)])))
    result = invoke(binary, "plan", "--job", recipe)["inputs"][0]["outputs"][0]
    assert (result["width"], result["height"]) == (25, 40)
    assert (result["resize"]["output_width"], result["resize"]["output_height"]) == (5, 8)

    color_pattern((40, 25)).save(root / "Aenderbar.png")
    write_json(recipe, job(
        ("Aenderbar.png", [target("out/veraltet.png", "width", width=10)]),
        ("Muster.png", [
            target("out/ordner/scheitert.png", "width", width=7),
            target("out/erfolg.webp", "height", height=7),
            target("out/belegt.png", "width", width=7),
        ]),
    ))
    write_json(plan_file, invoke(binary, "plan", "--job", recipe))
    color_pattern((42, 25)).save(root / "Aenderbar.png")
    (root / "out/ordner").write_bytes(b"Datei anstelle eines Ordners")
    blocked = root / "out/belegt.png"
    blocked.write_bytes(b"vorhanden")
    report = invoke(binary, "run", "--plan", plan_file, code=1)
    assert report["status"] == "partial"
    assert [output["status"] for output in report["outputs"]] == ["error", "error", "resized", "skipped"]
    assert "Quelle geändert" in report["outputs"][0]["message"]
    assert not (root / "out/veraltet.png").exists()
    assert blocked.read_bytes() == b"vorhanden"
    assert read_image(root / "out/erfolg.webp").size == (11, 7)


def main():
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        test_sizes(binary, root)
        test_alpha_and_color(binary, root)
        test_transparent_icon_sizes(binary, root)
        test_preflight_and_partial_failure(binary, root)
    print("Resize CLI: geometry, direct source processing, transparency and batch results verified")


if __name__ == "__main__":
    main()
