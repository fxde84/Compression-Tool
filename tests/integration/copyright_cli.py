"""Verify bulk copyright changes with independently generated and decoded photos."""
import hashlib
import io
import struct
import sys
import tempfile
import zipfile
from datetime import datetime, timedelta
from pathlib import Path
from xml.etree import ElementTree as ET

from PIL import Image, ImageCms, IptcImagePlugin, TiffImagePlugin

from resize_cli import invoke, write_json


PHOTO = Path(__file__).resolve().parents[1] / "fixtures/avif-astronaut.png"
VALUE = "© Foto Müller"
TAG = 33432
EXIF = b"Exif\0\0"
MAKER = b"Copyright test camera\0\xff\x11"
OLD = "Vorhandener Vermerk"
DC = "http://purl.org/dc/elements/1.1/"
RDF = "http://www.w3.org/1999/02/22-rdf-syntax-ns#"


class CopyrightIFD(TiffImagePlugin.ImageFileDirectory_v2):
    # Pillow 13 reads TIFF/EXIF offsets, counts and byte order. Add just the
    # one-byte Exif 3.x UTF-8 field type its built-in dispatch table lacks.
    _load_dispatch = {**TiffImagePlugin.ImageFileDirectory_v2._load_dispatch,
                      129: (1, lambda self, data, legacy: data.rstrip(b"\0").decode("utf-8"))}


def read_copyright(image):
    raw = image.info.get("exif")
    if not raw:
        return None
    file = io.BytesIO(raw.removeprefix(EXIF))
    directory = CopyrightIFD(ifh=file.read(8))
    file.seek(directory.next)
    directory.load(file)
    value = directory.get(TAG)
    if value and not value.isascii():
        assert directory.tagtype[TAG] == 129
    return value or None


def camera_tags(i, copyright_text):
    tags = Image.Exif()
    tags.endian = "<" if i % 2 else ">"
    tags[270] = f"Kameraaufnahme {i:04}"
    tags[274] = i % 8 + 1
    tags[315] = f"Studio {i % 7}"
    date = datetime(2026, 1, 2, 6, 30) + timedelta(seconds=i)
    tags[34665] = {36867: date.strftime("%Y:%m:%d %H:%M:%S"), 37500: MAKER}
    if copyright_text is None:
        return tags.tobytes()
    if copyright_text.isascii():
        tags[TAG] = copyright_text
        return tags.tobytes()
    # Reserve the exact number of bytes via Pillow, then set the type and
    # content of this one fixture tag to UTF-8, leaving all other tags intact.
    value = copyright_text.encode("utf-8") + b"\0"
    tags[TAG] = "x" * (len(value) - 1)
    raw = bytearray(tags.tobytes()[len(EXIF):])
    start, = struct.unpack_from(tags.endian + "I", raw, 4)
    count, = struct.unpack_from(tags.endian + "H", raw, start)
    for pos in range(start + 2, start + 2 + 12 * count, 12):
        tag, kind, size, offset = struct.unpack_from(tags.endian + "HHII", raw, pos)
        if tag == TAG:
            assert kind == 2 and size == len(value) > 4
            struct.pack_into(tags.endian + "H", raw, pos + 2, 129)
            raw[offset:offset + size] = value
            return EXIF + raw
    raise AssertionError("Fixture copyright field missing")


def make_photos(album, count):
    originals = {}
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    with Image.open(PHOTO) as im:
        for i in range(count):
            folder, slot = divmod(i, 100)
            name = Path(f"Kamera-{folder:02}", f"DSC_{slot:03}.jpg")
            path = album / name
            path.parent.mkdir(parents=True, exist_ok=True)
            before = (None, "", VALUE, OLD)[i % 4]
            x, y = i % 80, (i // 8) % 70
            im.crop((x, y, x + 24, y + 18)).save(
                path, quality=87, progressive=i % 13 == 0, subsampling=0,
                exif=camera_tags(i, before), icc_profile=profile, comment=f"Datei {i}".encode())
            originals[name] = before or None
    return originals


def expected_change(before, mode, value=VALUE):
    if before is None:
        return {"before": None, "after": value, "action": "added"}
    if mode == "replace" and before != value:
        return {"before": before, "after": value, "action": "replaced"}
    return {"before": before, "after": before, "action": "unchanged"}


def scan_data(data):
    # Locate the actual Start Of Scan, skipping sized APP segments (which can
    # themselves contain FF DA). For progressive JPEGs this includes all scans.
    assert data.startswith(b"\xff\xd8")
    pos = 2
    while pos < len(data):
        assert data[pos] == 0xff
        while data[pos] == 0xff:
            pos += 1
        if data[pos] == 0xda:
            return data[pos - 1:]
        size = int.from_bytes(data[pos + 1:pos + 3], "big")
        assert size >= 2
        pos += 1 + size
    raise AssertionError("Missing JPEG image scan")


def xmp_default_rights(packet):
    root = ET.fromstring(packet)
    entries = root.findall(f".//{{{DC}}}rights/{{{RDF}}}Alt/{{{RDF}}}li")
    return [entry.text for entry in entries if entry.get("{http://www.w3.org/XML/1998/namespace}lang") == "x-default"]


def check_photo(source, output, change):
    data, exported = source.read_bytes(), output.read_bytes()
    if change["action"] == "unchanged":
        assert data == exported, source
    else:
        assert data != exported, source
    assert scan_data(data) == scan_data(exported), source
    with Image.open(source) as a, Image.open(output) as b:
        assert read_copyright(a) == change["before"], source
        assert read_copyright(b) == change["after"], output
        if change["action"] != "unchanged" and not change["after"].isascii():
            assert "xmp" not in a.info and xmp_default_rights(b.info["xmp"]) == [change["after"]], output
        assert (a.size, a.mode, a.tobytes()) == (b.size, b.mode, b.tobytes()), output
        for tag in (270, 274, 315):
            assert a.getexif()[tag] == b.getexif()[tag], (source, tag)
        for tag in (36867, 37500):
            assert a.getexif().get_ifd(34665)[tag] == b.getexif().get_ifd(34665)[tag], (source, tag)
        for key in ("comment", "icc_profile"):
            assert a.info[key] == b.info[key], (source, key)


def check_change(row, change):
    assert {key: row["copyright"].get(key) for key in change} == change, row["copyright"]


def recipe(mode, value=VALUE):
    return {"schema_version": 1, "copyright": {"value": value, "mode": mode}, "outputs": [{}]}


def run_selection(binary, root, album, source, originals, mode, *, saved_plan, repeat=False):
    settings, saved, dest = root / "Rezept.json", root / "Plan.json", root / "Export"
    root.mkdir()
    write_json(settings, recipe(mode))
    args = ["--recipe", settings, "--input", source, "--output", dest]
    plan = invoke(binary, "plan", *args)
    rows = [row for group in plan["inputs"] for row in group["outputs"]]
    assert len(rows) == len(originals) and not dest.exists()
    for row in rows:
        relative = Path(row["destination"]).relative_to(dest)
        check_change(row, expected_change(originals[relative], mode))
        if source.is_file():
            assert row["archive_member"] == f"{source.stem}/{relative.as_posix()}"
        else:
            assert Path(row["source"]).samefile(album / relative)
    write_json(saved, plan)
    report = invoke(binary, "run", "--plan", saved) if saved_plan else invoke(binary, "run", *args)
    assert report["status"] == "completed" and len(report["outputs"]) == len(originals)
    written = set()
    for planned, result in zip(rows, report["outputs"], strict=True):
        path = Path(planned["destination"])
        relative = path.relative_to(dest)
        assert result["verified"] and result["status"] == "metadata_processed"
        assert result["reason"] == "copyright_verified" and Path(result["plan"]["destination"]) == path
        change = expected_change(originals[relative], mode)
        check_change(result["plan"], change)
        check_photo(album / relative, path, change)
        written.add(relative)
    assert written == set(originals)
    if repeat:
        contents = {p: p.read_bytes() for p in dest.rglob("*.jpg")}
        again = invoke(binary, "run", "--plan", saved)
        assert len(again["outputs"]) == len(contents)
        assert all(r["status"] == "skipped" and r["reason"] == "destination_exists" for r in again["outputs"])
        assert all(p.read_bytes() == data for p, data in contents.items())


def encoded_chunks(path):
    data = path.read_bytes()
    chunks = []
    if path.suffix == ".png":
        pos = 8
        while pos < len(data):
            length = int.from_bytes(data[pos:pos + 4], "big")
            if data[pos + 4:pos + 8] == b"IDAT":
                chunks.append(data[pos:pos + length + 12])
            pos += length + 12
    else:
        pos = 12
        while pos < len(data):
            length = int.from_bytes(data[pos + 4:pos + 8], "little")
            if data[pos:pos + 4] in (b"VP8 ", b"VP8L", b"ALPH"):
                chunks.append(data[pos:pos + length + 8])
            pos += 8 + length + length % 2
    assert chunks, path
    return chunks


def xmp_alternatives(binary, root):
    album, settings = root / "XMP", root / "XMP-Rezept.json"
    album.mkdir()
    source = album / "Foto.jpg"
    packet = f"""<rdf:RDF xmlns:rdf="{RDF}" xmlns:dc="{DC}"><rdf:Description rdf:about="">
        <dc:rights><rdf:Alt><rdf:li xml:lang="x-default">{OLD}</rdf:li>
        <rdf:li xml:lang="de">{OLD}</rdf:li></rdf:Alt></dc:rights>
        <dc:title>Aufnahme am See</dc:title></rdf:Description></rdf:RDF>""".encode()
    with Image.open(PHOTO) as im:
        im.crop((7, 4, 31, 22)).save(source, exif=camera_tags(7, None), xmp=packet)
    original = source.read_bytes()
    for mode in ("fill_missing", "replace"):
        write_json(settings, recipe(mode))
        dest = root / ("XMP-" + mode)
        args = ["--recipe", settings, "--input", album, "--output", dest]
        change = expected_change(OLD, mode)
        check_change(invoke(binary, "plan", *args)["inputs"][0]["outputs"][0], change)
        result, = invoke(binary, "run", *args)["outputs"]
        check_change(result["plan"], change)
        output = dest / source.name
        assert result["verified"] and scan_data(original) == scan_data(output.read_bytes())
        with Image.open(output) as im:
            parsed = ET.fromstring(im.info["xmp"])
            by_language = {entry.get("{http://www.w3.org/XML/1998/namespace}lang"): entry.text for entry in
                           parsed.findall(f".//{{{DC}}}rights/{{{RDF}}}Alt/{{{RDF}}}li")}
            assert by_language == {"x-default": change["after"], "de": change["after"]}
            assert parsed.findtext(f".//{{{DC}}}title") == "Aufnahme am See"
            if mode == "fill_missing":
                assert original == output.read_bytes() and read_copyright(im) is None
            else:
                assert read_copyright(im) == VALUE
        assert source.read_bytes() == original

    source = album / "Titel ohne Rechte.jpg"
    title_only = f"""<rdf:RDF xmlns:rdf="{RDF}" xmlns:dc="{DC}"><rdf:Description rdf:about="">
        <dc:title>Vorhandener Bildtitel</dc:title></rdf:Description></rdf:RDF>""".encode()
    with Image.open(PHOTO) as im:
        im.crop((7, 4, 31, 22)).save(source, exif=camera_tags(7, None), xmp=title_only)
    original = source.read_bytes()
    write_json(settings, recipe("fill_missing"))
    dest = root / "XMP-Titel"
    args = ["--recipe", settings, "--file", source, "--output", dest]
    check_change(invoke(binary, "plan", *args)["inputs"][0]["outputs"][0], expected_change(None, "fill_missing"))
    result, = invoke(binary, "run", *args)["outputs"]
    output = Path(result["plan"]["destination"])
    assert result["verified"] and source.read_bytes() == original and scan_data(original) == scan_data(output.read_bytes())
    with Image.open(output) as im:
        assert read_copyright(im) == VALUE and xmp_default_rights(im.info["xmp"]) == [VALUE]
        assert ET.fromstring(im.info["xmp"]).findtext(f".//{{{DC}}}title") == "Vorhandener Bildtitel"


def iptc_notices(binary, root):
    def dataset(rec, field, value):
        return struct.pack(">BBBH", 0x1c, rec, field, len(value)) + value

    def resource(kind, name, value):
        label = bytes([len(name)]) + name
        return (b"8BIM" + struct.pack(">H", kind) + label + bytes(len(label) % 2)
                + struct.pack(">I", len(value)) + value + bytes(len(value) % 2))

    album, settings = root / "IPTC", root / "IPTC-Rezept.json"
    album.mkdir()
    before = "© Agentur Süd"
    other = b"Press desk profile"
    sources = {}
    for label, charset, encoding in (("UTF8", b"\x1b%G", "utf-8"), ("Latin1", b"\x1b-A", "latin-1"),
                                     ("Legacy", None, "latin-1")):
        source = album / f"{label}.jpg"
        with Image.open(PHOTO) as im:
            im.crop((1, 2, 25, 20)).save(source, exif=camera_tags(8, None))
        iim = dataset(1, 90, charset) if charset else b""
        iim += dataset(2, 5, b"Agenturbild") + dataset(2, 116, before.encode(encoding))
        photoshop = (b"Photoshop 3.0\0" + resource(0x040f, b"Profile", other)
                     + resource(0x0404, b"IPTC", iim) + resource(0x0425, b"", hashlib.md5(iim).digest()))
        image = source.read_bytes()
        start = len(image) - len(scan_data(image))
        original = image[:start] + b"\xff\xed" + struct.pack(">H", 2 + len(photoshop)) + photoshop + image[start:]
        source.write_bytes(original)
        sources[source] = (encoding, original)
    for mode in ("fill_missing", "replace"):
        write_json(settings, recipe(mode))
        dest = root / ("IPTC-" + mode)
        args = ["--recipe", settings, "--input", album, "--output", dest]
        change = expected_change(before, mode)
        for group in invoke(binary, "plan", *args)["inputs"]:
            check_change(group["outputs"][0], change)
        results = invoke(binary, "run", *args)["outputs"]
        assert len(results) == len(sources)
        for result in results:
            check_change(result["plan"], change)
            source = Path(result["plan"]["source"])
            encoding, original = sources[source]
            output = Path(result["plan"]["destination"])
            exported = output.read_bytes()
            assert source.read_bytes() == original and result["verified"]
            assert (original == exported) == (mode == "fill_missing")
            assert scan_data(original) == scan_data(exported)
            with Image.open(output) as im:
                iim = IptcImagePlugin.getiptcinfo(im)
                assert iim[2, 116] == change["after"].encode(encoding) and iim[2, 5] == b"Agenturbild"
                assert read_copyright(im) == (None if mode == "fill_missing" else VALUE)
                resources = im.info["photoshop"]
                assert resources[0x040f] == other and resources[0x0425] == hashlib.md5(resources[0x0404]).digest()
    write_json(settings, recipe("replace", "© 東京"))
    dest = root / "IPTC-blockiert"
    refusal = invoke(binary, "plan", "--recipe", settings, "--file", album / "Latin1.jpg", "--output", dest, code=1)
    assert "Latin-1" in refusal["message"] and not dest.exists(), refusal


def main():
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        album = root / "Originale"
        originals = make_photos(album, 1000)
        digests = {name: hashlib.sha256((album / name).read_bytes()).digest() for name in originals}
        for mode in ("fill_missing", "replace"):
            run_selection(binary, root / mode, album, album, originals, mode, saved_plan=mode == "fill_missing")
            print(f"{mode}: Tags, scan data, pixels and camera metadata verified for {len(originals)} JPEGs.", flush=True)
        archive = root / "Originale.zip"
        subset = {n: v for n, v in originals.items() if n.parts[0] in ("Kamera-00", "Kamera-01")
                  and n.stem in ("DSC_000", "DSC_001", "DSC_002", "DSC_003")}
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
            for name in subset:
                z.write(album / name, f"Originale/{name.as_posix()}")
        source_bytes = archive.read_bytes()
        run_selection(binary, root / "ZIP", album, archive, subset, "fill_missing", saved_plan=True, repeat=True)
        assert archive.read_bytes() == source_bytes
        assert all(hashlib.sha256((album / name).read_bytes()).digest() == digest for name, digest in digests.items())
        xmp_alternatives(binary, root)
        iptc_notices(binary, root)


if __name__ == "__main__":
    main()
