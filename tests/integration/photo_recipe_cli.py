"""Reproduce photo naming from the project's offline NASA photo and known tags."""
import json
import re
import sys
import tempfile
from pathlib import Path
from xml.sax.saxutils import escape

from PIL import Image, PngImagePlugin

from recipe_cli import recipe, zip_pack
from resize_cli import invoke, write_json

PROJECT = Path(__file__).resolve().parents[2]
EXAMPLE = PROJECT / "examples/fotonamen.json"
PHOTO = PROJECT / "tests/fixtures/avif-astronaut.png"


def xmp(title=None, *, date=None, photoshop=False, extra=""):
    fields = extra
    if title is not None:
        fields += ('<dc:title><rdf:Alt><rdf:li xml:lang="de"> </rdf:li>'
                   f'<rdf:li xml:lang="x-default">{escape(title)}</rdf:li></rdf:Alt></dc:title>')
    if date is not None:
        tag = "photoshop:DateCreated" if photoshop else "exif:DateTimeOriginal"
        fields += f'<{tag}>{date}</{tag}>'
    return ('<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" '
            'xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:exif="http://ns.adobe.com/exif/1.0/" '
            'xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/"><rdf:Description rdf:about="">'
            f'{fields}</rdf:Description></rdf:RDF>').encode()


def photo(path, *, packet=None, capture=None, xp=None, description=None, embedded=None, variant=0):
    exif = Image.Exif()
    exif.endian = "<" if variant else ">"
    exif[306] = "2019:01:01 12:30:00"  # Modification is deliberately different from capture.
    if capture is not None:
        exif[34665] = {36867: capture}
    if xp is not None:
        exif[40091] = (xp + chr(0)).encode("utf-16-le")
    if description is not None:
        exif[270] = description
    if embedded is not None:
        exif[700] = embedded
    with Image.open(PHOTO) as original:
        crop = original.crop((variant * 8, 0, 96 + variant * 8, 80))
        if path.suffix == ".png":
            info = PngImagePlugin.PngInfo()
            if packet:
                info.add_itxt("XML:com.adobe.xmp", packet.decode(), zip=True)
            crop.save(path, pnginfo=info, exif=exif)
        elif path.suffix == ".tif":
            crop.save(path, exif=exif.tobytes())
        else:
            options = {"xmp": packet} if packet else {}
            crop.save(path, exif=exif, **options)


def paths(plan):
    return [Path(output["destination"]) for group in plan["inputs"] for output in group["outputs"]]


def test_album(binary, root):
    pack = root / "Kamera"
    pack.mkdir()
    first, second = pack / "DSC_4821.jpg", pack / "DSC_4822.jpg"
    photo(first, packet=xmp("Steg", date="2012-10-10"), xp="Anderer Titel", capture="2024:02:29 23:58:07")
    photo(second, xp="Hafen", capture="2024:03:01 00:04:05", variant=1)
    originals = [path.read_bytes() for path in (first, second)]
    config = json.loads(EXAMPLE.read_text(encoding="utf-8"))
    settings = root / "Foto-Rezept.json"
    saved = root / "Plan.json"
    archive = root / "Kamera.zip"
    zip_pack(archive, pack)
    for src, output in [(pack, root / "Ordner"), (archive, root / "Archiv")]:
        plan = recipe(binary, "plan", EXAMPLE, src, output)
        targets = paths(plan)
        assert [p.name for p in targets] == ["Sommerreise_2024-02-29_Steg.jpg", "Sommerreise_2024-03-01_Hafen.jpg"]
        assert not output.exists()
        write_json(saved, plan)
        result = invoke(binary, "run", "--plan", saved)
        assert result["status"] == "completed" and all(row["verified"] for row in result["outputs"])
        assert [Path(row["plan"]["destination"]) for row in result["outputs"]] == targets
        for source, target in zip((first, second), targets):
            with Image.open(source) as a, Image.open(target) as b:
                assert a.tobytes() == b.tobytes()
                assert a.getexif().get_ifd(34665)[36867] == b.getexif().get_ifd(34665)[36867]
    assert originals == [path.read_bytes() for path in (first, second)]
    config["name"] = "{batch_title}_{title}_Web"
    write_json(settings, config)
    result = recipe(binary, "run", settings, pack, root / "Web")
    assert [Path(row["plan"]["destination"]).name for row in result["outputs"]] == ["Sommerreise_Steg_Web.jpg", "Sommerreise_Hafen_Web.jpg"]
    config["name"] = "{title}_{capture_date}_{capture_time}_{date}"
    write_json(settings, config)
    output = root / "Datum"
    plan = recipe(binary, "plan", settings, pack, output)
    names = [p.name for p in paths(plan)]
    stamp = re.fullmatch(r"Steg_2024-02-29_23-58-07_(\d{4}-\d{2}-\d{2})\.jpg", names[0])
    assert stamp and names[1] == f"Hafen_2024-03-01_00-04-05_{stamp[1]}.jpg", names
    write_json(saved, plan)
    invoke(binary, "run", "--plan", saved)
    assert all(p.is_file() for p in paths(plan))

    photo(second, packet=xmp("  "), xp=" ", variant=1)
    config["name"] = "{batch_title}_{title}"
    for rule, expected in [(None, "DSC_4822"), ({"use": "original_name"}, "DSC_4822"),
                           ({"use": "text", "text": "Foto"}, "Foto"), ({"use": "index"}, "002"),
                           ({"use": "index", "digits": 4}, "0002")]:
        if rule is None:
            config.pop("missing_title")
        else:
            config["missing_title"] = rule
        write_json(settings, config)
        dest = root / ("Ersatz" + expected + ("-default" if rule is None else ""))
        plan = recipe(binary, "plan", settings, pack, dest)
        assert [p.name for p in paths(plan)] == ["Sommerreise_Steg.jpg", f"Sommerreise_{expected}.jpg"]
        recipe(binary, "run", settings, pack, dest)
        assert all(p.is_file() for p in paths(plan))


def test_formats_and_errors(binary, root):
    pack = root / "Formate"
    pack.mkdir()
    settings, output = root / "Format.json", root / "Ergebnis"
    config = {"schema_version": 1, "name": "{title}_{capture_date}_{capture_time}",
              "outputs": [{"format": "png", "resize": {"size": {"mode": "width", "width": 48}}}]}
    write_json(settings, config)
    photo(pack / "A.png", packet=xmp("Fluss & See", date="2021-01-01T00:10:12.25+02:00", photoshop=True))
    photo(pack / "B.webp", packet=xmp(date="2021-10-31T23:04:05Z"), xp="Brücke", variant=1)
    photo(pack / "C.tif", description="Mole", capture="2022:02:28 12:13:14")
    result = recipe(binary, "run", settings, pack, output)
    assert [Path(r["plan"]["destination"]).stem for r in result["outputs"]] == [
        "Fluss & See_2021-01-01_00-10-12", "Brücke_2021-10-31_23-04-05", "Mole_2022-02-28_12-13-14"]
    for row in result["outputs"]:
        with Image.open(row["plan"]["destination"]) as pic:
            assert pic.size == (48, 40) and not pic.getexif() and "XML:com.adobe.xmp" not in pic.info
    # Reading a name in the original-size optimization path must give the same
    # values as reading it for a resized output.
    config["outputs"] = [{}]
    write_json(settings, config)
    assert [p.stem for p in paths(recipe(binary, "plan", settings, pack, root / "Originalmaße"))] == [
        Path(r["plan"]["destination"]).stem for r in result["outputs"]]
    one = root / "Einzelfoto"
    one.mkdir()
    p = one / "DSC.jpg"
    dest = root / "Vorschau"

    def planned(pattern, error=None):
        write_json(settings, {"schema_version": 1, "name": pattern, "outputs": [{}]})
        if error:
            message = recipe(binary, "run", settings, one, dest, code=1)["message"]
            assert error in message and not dest.exists(), message
        else:
            return paths(recipe(binary, "plan", settings, one, dest))[0].stem

    photo(p, packet=xmp(date="2023-12-31"), capture="0000:00:00 00:00:00")
    assert planned("{title}_{capture_date}") == "DSC_2023-12-31"
    planned("{capture_time}", "Aufnahmezeit")
    photo(p)
    planned("{capture_date}", "Kein Aufnahmedatum")
    with Image.open(PHOTO) as reference:
        reference.convert("RGB").save(p)
    assert planned("{title}") == "DSC"
    photo(p, capture="2023:02:29 08:15:00")
    planned("{capture_date}", "Ungültiges EXIF-Aufnahmedatum")
    assert planned("{{title}}_{{capture_date}}") == "{title}_{capture_date}"
    photo(p, packet=xmp("Teil/Datei"))
    planned("{title}", "Ungültiger Dateiname")
    photo(p, packet=xmp("Mole"))
    photo(one / "DSC2.jpg", xp="Mole")
    planned("{title}", "DSC2.jpg")


def test_two_packets(binary, root):
    pack = root / "Pakete"
    pack.mkdir()
    source = pack / "Doppel.jpg"
    photo(source, packet=xmp("Im Bild"), embedded=xmp("In EXIF"))
    settings, dest = root / "Quellen.json", root / "Quellen"
    config = {"schema_version": 1, "name": "{title}", "outputs": [{}]}
    write_json(settings, config)
    assert "title" in recipe(binary, "plan", settings, pack, dest, code=1)["message"]
    config["outputs"] = [{"format": "png", "resize": {"size": {"mode": "width", "width": 48},
                          "metadata": {"xmp_conflict": preference}}}
                         for preference in ("prefer_native", "prefer_tag_700")]
    write_json(settings, config)
    result = recipe(binary, "run", settings, pack, dest)
    assert [Path(r["plan"]["destination"]).name for r in result["outputs"]] == ["Im Bild.png", "In EXIF.png"]
    photo(source, packet=xmp("Gemeinsam", extra="<dc:format>eins</dc:format>"),
          embedded=xmp("Gemeinsam", extra="<dc:format>zwei</dc:format>"))
    config["outputs"] = [{}]
    write_json(settings, config)
    assert paths(recipe(binary, "plan", settings, pack, root / "Einigkeit"))[0].name == "Gemeinsam.jpg"

    photo(source, embedded=xmp("Südstrand", date="2025-05-01"))
    config["name"] = "{title}_{capture_date}"
    config["outputs"] = [{"format": "jxl"}]
    write_json(settings, config)
    archived = root / "JPEG-Archiv"
    recipe(binary, "run", settings, pack, archived)
    assert (archived / "Südstrand_2025-05-01.jxl").is_file()
    config["outputs"] = [{"format": "jpg"}]
    write_json(settings, config)
    restored = root / "Wiederhergestellt"
    recipe(binary, "run", settings, archived, restored)
    assert (restored / "Südstrand_2025-05-01.jpg").read_bytes() == source.read_bytes()


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory() as tmp:
        for check in (test_album, test_formats_and_errors, test_two_packets):
            check(binary, Path(tmp))
    print("Foto-Namensrezepte mit Ordner, ZIP, EXIF, XMP und allen Titelersatzregeln bestanden.")
