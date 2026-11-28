"""Check original file dates and exact sizes through the public recipe commands."""
import io
import os
import struct
import subprocess
import sys
import tempfile
import zipfile
from datetime import datetime, timezone
from pathlib import Path

from PIL import Image, PngImagePlugin

from photo_recipe_cli import PHOTO, paths, photo
from recipe_cli import recipe
from resize_cli import invoke, write_json


def utc(stamp):
    return datetime.fromtimestamp(stamp, timezone.utc).date().isoformat()


def birth_date(path):
    info = path.stat()
    if hasattr(info, "st_birthtime"):
        return utc(info.st_birthtime)
    if os.name == "nt":
        return utc(info.st_ctime)  # Windows Python before 3.12.
    # Python's Linux stat result omits birth time. GNU stat reads statx.
    stamp = int(subprocess.check_output(["stat", "-c", "%W", path], text=True))
    return utc(stamp) if stamp else None


def verify_plan(binary, plan, saved, expected):
    targets = paths(plan)
    assert [p.name for p in targets] == expected, targets
    assert all(not p.exists() for p in targets)
    write_json(saved, plan)
    result = invoke(binary, "run", "--plan", saved)
    assert result["status"] == "completed" and all(r["verified"] for r in result["outputs"])
    assert [Path(r["plan"]["destination"]) for r in result["outputs"]] == targets
    assert all(p.is_file() for p in targets)


def test_folder(binary, root):
    album = root / "Kamera"
    album.mkdir()
    image = album / "DSC_1001.jpg"
    photo(image, xp="Steg", capture="2018:05:06 12:00:00")
    accessed = 946684801  # 2000-01-01 00:00:01 UTC
    modified = 1262304000  # 2010-01-01
    os.utime(image, (accessed, modified))
    size = image.stat().st_size
    created = birth_date(image)
    settings = root / "Dateirezept.json"
    output = root / "Fotos"
    pattern = "{title}_{capture_date}_{created_date}_{accessed_date}_{size_bytes}"
    config = {"schema_version": 1, "name": pattern, "outputs": [{}, {
        "folder": "Vorschau", "format": "png", "resize": {"size": {"mode": "width", "width": 32}}}]}
    write_json(settings, config)
    if created is None:
        error = recipe(binary, "plan", settings, album, output, code=1)["message"]
        assert "Erstellungsdatum" in error and not output.exists(), error
        config["name"] = pattern.replace("{created_date}_", "")
        write_json(settings, config)
    plan = recipe(binary, "plan", settings, album, output)
    stem = "Steg_2018-05-06_" + (created + "_" if created else "") + f"2000-01-01_{size}"
    assert all(p["input_bytes"] == size for p in plan["inputs"][0]["outputs"])
    # A preview may itself update atime. Even an explicit later change must
    # leave the saved names intact; an independent new recipe run sees it.
    os.utime(image, (accessed + 86400, modified))
    verify_plan(binary, plan, root / "Plan.json", [stem + ".jpg", stem + ".png"])
    with Image.open(output / "Vorschau" / (stem + ".png")) as resized:
        assert resized.width == 32
    with Image.open(image) as original, Image.open(output / (stem + ".jpg")) as exported:
        assert original.tobytes() == exported.tobytes()
    os.utime(image, (accessed + 86400, modified))
    direct = recipe(binary, "run", settings, album, root / "Neuer Lauf")
    assert all("2000-01-02" in Path(r["plan"]["destination"]).name for r in direct["outputs"])


def sized_photo(original, byte_count):
    # Uncompressed XMP whitespace changes only the file size. The photo and
    # its pixels are identical across the decimal unit boundaries.
    packet = '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description/></rdf:RDF>'

    def png(padding):
        info = PngImagePlugin.PngInfo()
        info.add_itxt("XML:com.adobe.xmp", packet + " " * padding)
        data = io.BytesIO()
        original.save(data, "PNG", pnginfo=info)
        return data.getvalue()

    data = png(byte_count - len(png(0)))
    assert len(data) == byte_count
    return data


def test_sizes(binary, root):
    folder = root / "Grenzwerte"
    folder.mkdir()
    cases = [(999, "0.999", "999B"), (1000, "1", "1kB"), (1001, "1.001", "1.001kB"),
             (12340, "12.34", "12.34kB"), (999999, "999.999", "999.999kB"),
             (1000000, "1000", "1MB"), (1000001, "1000.001", "1.000001MB")]
    with Image.open(PHOTO) as original:
        thumbnail = original.resize((8, 8))
    thumbnail.info.clear()
    settings = root / "Größen.json"
    write_json(settings, {"schema_version": 1, "name": "{size_bytes}_{size_kb}_{size_auto}",
                          "outputs": [{"format": "webp"}]})
    archive = root / "Grenzwerte.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as handle:
        for i, (count, _, _) in enumerate(cases):
            path = folder / f"Foto{i}.png"
            path.write_bytes(sized_photo(thumbnail, count))
            handle.write(path, path.name)
    assert archive.stat().st_size < 100000
    for source, dest in [(folder, root / "Größen"), (archive, root / "ZIP-Größen")]:
        plan = recipe(binary, "plan", settings, source, dest)
        expected = [f"{count}_{kb}_{auto}.webp" for count, kb, auto in cases]
        verify_plan(binary, plan, root / "Größenplan.json", expected)
        for output in paths(plan):
            with Image.open(output) as decoded:
                assert decoded.convert("RGB").tobytes() == thumbnail.convert("RGB").tobytes()


def extra(tag, data):
    return struct.pack("<HH", tag, len(data)) + data


def add_member(archive, name, data, local, central):
    entry = zipfile.ZipInfo(name, date_time=(2015, 4, 5, 0, 0, 0))
    entry.extra = local
    archive.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED)
    entry.extra = central  # Written when the central directory is closed.


def test_zip_dates(binary, root):
    sample = root / "Referenz.jpg"
    photo(sample, capture="2018:05:06 12:00:00")
    data = sample.read_bytes()
    created, accessed = -1, 951782400  # 1969-12-31 and leap day 2000-02-29
    ut = extra(0x5455, struct.pack("<Biii", 7, 1262304000, accessed, created))
    central_ut = extra(0x5455, struct.pack("<Bi", 7, 1262304000))
    def ntfs(creation, access):
        return extra(10, struct.pack("<IHHQQQ", 0, 1, 24, 0, access, creation))
    def ticks(seconds):
        return (seconds + 11644473600) * 10000000

    archive = root / "Zeitstempel.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as handle:
        add_member(handle, "A.jpg", data, ut, central_ut)
        add_member(handle, "B.jpg", data, b"", ntfs(ticks(accessed), ticks(created)))
        add_member(handle, "C.jpg", data, ntfs(0, ticks(accessed)) + ut, central_ut)
    settings = root / "ZIP-Rezept.json"
    write_json(settings, {"schema_version": 1, "name": "{name}_{created_date}_{accessed_date}", "outputs": [{}]})
    plan = recipe(binary, "plan", settings, archive, root / "ZIP-Zeiten")
    verify_plan(binary, plan, root / "ZIP-Plan.json", ["A_1969-12-31_2000-02-29.jpg",
                "B_2000-02-29_1969-12-31.jpg", "C_1969-12-31_2000-02-29.jpg"])
    for local, token, label in [(b"", "created_date", "Erstellungsdatum"),
                                (extra(0x5455, struct.pack("<Bi", 4, created)), "accessed_date", "Zugriffsdatum")]:
        with zipfile.ZipFile(archive, "w") as handle:
            add_member(handle, "Ohne.jpg", data, local, b"")
        dest = root / "Fehlendes Datum"
        write_json(settings, {"schema_version": 1, "name": "{" + token + "}", "outputs": [{}]})
        error = recipe(binary, "run", settings, archive, dest, code=1)
        assert label in error["message"] and error["blocked_outputs"][0]["archive_member"] == "Ohne.jpg"
        assert not dest.exists()
        write_json(settings, {"schema_version": 1, "name": "{{" + token + "}}_{size_bytes}", "outputs": [{}]})
        assert paths(recipe(binary, "plan", settings, archive, dest))[0].stem == "{" + token + "}_" + str(len(data))


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory() as temp:
        for check in (test_folder, test_sizes, test_zip_dates):
            check(binary, Path(temp))
    print("Erstellungsdatum, Zugriffsdatum und alle drei Größenangaben in Vorschau und Export bestätigt.")
