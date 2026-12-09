"""Verify which source/variant pairs are planned, explained and actually delivered."""
import hashlib
import json
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image

from mcp_client import McpClient
from resize_cli import invoke, write_json


MATCHES = {
    "Fotos/Drehung.JPG": {0, 2},
    "Icons/Symbol.png": {1, 2},
    "Katalog/Symbol.png": {2, 3},
    "Katalog/Mini.png": set(),
    "Fotos/Grafik.webp": set(),
}


def fixture(root):
    folder = root / "Album"
    for sub in ("Fotos", "Icons", "Katalog"):
        (folder / sub).mkdir(parents=True)
    exif = Image.Exif()
    exif[274] = 6
    Image.new("RGB", (60, 80), "teal").save(folder / "Fotos/Drehung.JPG", exif=exif)
    rgba = Image.new("RGBA", (64, 48), "darkgreen")
    rgba.save(folder / "Katalog/Symbol.png")
    rgba.putpixel((63, 47), (32, 48, 64, 254))
    rgba.save(folder / "Icons/Symbol.png")
    Image.new("RGBA", (31, 20), (17, 91, 13, 0)).save(folder / "Katalog/Mini.png")
    Image.new("RGB", (32, 48), "orange").save(folder / "Fotos/Grafik.webp", lossless=True)
    archive = root / "Album.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for key in reversed(MATCHES):
            z.write(folder / key, key)
    variants = [
        {"label": "Webfoto", "folder": "Foto", "format": "jpg", "quality": 82,
         "resize": {"size": {"mode": "width", "width": 40}},
         "when": {"source_formats": ["jpeg"], "transparency": "opaque", "min_width": 80, "min_height": 60}},
        {"label": "Transparentes Icon", "folder": "Icon", "format": "png", "preset": "fast_rgba",
         "resize": {"size": {"mode": "width", "width": 32}},
         "when": {"source_formats": ["png"], "transparency": "transparent", "min_width": 64, "min_height": 48}},
        {"label": "Große Master", "folder": "Master", "copy_original": True,
         "when": {"source_formats": ["png", "jpeg"], "min_width": 64, "min_height": 48}},
        {"label": "Deckende Grafiken", "folder": "Deckend", "format": "webp",
         "when": {"source_formats": ["png", "webp"], "transparency": "opaque", "min_width": 64, "min_height": 48}},
    ]
    recipe = {"schema_version": 1, "preserve_folders": True, "outputs": variants}
    empty = {"schema_version": 1, "outputs": [
        {"label": "Poster", "folder": "Poster", "copy_original": True, "when": {"min_width": 4000}}]}
    return folder, archive, recipe, empty


def source_key(row, source):
    if source.is_file():
        assert Path(row["source"]).samefile(source)
        return row["archive_member"]
    return Path(row["source"]).relative_to(source).as_posix()


def check_plan(plan, recipe, source, dest, matches):
    omissions = {}
    for item in plan["omitted_variants"]:
        key = source_key(item, source), item["variant_index"]
        assert key not in omissions and item["label"] == recipe["outputs"][key[1]]["label"]
        assert item["reasons"] and all(reason.strip() for reason in item["reasons"])
        omissions[key] = item["reasons"]
    expected = {(key, i) for key, keep in matches.items()
                for i in range(len(recipe["outputs"])) if i not in keep}
    assert set(omissions) == expected
    planned = {(source_key(row, source), Path(row["destination"]).relative_to(dest).parts[0])
               for group in plan["inputs"] for row in group["outputs"]}
    assert planned == {(key, recipe["outputs"][i]["folder"]) for key, keep in matches.items() for i in keep}
    if any(matches.values()):
        mini = " ".join(omissions[("Katalog/Mini.png", 1)])
        assert all(str(n) in mini for n in (31, 64, 20, 48)), mini
        assert omissions[("Katalog/Symbol.png", 1)] != omissions[("Icons/Symbol.png", 3)]
    return omissions


def delivery(report, dest):
    assert report["status"] == "completed" and all(row["verified"] for row in report["outputs"])
    hashes = {}
    for row in report["outputs"]:
        file = Path(row["plan"]["destination"])
        hashes[file.relative_to(dest)] = hashlib.sha256(file.read_bytes()).digest()
    assert set(hashes) == {file.relative_to(dest) for file in dest.rglob("*") if file.is_file()}
    return hashes


def check_example(cli, root):
    source = root / "Beispielbilder"
    source.mkdir()
    photo, icon = source / "Web.jpg", source / "Logo.png"
    Image.new("RGB", (1600, 320), "teal").save(photo)
    Image.new("RGBA", (96, 96), (26, 76, 172, 190)).save(icon)
    recipe = Path(__file__).resolve().parents[2] / "examples/fotos-und-transparente-icons.json"
    dest = root / "Beispiellieferung"
    report = invoke(cli, "run", "--recipe", recipe, "--input", source, "--output", dest)
    assert len(report["omitted_variants"]) == 2 and len(delivery(report, dest)) == 4
    with Image.open(dest / "Icons/Logo.png") as small:
        assert small.size == (64, 64) and small.mode == "RGBA"
    assert (dest / "Webfotos/Web.jpg").stat().st_size <= 500000
    for path in (photo, icon):
        assert (dest / "Originale" / path.name).read_bytes() == path.read_bytes()


def exercise(cli, server, root):
    from mcp_jobs import check_saved, finished
    folder, archive, recipe, empty = fixture(root)
    out = root / "MCP"
    out.mkdir()
    original = {key: (folder / key).read_bytes() for key in MATCHES}
    package = archive.read_bytes()
    baseline = {}
    with McpClient([server, "--source-root", root, "--output-root", out]) as client:
        assert client.call("get_capabilities", {})["core"]["recipe"]["variant_conditions"]["field"] == "when"
        for name, rules in (("gemischt", recipe), ("keine", empty)):
            path = root / (name + ".json")
            write_json(path, rules)
            matches = MATCHES if rules is recipe else dict.fromkeys(MATCHES, set())
            for source in (folder, archive):
                tag = name + ("-ZIP" if source == archive else "-Ordner")
                dest = root / ("CLI-" + tag)
                plan = invoke(cli, "plan", "--recipe", path, "--input", source, "--output", dest)
                expected = check_plan(plan, rules, source, dest, matches)
                mcp = client.call("plan_job", {"recipe": rules, "input": source.name, "output": tag})
                assert check_plan(mcp["plan"], rules, source, out / tag, matches) == expected
                assert not dest.exists() and not (out / tag).exists()
                saved = root / "Plan.json"
                write_json(saved, plan)
                report = invoke(cli, "run", "--plan", saved)
                job = client.call("run_job", {"plan_id": mcp["plan_id"]})["job_id"]
                status = finished(client, job)
                count = sum(map(len, matches.values()))
                assert status["status"] == "completed" and status["completed_outputs"] == status["total_outputs"] == count
                response = client.call("get_report", {"job_id": job})
                check_saved(out, response)
                assert response["summary"]["omitted_variants"] == mcp["workload"]["omitted_variants"] == len(expected)
                assert report["omitted_variants"] == plan["omitted_variants"] == response["report"]["omitted_variants"]
                fingerprints = delivery(report, dest)
                assert len(fingerprints) == count and fingerprints == delivery(response["report"], out / tag)
                assert baseline.setdefault(name, fingerprints) == fingerprints
                for key in MATCHES:
                    if 2 in matches[key]:
                        assert (dest / "Master" / key).read_bytes() == original[key]
    assert archive.read_bytes() == package and all((folder / k).read_bytes() == v for k, v in original.items())
    check_example(cli, root)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(*(Path(a).resolve() for a in sys.argv[1:]), Path(tmp).resolve())
    print("Bedingte Varianten über CLI und MCP geprüft: je 6 Ausgaben und 14 begründete Auslassungen "
          "für Ordner und ZIP sowie vollständig entfallene Aufträge.")
