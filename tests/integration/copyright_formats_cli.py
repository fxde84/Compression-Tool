"""Verify PNG/WebP copyright carriers, original bitstreams, and independent resize outputs."""
import sys
import tempfile
from pathlib import Path
from xml.etree import ElementTree as ET

from PIL import Image, ImageCms, PngImagePlugin

from copyright_cli import (DC, OLD, RDF, camera_tags, check_change, encoded_chunks,
                           expected_change, read_copyright, recipe, scan_data)
from png_cli import chunk
from resize_cli import color_pattern, invoke, write_json


VALUE = "© Foto Müller – 東京 & Partner"
XMP = "XML:com.adobe.xmp"
TITLE = "Foto am See"
NOTE = "Unabhängige Bildnotiz"


def packet():
    return (f'<rdf:RDF xmlns:rdf="{RDF}" xmlns:dc="{DC}"><rdf:Description rdf:about="">'
            f'<dc:title>{TITLE}</dc:title><dc:rights><rdf:Alt><rdf:li xml:lang="x-default">'
            f'{OLD}</rdf:li></rdf:Alt></dc:rights></rdf:Description></rdf:RDF>').encode()


def originals(album):
    color = color_pattern((40, 32)).convert("RGBA")
    color.putalpha(Image.frombytes("L", color.size, bytes((x % 4) * 85 for y in range(32) for x in range(40))))
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    before = {}
    for kind in ("tEXt", "zTXt", "iTXt", "empty", "XMP", "EXIF"):
        tags = PngImagePlugin.PngInfo()
        tags.add_text("Kommentar", NOTE, zip=True)
        options = {}
        if kind == "iTXt":
            tags.add_itxt("Copyright", OLD, lang="de", tkey="Urheberrecht", zip=True)
        elif kind in ("tEXt", "zTXt", "empty"):
            tags.add_text("Copyright", "" if kind == "empty" else OLD, zip=kind == "zTXt")
        elif kind == "XMP":
            tags.add_itxt(XMP, packet().decode(), zip=True)
        else:
            options["exif"] = camera_tags(0, OLD)
        path = album / f"{kind}.png"
        color.save(path, pnginfo=tags, icc_profile=profile, **options)
        before[path.name] = None if kind == "empty" else OLD
    for filename, options, notice in [
        ("VP8-Alpha.webp", dict(lossless=False, quality=87, icc_profile=profile, xmp=packet()), OLD),
        ("VP8L-EXIF.webp", dict(lossless=True, exact=True, icc_profile=profile, exif=camera_tags(0, OLD)), OLD),
        ("VP8L-pur.webp", dict(lossless=True, exact=True), None),
    ]:
        path = album / filename
        color.save(path, **options)
        kinds = [chunk[:4] for chunk in encoded_chunks(path)]
        if options["lossless"]:
            assert kinds == [b"VP8L"], (filename, kinds)
        else:
            assert kinds == [b"ALPH", b"VP8 "], (filename, kinds)
        before[filename] = notice
    return before


def check_original(source, dest, change):
    assert encoded_chunks(source) == encoded_chunks(dest), dest
    if change["action"] == "unchanged":
        assert source.read_bytes() == dest.read_bytes(), dest
    with Image.open(source) as a, Image.open(dest) as b:
        a.load()
        b.load()
        assert a.size == b.size and a.mode == b.mode == "RGBA", dest
        assert a.tobytes() == b.tobytes(), dest
        assert a.info.get("icc_profile") == b.info.get("icc_profile"), dest
        if "exif" in a.info:
            for tag in (270, 274, 315):
                assert a.getexif()[tag] == b.getexif()[tag], (dest, tag)
            assert a.getexif().get_ifd(34665) == b.getexif().get_ifd(34665), dest
        if change["action"] != "unchanged" or read_copyright(a):
            assert read_copyright(b) == change["after"], dest
        if source.suffix == ".png":
            assert a.text["Kommentar"] == b.text["Kommentar"] == NOTE, dest
            if "Copyright" in a.text:
                assert b.text["Copyright"] == change["after"], dest
                if isinstance(a.text["Copyright"], PngImagePlugin.iTXt):
                    assert b.text["Copyright"].lang == "de" and b.text["Copyright"].tkey == "Urheberrecht", dest
        xmp_key = XMP if source.suffix == ".png" else "xmp"
        if xmp_key in a.info:
            xml = ET.fromstring(b.info[xmp_key])
            assert xml.findtext(f".//{{{DC}}}title") == TITLE, dest
            assert xml.findtext(f".//{{{DC}}}rights/{{{RDF}}}Alt/{{{RDF}}}li") == change["after"], dest


def container_edits(binary, root):
    album = root / "Metadatenquellen"
    album.mkdir()
    before = originals(album)
    original_bytes = {name: (album / name).read_bytes() for name in before}
    for mode in ("fill_missing", "replace"):
        settings, dest = root / f"{mode}.json", root / mode
        write_json(settings, recipe(mode, VALUE))
        args = ["--recipe", settings, "--input", album, "--output", dest]
        plan = invoke(binary, "plan", *args)
        rows = [row for group in plan["inputs"] for row in group["outputs"]]
        assert {Path(row["source"]).name for row in rows} == set(before) and len(rows) == len(before)
        saved = root / "Formatplan.json"
        write_json(saved, plan)
        report = invoke(binary, "run", "--plan", saved)
        assert report["status"] == "completed"
        for row, result in zip(rows, report["outputs"], strict=True):
            source = Path(row["source"])
            change = expected_change(before[source.name], mode, VALUE)
            check_change(row, change)
            check_change(result["plan"], change)
            assert result["verified"] and Path(row["destination"]).samefile(dest / source.name)
            check_original(source, dest / source.name, change)
        second = root / f"{mode}-erneut"
        repeated = invoke(binary, "run", "--recipe", settings, "--input", dest, "--output", second)
        assert repeated["status"] == "completed" and len(repeated["outputs"]) == len(before)
        for result in repeated["outputs"]:
            name = Path(result["plan"]["source"]).name
            retained = expected_change(before[name], mode, VALUE)["after"]
            check_change(result["plan"], expected_change(retained, mode, VALUE))
            assert result["verified"] and (second / name).read_bytes() == (dest / name).read_bytes(), name
    assert all((album / name).read_bytes() == content for name, content in original_bytes.items())


def webp_alpha_hint(binary, root):
    folder = root / "VP8L ohne Alphahinweis"
    folder.mkdir()
    for name in ("transparent", "opak"):
        image = color_pattern((24, 16)).convert("RGBA")
        if name == "transparent":
            image.putpixel((5, 3), (12, 15, 54, 37))
        source = folder / (name + ".webp")
        image.save(source, lossless=True, exact=True)
        raw = bytearray(source.read_bytes())
        assert raw[12:16] == b"VP8L" and bool(raw[24] & 16) == (name == "transparent")
        # This VP8L header bit is a hint. Erase it while retaining the actual encoded alpha values.
        raw[24] &= ~16
        source.write_bytes(raw)
    dest, settings = root / "Mit VP8X", root / "Alphatest.json"
    write_json(settings, recipe("fill_missing", VALUE))
    report = invoke(binary, "run", "--recipe", settings, "--input", folder, "--output", dest)
    assert report["status"] == "completed" and len(report["outputs"]) == 2
    for source in folder.glob("*.webp"):
        output = dest / source.name
        raw = output.read_bytes()
        assert raw[12:16] == b"VP8X" and bool(raw[20] & 16) == (source.stem == "transparent"), source
        assert encoded_chunks(source) == encoded_chunks(output), output
        with Image.open(output) as image:
            assert read_copyright(image) == VALUE


def converted_edits(binary, root):
    folder = root / "Skalierungsquellen"
    folder.mkdir()
    image = color_pattern((40, 32))
    image.save(folder / "PNG-Quelle.png", exif=camera_tags(0, None))
    image.save(folder / "WebP-Quelle.webp", lossless=True, exact=True, xmp=packet())
    before = {"PNG-Quelle.png": None, "WebP-Quelle.webp": OLD}
    for carrier in ("tEXt", "zTXt", "iTXt"):
        name = f"PNG-{carrier}.png"
        image.save(folder / name)
        before[name] = OLD
    settings = root / "Varianten.json"
    # EXIF and XMP transfer are intentionally left at their recipe defaults.
    outputs = [{"format": ext, "folder": ext, "resize": {"size": {"mode": "width", "width": width}}}
               for ext, width in [("png", 20), ("webp", 10), ("jpg", 5)]]
    outputs[-1]["quality"] = 87
    write_json(settings, {"schema_version": 1, "outputs": outputs})
    reference = root / "Kontrollausgaben"
    args = ["--recipe", settings, "--input", folder, "--output"]
    assert invoke(binary, "run", *args, reference)["status"] == "completed"
    # Keep identical pixels in the controls. Plain resize must not silently drop native copyright text.
    for carrier in ("tEXt", "zTXt", "iTXt"):
        tags = PngImagePlugin.PngInfo()
        if carrier == "iTXt":
            tags.add_itxt("Copyright", OLD, lang="de", zip=True)
        else:
            tags.add_text("Copyright", OLD, zip=carrier == "zTXt")
        src = folder / f"PNG-{carrier}.png"
        image.save(src, pnginfo=tags)
        if carrier == "iTXt":
            # PNG text can legally follow IDAT, including compressed iTXt.
            raw = src.read_bytes()
            text = chunk(*tags.chunks[0][:2])
            end = chunk(b"IEND", b"")
            assert raw.endswith(end) and raw.count(text) == 1
            src.write_bytes(raw[:-len(end)].replace(text, b"") + text + end)
        with Image.open(src) as expected:
            assert expected.text["Copyright"] == OLD

    guarded = root / "Gemischter Auftrag.json"
    size = {"size": {"mode": "width", "width": 20}}
    mixed = {"schema_version": 1, "inputs": [{"source": str(folder / "PNG-tEXt.png"), "outputs": [
        {"destination": str(root / "mit.png"), "resize": size, "copyright": {"value": VALUE}},
        {"destination": str(root / "ohne.png"), "resize": size},
    ]}]}
    write_json(guarded, mixed)
    for command in ("plan", "run"):
        refusal = invoke(binary, command, "--job", guarded, code=1)["message"]
        assert "ohne.png" in refusal and "PNG-Copyright-Text" in refusal, refusal
    assert not (root / "mit.png").exists() and not (root / "ohne.png").exists()
    # On a source without that native text chunk, the same mixed job must remain valid.
    mixed["inputs"][0]["source"] = str(folder / "PNG-Quelle.png")
    write_json(guarded, mixed)
    plan = invoke(binary, "plan", "--job", guarded)
    with_notice, without = plan["inputs"][0]["outputs"]
    check_change(with_notice, expected_change(None, "fill_missing", VALUE))
    assert "copyright" not in without
    saved = root / "Gemischter Plan.json"
    write_json(saved, plan)
    report = invoke(binary, "run", "--plan", saved)
    assert report["status"] == "completed" and all(row["verified"] for row in report["outputs"])
    with Image.open(root / "mit.png") as approved, Image.open(root / "ohne.png") as normal:
        assert read_copyright(approved) == VALUE and read_copyright(normal) is None
        assert approved.tobytes() == normal.tobytes()
    unknown = root / "Weiteres Textfeld.png"
    tags = PngImagePlugin.PngInfo()
    tags.add_text("Copyright", OLD)
    tags.add_text("Kommentar", NOTE)
    image.save(unknown, pnginfo=tags)
    for mode in ("fill_missing", "replace"):
        config = recipe(mode, VALUE)
        config["outputs"] = outputs
        write_json(settings, config)
        dest = root / f"Varianten-{mode}"
        report = invoke(binary, "run", *args, dest)
        assert report["status"] == "completed" and len(report["outputs"]) == len(outputs) * len(before)
        for result in report["outputs"]:
            row = result["plan"]
            path = Path(row["destination"])
            original = Path(row["source"])
            change = expected_change(before[original.name], mode, VALUE)
            check_change(row, change)
            control = reference / path.relative_to(dest)
            with Image.open(path) as output, Image.open(control) as baseline:
                assert result["verified"] and read_copyright(output) == change["after"], path
                assert output.size == {".png": (20, 16), ".webp": (10, 8), ".jpg": (5, 4)}[path.suffix]
                assert output.size == baseline.size and output.mode == baseline.mode and output.tobytes() == baseline.tobytes(), path
                assert 270 not in output.getexif(), path
                metadata = output.info.get(XMP, output.info.get("xmp"))
                if metadata:
                    assert ET.fromstring(metadata).find(f".//{{{DC}}}title") is None, path
            if path.suffix == ".jpg":
                assert scan_data(path.read_bytes()) == scan_data(control.read_bytes()), path
            else:
                assert encoded_chunks(path) == encoded_chunks(control), path
    refusal = invoke(binary, "plan", "--recipe", settings, "--file", unknown, "--output", root / "Blockiert", code=1)
    assert "PNG-Block tEXt" in refusal["message"], refusal

    # EXIF and the escaped Explorer XMP each have their own JPEG-APP1 limit.
    for source, value, field in [
        ("PNG-Quelle.png", "X" * 65_536, "EXIF"),
        ("WebP-Quelle.webp", "©" + "&" * 14_000, "XMP"),
    ]:
        config = recipe("replace", value)
        config["outputs"] = [outputs[-1]]
        write_json(settings, config)
        refusal = invoke(binary, "plan", "--recipe", settings, "--file", folder / source,
                         "--output", root / "Zu gross", code=1)
        assert field in refusal["message"] and "JPEG-APP1" in refusal["message"], refusal
        assert not (root / "Zu gross").exists()


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        container_edits(binary, root)
        webp_alpha_hint(binary, root)
        converted_edits(binary, root)
    print("PNG/WebP copyright carriers, unchanged RGB/alpha and bitstreams, idempotence and 15 resize variants verified.")
