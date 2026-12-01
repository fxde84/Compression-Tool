"""Exercise recipes through explicit files, folder, ZIP and saved-plan entry points."""
import json
import os
import re
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image

from resize_cli import invoke, write_json


EXAMPLE = Path(__file__).resolve().parents[2] / "examples/mehrgroessen.json"


def recipe(binary, command, settings, source, output, code=0):
    return invoke(binary, command, "--recipe", settings, "--input", source, "--output", output, code=code)


def zip_pack(archive, pack, wrapper=""):
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as z:
        for src in sorted(pack.rglob("*"), reverse=True):
            if src.is_file():
                z.write(src, wrapper + src.relative_to(pack).as_posix())


def make_pack(pack):
    pack.mkdir()
    refs = {}
    for i, folder in enumerate(("Audio", "Video")):
        (pack / folder).mkdir()
        image = Image.new("RGBA", (512, 512))
        image.putdata([((x * 3 + i * 13) % 256, y % 256, (x + y + i) % 256, (x ^ y) % 256)
                       for y in range(512) for x in range(512)])
        image.save(pack / folder / "mute.png")
        refs[folder] = image
    (pack / "Info.txt").write_text("Nur die Bilddateien gehören zum Auftrag.", encoding="utf-8")
    return refs


def verify_planned(plan, dest, sizes):
    outputs = [p for group in plan["inputs"] for p in group["outputs"]]
    assert len(outputs) == 2 * len(sizes)
    assert [Path(p["destination"]).relative_to(dest).as_posix() for p in outputs] == [
        f"{w}/{folder}/mute.png" for folder in ("Audio", "Video") for w in sizes
    ]
    for p in outputs:
        w = int(Path(p["destination"]).relative_to(dest).parts[0])
        assert p["resize"]["output_width"] == p["resize"]["output_height"] == w
    return outputs


def test_pack(binary, root):
    pack, archive = root / "Päckchen", root / "Päckchen.zip"
    refs = make_pack(pack)
    zip_pack(archive, pack, wrapper=pack.name + "/")
    sizes = (256, 128, 64, 32)
    settings = json.loads(EXAMPLE.read_text())
    for row in settings["outputs"]:
        row["resize"]["resampling"] = "nearest"
    saved = root / "Rezept.json"
    write_json(saved, settings)
    for src, output in ((pack, root / "Ordner"), (archive, root / "ZIP")):
        plan = recipe(binary, "plan", saved, src, output)
        assert not output.exists()
        rows = verify_planned(plan, output, sizes)
        if src == archive:
            assert rows[0]["archive_member"] == f"{pack.name}/Audio/mute.png"
        plan_file = root / "Plan.json"
        write_json(plan_file, plan)
        report = invoke(binary, "run", "--plan", plan_file)
        assert report["status"] == "completed" and all(r["verified"] for r in report["outputs"])
        for w in sizes:
            for folder, ref in refs.items():
                expected = ref.resize((w, w), Image.Resampling.NEAREST)
                with Image.open(output / str(w) / folder / "mute.png") as actual:
                    assert actual.size == expected.size and actual.convert("RGBA").tobytes() == expected.tobytes()
        again = invoke(binary, "run", "--plan", plan_file)
        assert all(r["status"] == "skipped" for r in again["outputs"])
    for p in (root / "Ordner").rglob("*.png"):
        assert p.read_bytes() == (root / "ZIP" / p.relative_to(root / "Ordner")).read_bytes()
    second = root / "Zweites Pack"
    second.mkdir()
    refs["Audio"].save(second / "Neues Motiv.png")
    result = recipe(binary, "run", EXAMPLE, second, root / "Webseite")
    assert len(result["outputs"]) == 4 and all(r["verified"] for r in result["outputs"])

    # Different per-output folders, eight arbitrary sizes, and a single index per source.
    settings["name"] = "{index}_Web_{name}_{original_width}x{original_height}_{width}x{height}"
    settings["preserve_folders"] = False
    sizes = (13, 24, 32, 39, 64, 77, 128, 256)
    settings["outputs"] = [dict(folder=f"Breite-{w}", resize={"size": {"mode": "width", "width": w},
                                                               "resampling": "nearest"}) for w in sizes]
    write_json(saved, settings)
    many = root / "Varianten"
    result = recipe(binary, "run", saved, pack, many)
    assert len(result["outputs"]) == 16 and result["status"] == "completed"
    for i, ref in enumerate(refs.values(), 1):
        for w in sizes:
            with Image.open(many / f"Breite-{w}/{i}_Web_mute_512x512_{w}x{w}.png") as im:
                # Exactly on a pixel boundary either neighbor is equidistant.
                # Everywhere else there is just one correct original pixel.
                assert im.size == (w, w)
                choices = []
                for x in range(w):
                    pixel, remainder = divmod((2 * x + 1) * ref.width, 2 * w)
                    choices.append((pixel,) if remainder else (pixel - 1, pixel))
                original, actual = ref.load(), im.load()
                for y, ys in enumerate(choices):
                    for x, xs in enumerate(choices):
                        assert actual[x, y] in [original[sx, sy] for sx in xs for sy in ys]
    for folder, ref in refs.items():
        with Image.open(pack / folder / "mute.png") as im:
            assert im.tobytes() == ref.tobytes()

    for src in (pack, archive):
        write_json(saved, {"schema_version": 1, "preserve_folders": False, "outputs": [{}]})
        conflict_dest = root / "Kollision"
        error = recipe(binary, "run", saved, src, conflict_dest, code=1)["message"]
        assert all(word in error for word in ("Audio", "Video", "mute.png", str(conflict_dest)))
        assert not conflict_dest.exists()


def test_container_selection(binary, root):
    pack = root / "Auswahl"
    images = {"Audio/gleich.png": "red", "Video/gleich.png": "blue"}
    for key, color in images.items():
        path = pack / key
        path.parent.mkdir(parents=True)
        Image.new("RGB", (4, 3), color).save(path)
    (pack / "00-defekt.png").write_bytes(b"not an image")
    archive = root / "Auswahl.zip"
    zip_pack(archive, pack, wrapper="Auswahl/")
    settings = root / "Nummern.json"
    write_json(settings, {"schema_version": 1, "name": "{index}_{name}", "outputs": [{}]})
    for source, prefix in ((pack, ""), (archive, "Auswahl/")):
        base = root / ("Teilarchiv" if prefix else "Teilordner")
        args = ["--recipe", settings, "--input", source]
        for key in reversed(images):
            args.extend(["--include-source", prefix + key])
        missing = prefix + "Fehlt.png"
        error = invoke(binary, "run", *args, "--include-source", missing, "--output", base, code=1)
        assert missing in error["message"] and not base.exists()
        plan = invoke(binary, "plan", *args, "--output", base)
        rows = [group["outputs"][0] for group in plan["inputs"]]
        expected = [base / "Audio/1_gleich.png", base / "Video/2_gleich.png"]
        assert [Path(row["destination"]) for row in rows] == expected
        assert [row.get("archive_member") for row in rows] == [
            prefix + key if prefix else None for key in images]
        assert not base.exists()
        report = invoke(binary, "run", *args, "--output", base)
        assert report["status"] == "completed" and len(report["outputs"]) == 2
        assert all(row["verified"] for row in report["outputs"])
        assert set(base.rglob("*.png")) == set(expected)
        for key, path in zip(images, expected, strict=True):
            with Image.open(pack / key) as original, Image.open(path) as output:
                assert output.convert("RGB").tobytes() == original.tobytes()


def test_source_changes(binary, root):
    pack = root / "Päckchen"
    archive = root / "flach.zip"
    zip_pack(archive, pack)
    recipe_file, plan_file = root / "opt.json", root / "wiederaufnahme.json"
    write_json(recipe_file, {"schema_version": 1, "outputs": [{}]})
    out = root / "optimiert"
    planned = recipe(binary, "plan", recipe_file, archive, out)
    write_json(plan_file, planned)
    keep = (pack / "Video/mute.png").read_bytes()
    with zipfile.ZipFile(archive, "w") as z:
        z.write(pack / "Audio/mute.png", "Audio/mute.png")
        z.write(pack / "Audio/mute.png", "Video/mute.png")
    report = invoke(binary, "run", "--plan", plan_file, code=1)
    assert report["status"] == "partial" and report["outputs"][1]["status"] == "error"
    assert not (out / "Video/mute.png").exists()
    zip_pack(archive, pack)
    result = invoke(binary, "run", "--plan", plan_file)
    assert result["outputs"][0]["status"] == "skipped" and result["outputs"][1]["verified"]
    assert (pack / "Video/mute.png").read_bytes() == keep

    # Nested output directories must never be rediscovered as fresh sources.
    dest = pack / "Innerer Export"
    assert len(recipe(binary, "run", recipe_file, pack, dest)["outputs"]) == 2
    assert len(recipe(binary, "plan", recipe_file, pack, dest)["inputs"]) == 2
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("../entkommen.png", keep)
    bad = root / "fehler"
    recipe(binary, "run", recipe_file, archive, bad, code=1)
    assert not bad.exists() and not (root / "entkommen.png").exists()
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("Audio/icon.png", keep)
        z.writestr("./Audio/icon.png", keep)
    assert "Mehrdeutiger" in recipe(binary, "plan", recipe_file, archive, bad, code=1)["message"]


def test_selected_files(binary, root):
    first, second = [root / folder / "Foto.png" for folder in ("Zürich", "Berlin")]
    for path, size in [(first, (60, 40)), (second, (40, 60))]:
        path.parent.mkdir()
        Image.new("RGB", size, (size[0], size[1], 90)).save(path)
    neighbor = first.with_name("Weiteres Foto.png")
    neighbor.write_bytes(first.read_bytes())
    settings = root / "Auswahl.json"
    write_json(settings, {"schema_version": 1, "name": "{index}_{folder}_{name}", "use_input_folder": True,
                          "outputs": [{"folder": "Varianten", "resize": {"size": {"mode": "width", "width": 30}}}]})
    args = ["--recipe", settings, "--file", first]
    same_folder = invoke(binary, "plan", *args, "--file", neighbor)
    assert Path(same_folder["output_root"]).samefile(first.parent)
    args += ["--file", second, "--file", first]
    assert "Zielordner" in invoke(binary, "plan", *args, code=1)["message"]
    out = root / "Nur Auswahl"
    plan = invoke(binary, "plan", *args, "--output", out)
    rows = [r for source in plan["inputs"] for r in source["outputs"]]
    names = [f"Varianten/{i}_{p.parent.name}_{p.name}" for i, p in enumerate((first, second), 1)]
    assert [Path(r["destination"]).relative_to(out).as_posix() for r in rows] == names
    for path, row in zip((first, second), rows):
        assert Path(row["source"]).samefile(path)
    assert not out.exists()
    saved = root / "Auswahlplan.json"
    write_json(saved, plan)
    report = invoke(binary, "run", "--plan", saved)
    assert report["status"] == "completed" and all(r["verified"] for r in report["outputs"])
    for name, size, source in zip(names, ((30, 20), (30, 45)), (first, second)):
        with Image.open(out / name) as result, Image.open(source) as original:
            assert result.size == size
            assert result.convert("RGB").getpixel((0, 0)) == original.getpixel((0, 0))
    for bad_args in [("--file", first.parent), ("--file", first, "--input", second.parent),
                     ("--file", root / "fehlt.png"), ("--file", settings)]:
        assert invoke(binary, "run", "--recipe", settings, *bad_args, "--output", root / "Falsche Auswahl",
                      code=1)["status"] == "error"
    assert not (root / "Falsche Auswahl").exists()
    write_json(settings, {"schema_version": 1, "outputs": [{}]})
    assert "dasselbe Ziel" in invoke(binary, "plan", *args, "--output", out, code=1)["message"]


def test_names(binary, root):
    album = root / "Album"
    album.mkdir()
    src = album / "DSC_4822.JPG"
    image = Image.new("RGB", (48, 32), "orange")
    exif = Image.Exif()
    exif[274] = 6
    image.save(src, exif=exif)
    recipe_file = root / "Foto-Rezept.json"
    write_json(recipe_file, {"schema_version": 1, "name": "{folder}_{{Web}}_{original_width}x{original_height}_{width}x{height}_{date}_{time}_{format}",
                             "outputs": [{"folder": "Vorschau", "format": "png", "resize": {"size": {"mode": "width", "width": 18}}},
                                         {"folder": "Original", "format": "jpeg"}]})
    planned = recipe(binary, "plan", recipe_file, album, album)
    rows = planned["inputs"][0]["outputs"]
    resized, unchanged = [Path(p["destination"]) for p in rows]
    stamp = r"(\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d)"
    match = re.fullmatch(r"Album_\{Web\}_32x48_18x27_" + stamp + "_png.png", resized.name)
    assert match and unchanged.name == f"Album_{{Web}}_32x48_32x48_{match[1]}_jpeg.jpeg"
    plan_file = root / "Foto-Plan.json"
    write_json(plan_file, planned)
    assert invoke(binary, "run", "--plan", plan_file)["status"] == "completed"
    with Image.open(resized) as img:
        assert img.size == (18, 27)
    with Image.open(unchanged) as img:
        assert img.size == (48, 32) and img.getexif()[274] == 6
    assert len(recipe(binary, "plan", recipe_file, album, album)["inputs"]) == 1

    out = root / "Fotoexport"
    for pattern in ("{unbekannt}", "{name", "x{name}}", "../{name}"):
        write_json(recipe_file, {"schema_version": 1, "name": pattern, "outputs": [{}]})
        recipe(binary, "run", recipe_file, album, out, code=1)
        assert not out.exists()


def test_already_sized(binary, root):
    sizes = root / "Sortiert"
    for w in (32, 64):
        (sizes / str(w)).mkdir(parents=True)
        Image.new("RGBA", (w, w), (w, 200, 0, 17)).save(sizes / str(w) / "mute.png")
    settings = root / "Beibehalten.json"
    write_json(settings, {"schema_version": 1, "outputs": [{}]})
    out = root / "Sortiert-komprimiert"
    assert recipe(binary, "run", settings, sizes, out)["status"] == "completed"
    for w in (32, 64):
        with Image.open(out / str(w) / "mute.png") as im:
            assert im.size == (w, w) and im.getpixel((0, 0)) == (w, 200, 0, 17)
    external = root / "Außerhalb"
    external.mkdir()
    redirected = root / "Umgeleitet"
    plan_file = root / "Ordner-Plan.json"
    write_json(plan_file, recipe(binary, "plan", settings, sizes, redirected))
    try:
        os.symlink(external, redirected, target_is_directory=True)
    except OSError as exc:
        if getattr(exc, "winerror", None) == 1314:
            return  # Creating a symlink requires a privilege on this Windows host.
        raise
    assert invoke(binary, "run", "--plan", plan_file, code=1)["status"] == "error"
    assert not list(external.iterdir())


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        test_pack(binary, root)
        test_container_selection(binary, root)
        test_source_changes(binary, root)
        test_selected_files(binary, root)
        test_names(binary, root)
        test_already_sized(binary, root)
    print("File selection, folder and ZIP recipes, target paths and pixels, collisions and saved-plan recovery verified.")
