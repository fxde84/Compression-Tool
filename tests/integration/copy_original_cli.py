"""Verify exact original delivery independently of the encoded derivatives."""
import hashlib
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image, PngImagePlugin

from resize_cli import invoke, write_json


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def make_sources(album):
    album.mkdir()
    photo = album / "Foto.jpg"
    exif = Image.Exif()
    exif[0x010E] = "Master mit Bildtitel"
    exif[0x0112] = 6
    Image.new("RGB", (43, 29), (71, 22, 38)).save(photo, quality=89, exif=exif)
    icon = album / "Grafik.png"
    Image.new("RGBA", (32, 24), (78, 35, 29, 128)).save(icon, compress_level=0)
    return {file.name: sha256(file) for file in (photo, icon)}


def check_delivery(cli, root, source, recipe, hashes):
    destination = root / ("aus-zip" if source.is_file() else "aus-ordner")
    args = ["--recipe", recipe, "--input", source, "--output", destination]
    saved = root / "plan.json"
    plan = invoke(cli, "plan", *args)
    write_json(saved, plan)
    assert not destination.exists()
    report = invoke(cli, "run", "--plan", saved)
    assert report["status"] == "completed" and len(report["outputs"]) == 2 * len(hashes)
    results = {}
    for row in report["outputs"]:
        part = row["plan"]
        source_name = Path(part.get("archive_member") or part["source"]).name
        path = Path(part["destination"])
        relative = path.relative_to(destination)
        digest = sha256(path)
        assert row["verified"] and part["source_sha256"] == hashes[source_name]
        if part["operation"] == "copy_original":
            assert relative == Path("Master", "Freigabe_" + source_name)
            assert row["output_bytes"] == part["input_bytes"]
            assert row["status"] == "original_copied" and row["reason"] == "sha256_verified"
            assert digest == row["output_sha256"] == hashes[source_name]
        else:
            assert relative == Path("Web", Path(source_name).stem + "_16.png")
            with Image.open(path) as output:
                assert output.format == "PNG" and output.width == 16
        results[relative] = digest
    expected_names = {Path("Master", "Freigabe_" + name) for name in hashes}
    expected_names.update(Path("Web", Path(name).stem + "_16.png") for name in hashes)
    assert set(results) == expected_names

    occupied = destination / "Master" / "Freigabe_Foto.jpg"
    occupied.write_bytes(b"belegtes Ziel")
    rerun = invoke(cli, "run", "--plan", saved)
    assert all(r["reason"] == "destination_exists" and not r["verified"] for r in rerun["outputs"])
    assert occupied.read_bytes() == b"belegtes Ziel"
    return results


def check_copy_with_text(cli, root):
    # Generic PNG text is supported by a pure copy even when a resize would reject it.
    source = root / "Kommentar.png"
    target = root / "Sicherung.png"
    text = PngImagePlugin.PngInfo()
    text.add_text("Kommentar", "Freigegebene Originaldatei")
    Image.new("RGBA", (32, 24)).save(source, pnginfo=text, compress_level=0)
    path = root / "auftrag.json"
    output = {"destination": str(target), "copy_original": True}
    write_json(path, {"schema_version": 1, "inputs": [{"source": str(source), "outputs": [output]}]})
    row, = invoke(cli, "run", "--job", path)["outputs"]
    assert row["verified"] and sha256(target) == row["output_sha256"] == sha256(source)
    with Image.open(target) as copy:
        assert copy.text["Kommentar"] == "Freigegebene Originaldatei"


def check_copyright_and_orientation(cli, root, source):
    settings = root / "rechte.json"
    recipe = {"schema_version": 1, "copyright": {"mode": "replace", "value": "Web-Vermerk"},
              "outputs": [{"folder": "Master", "copy_original": True, "name": "{name}_{width}x{height}"},
                          {"folder": "Web"}]}
    write_json(settings, recipe)
    dest = root / "mit-vermerk"
    report = invoke(cli, "run", "--recipe", settings, "--file", source, "--output", dest)
    master, web = report["outputs"]
    assert master["verified"] and web["verified"]
    assert master["output_sha256"] == sha256(dest / "Master" / "Foto_29x43.jpg") == sha256(source)
    assert "copyright" not in master["plan"] and web["plan"]["copyright"]["edit"]["value"] == "Web-Vermerk"
    with Image.open(dest / "Web" / "Foto.jpg") as photo:
        assert photo.getexif()[0x8298] == "Web-Vermerk"


def check_other_formats(cli, root, reference):
    sources = root / "Formate"
    sources.mkdir()
    size = (24, 16)
    sample = Image.new("RGB", size, (50, 60, 120))
    sample.save(sources / "Farben.webp", lossless=True)
    sample.save(sources / "Reihe.gif", save_all=True, duration=100, loop=0,
                append_images=[Image.new("RGB", size, (140, 180, 90))])
    exif = Image.Exif()
    exif[0x0112] = 6
    sample.save(sources / "Drehung.tif", exif=exif)
    settings = root / "formate.json"
    write_json(settings, {"schema_version": 1, "outputs": [
        {"format": fmt, "resize": {"size": {"mode": "box", "width": 24, "height": 16, "fit": "stretch"}}}
        for fmt in ("jxl", "heic")
    ]})
    encoded = invoke(cli, "run", "--recipe", settings, "--file", reference, "--output", sources)
    assert encoded["status"] == "completed" and len(encoded["outputs"]) == 2
    write_json(settings, {"schema_version": 1, "outputs": [
        {"copy_original": True, "name": "{name}_{width}x{height}"}
    ]})
    dest = root / "Kopien"
    report = invoke(cli, "run", "--recipe", settings, "--input", sources, "--output", dest)
    assert report["status"] == "completed" and len(report["outputs"]) == 5
    for row in report["outputs"]:
        plan = row["plan"]
        source = Path(plan["source"])
        width, height = (16, 24) if source.suffix == ".tif" else size
        copied = dest / f"{source.stem}_{width}x{height}{source.suffix}"
        assert copied == Path(plan["destination"]) and row["verified"]
        assert sha256(copied) == row["output_sha256"] == sha256(source)


def check_invalid(cli, root, album):
    path = root / "ungueltig.json"
    destination = root / "ungueltig"
    for option in ({"format": "jpg"}, {"quality": 90}, {"preset": "fast"},
                   {"resize": {"size": {"mode": "width", "width": 16}}}):
        write_json(path, {"schema_version": 1, "outputs": [{"copy_original": True, **option}]})
        error = invoke(cli, "plan", "--recipe", path, "--input", album, "--output", destination, code=1)
        assert error["message"] and not destination.exists()

    write_json(path, {"schema_version": 1, "outputs": [{"copy_original": True}]})
    args = ["--recipe", path, "--file", album / "Grafik.png", "--output", destination]
    saved = root / "veralteter-plan.json"
    write_json(saved, invoke(cli, "plan", *args))
    Image.new("RGBA", (32, 24)).save(album / "Grafik.png")
    report = invoke(cli, "run", "--plan", saved, code=1)
    assert report["outputs"][0]["status"] == "error" and not (destination / "Grafik.png").exists()


def main(cli):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        album = root / "Bilder"
        hashes = make_sources(album)
        archive = root / "Bilder.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zipped:
            for name in hashes:
                zipped.write(album / name, "Bilder/" + name)
        archive_hash = sha256(archive)
        recipe = root / "lieferung.json"
        write_json(recipe, {"schema_version": 1, "name": "{name}_{width}", "outputs": [
            {"folder": "Master", "name": "Freigabe_{name}", "copy_original": True},
            {"folder": "Web", "format": "png", "resize": {"size": {"mode": "width", "width": 16}}}
        ]})
        folder_result = check_delivery(cli, root, album, recipe, hashes)
        assert check_delivery(cli, root, archive, recipe, hashes) == folder_result
        assert all(sha256(album / name) == digest for name, digest in hashes.items())
        assert sha256(archive) == archive_hash
        check_copy_with_text(cli, root)
        check_copyright_and_orientation(cli, root, album / "Foto.jpg")
        check_other_formats(cli, root, album / "Grafik.png")
        check_invalid(cli, root, album)
    print("Masterkopien, SHA-256, Variantennamen und Schutz belegter Ziele aus Ordner und ZIP geprüft.")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
