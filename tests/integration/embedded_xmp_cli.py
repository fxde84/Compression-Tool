"""Generate EXIF-tag-700 fixtures and independently check pixel orientation and metadata."""

import struct
import sys
import tempfile
import zlib
from pathlib import Path

import png
from PIL import Image, ImageChops, ImageOps

from exif_resize_cli import LAYOUT, reference
from extended_xmp_cli import check_model, fixture_packets, jpeg_packets
from icc_resize_cli import make_profile
from metadata_resize_cli import DATE, MAKER_NOTE, camera, output, packet, read_xmp, save_source
from png_cli import chunk
from resize_cli import invoke, job, write_json


EXIF = b"Exif\0\0"
FORMATS = ("png", "webp", "jpg")


def entries(tiff, endian, offset=8):
    count, = struct.unpack_from(endian + "H", tiff, offset)
    start = offset + 2
    return {struct.unpack_from(endian + "H", tiff, pos)[0]: pos
            for pos in range(start, start + 12 * count, 12)}


def camera_with_packet(orientation, xml, endian, kind):
    tags = camera(orientation)
    tags.endian = endian
    tags[700] = xml
    tiff = bytearray(tags.tobytes()[6:])
    pos = entries(tiff, endian)[700]
    struct.pack_into(endian + "H", tiff, pos + 2, kind)
    return tiff


def check_matrix(binary, root):
    recipe, saved = root / "matrix.json", root / "plan.json"
    inputs, checks, originals = [], [], {}
    colors = reference(LAYOUT[1], 16)
    for fmt in FORMATS:
        # EXIF wins over stale XMP in PNG. WebP has XMP in two places. JPEG uses only tag 700.
        orientation = 6 if fmt == "png" else None
        xml_orientation = 2 if orientation else 6
        xml = packet(xml_orientation, 48, 32)
        endian = "<" if fmt == "webp" else ">"
        tiff = camera_with_packet(orientation, xml, endian, 7 if fmt == "jpg" else 1)
        src = root / f"input.{fmt}"
        save_source(src, colors, EXIF + tiff, xml if fmt == "webp" else None)
        originals[src] = src.read_bytes()
        targets = []
        for dst in FORMATS:
            for exif, xmp in ((False, False), (True, False), (False, True), (True, True)):
                path = root / f"{fmt}-{int(exif)}{int(xmp)}.{dst}"
                targets.append(output(path, keep_exif=exif, keep_xmp=xmp))
                checks.append((path, exif, xmp, fmt, xml_orientation, tiff))
        inputs.append((src.name, targets))
    write_json(recipe, job(*inputs))
    write_json(saved, invoke(binary, "plan", "--job", recipe))
    reports = invoke(binary, "run", "--plan", saved)["outputs"]
    expected = reference(LAYOUT[6], 8)
    for report, (path, exif, xmp, fmt, xmp_orientation, tiff) in zip(reports, checks, strict=True):
        assert report["verified"]
        info = report["plan"]["resize"]
        assert info["xmp_orientation"] == xmp_orientation and info["applied_orientation"] == 6
        assert info.get("metadata_output", {"exif": False, "xmp": False}) == {"exif": exif, "xmp": xmp}
        with Image.open(path) as image:
            image.load()
            assert image.size == expected.size and ImageOps.exif_transpose(image).tobytes() == image.tobytes()
            diff = ImageChops.difference(image.convert("RGB"), expected)
            assert max(high for _, high in diff.getextrema()) <= (4 if "jpg" in (fmt, path.suffix[1:]) else 0)
            assert read_xmp(image) == (packet(1, *expected.size) if xmp else None)
            assert ("exif" in image.info) == exif
            if exif:
                tags = image.getexif()
                assert 700 not in tags and tags.get(274) == (1 if fmt == "png" else None)
                assert (tags[256], tags[257]) == expected.size and tags[271] == "Reference Camera"
                sub = tags.get_ifd(34665)
                assert sub[36867] == DATE and sub[37500] == MAKER_NOTE
                assert (sub[40962], sub[40963]) == expected.size
                raw = image.info["exif"].removeprefix(EXIF)
                assert b"rdf:Description" not in raw and b"Flo" not in raw
                assert raw.index(MAKER_NOTE) == tiff.index(MAKER_NOTE)
    assert all(path.read_bytes() == before for path, before in originals.items())


def check_inline(binary, root):
    # Tag 700 is the only IFD0 entry. Both flags should yield just native XMP.
    tiff = b"II" + struct.pack("<HIHHHI", 42, 8, 1, 700, 1, 4) + b"<x/>" + bytes(4)
    src, dest, recipe = root / "inline.png", root / "inline.webp", root / "inline.json"
    save_source(src, reference(LAYOUT[1], 16), EXIF + tiff)
    write_json(recipe, job((src.name, [output(dest, keep_exif=True, keep_xmp=True)])))
    result = invoke(binary, "run", "--job", recipe)["outputs"][0]
    assert result["verified"] and result["plan"]["resize"]["metadata_output"] == {"exif": False, "xmp": True}
    with Image.open(dest) as image:
        assert "exif" not in image.info and read_xmp(image) == b"<x/>"
    # Inline packets may also precede another tag in a retained directory.
    tiff = camera_with_packet(6, b"<x/>", "<", 1)
    save_source(src, reference(LAYOUT[1], 16), EXIF + tiff)
    dest = root / "inline-camera.webp"
    write_json(recipe, job((src.name, [output(dest, keep_exif=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    with Image.open(dest) as image:
        assert image.getexif().get_ifd(34665)[37500] == MAKER_NOTE
        assert 700 not in image.getexif() and b"<x/>" not in image.info["exif"] and read_xmp(image) is None


def check_rgba16(binary, root):
    src, dest = root / "alpha16.png", root / "turned16.png"
    profile, _ = make_profile()
    rows = [[(0x1234+i, 255+j, 61001+i*j, (0, 257, 65535)[i]) for i in range(3)] for j in range(2)]
    with src.open("wb") as stream:
        png.Writer(6, 4, greyscale=False, alpha=True, bitdepth=16).write(
            stream, [[v for pixel in row for _ in range(2) for v in pixel] for row in rows for _ in range(2)])
    raw = src.read_bytes()
    tiff = camera_with_packet(None, packet(6, 6, 4), "<", 7)
    src.write_bytes(raw[:33] + chunk(b"eXIf", tiff) + chunk(b"iCCP", b"RGB\0\0" + zlib.compress(profile)) + raw[33:])
    recipe = root / "alpha16.json"
    write_json(recipe, job((src.name, [output(dest, keep_exif=True, keep_xmp=True, width=2)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    w, h, samples, info = png.Reader(bytes=dest.read_bytes()).read()
    assert (w, h, info["bitdepth"], info["planes"], info["alpha"]) == (2, 3, 16, 4, True)
    assert [list(row) for row in samples] == [[v for pixel in col for v in pixel] for col in zip(*reversed(rows))]
    with Image.open(dest) as image:
        assert image.info["icc_profile"] == profile and read_xmp(image) == packet(1, 2, 3)


def check_large(binary, root):
    # The single alignment byte following the large packet belongs to TIFF, not to XML.
    _, _, xml = fixture_packets()
    if len(xml) % 2 == 0:
        xml += b" "
    offset = 8 + 2 + 2 * 12 + 4
    tiff = (b"MM" + struct.pack(">HIH", 42, 8, 2)
            + struct.pack(">HHI", 315, 2, 3) + b"FX\0\0"
            + struct.pack(">HHII", 700, 7, len(xml), offset) + bytes(4) + xml + bytes(1))
    src, jpg, again = root / "large.png", root / "large.jpg", root / "again.webp"
    save_source(src, reference(LAYOUT[1], 16), EXIF + tiff)
    recipe = root / "large.json"
    for source, dest, orientation in ((src, jpg, 6), (jpg, again, 1)):
        write_json(recipe, job((source.name, [output(dest, keep_exif=True, keep_xmp=True)])))
        result = invoke(binary, "run", "--job", recipe)["outputs"][0]
        assert result["verified"] and result["plan"]["resize"]["applied_orientation"] == orientation
        with Image.open(dest) as image:
            assert image.size == (16, 24) and dict(image.getexif()) == {315: "FX"}
            assert len(image.info["exif"]) <= 64
            if dest == jpg:
                main, extension = jpeg_packets(dest)
                assert len(extension) > 65502
                check_model([main, extension], image.size, True)
            else:
                check_model([read_xmp(image)], image.size, False)

    # A MakerNote after the large packet must keep its TIFF offset. JPEG can still retain XMP alone.
    save_source(src, reference(LAYOUT[1], 16), EXIF + camera_with_packet(None, xml, ">", 1))
    blocked = root / "exif-too-large.jpg"
    write_json(recipe, job((src.name, [output(blocked, keep_exif=True, keep_xmp=True)])))
    assert "APP1" in invoke(binary, "plan", "--job", recipe, code=1)["message"] and not blocked.exists()
    only_xmp = root / "large-xmp-only.jpg"
    write_json(recipe, job((src.name, [output(only_xmp, keep_xmp=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    check_model(jpeg_packets(only_xmp), (16, 24), True)


def check_errors(binary, root):
    src, recipe, dest = root / "invalid.png", root / "invalid.json", root / "blocked" / "out.png"
    image = reference(LAYOUT[1], 16)
    xml = packet(6, 48, 32)
    original = camera_with_packet(None, xml, ">", 1)
    fields = entries(original, ">")
    tag = fields[700]
    start, = struct.unpack_from(">I", original, tag + 8)
    sub, = struct.unpack_from(">I", original, fields[34665] + 8)
    note = entries(original, ">", sub)[37500]
    write_json(recipe, job((src.name, [output(dest, keep_exif=True, keep_xmp=True)])))
    for pos, code, value in ((tag+2, "H", 3), (tag+4, "I", 0), (tag+4, "I", 0xffffffff),
                             (tag+8, "I", 0xffffffff), (tag+8, "I", 8), (fields[34665], "H", 700),
                             (note+8, "I", start), (start, "B", 0xff)):
        bad = bytearray(original)
        struct.pack_into(">" + code, bad, pos, value)
        save_source(src, image, EXIF + bad)
        assert "XMP" in invoke(binary, "run", "--job", recipe, code=1)["message"]
        assert not dest.parent.exists()
    save_source(src, image, EXIF + original, xml.replace(b"Flo", b"Ada"))
    message = invoke(binary, "plan", "--job", recipe, code=1)["message"]
    assert "Widersprüchliche XMP-Werte" in message and "rights" in message
    assert not dest.parent.exists()
    stripped = root / "conflict-without-xmp.png"
    write_json(recipe, job((src.name, [output(stripped, keep_exif=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    with Image.open(stripped) as out:
        assert out.size == (16, 24) and read_xmp(out) is None
    save_source(src, image, EXIF + original, packet(3, 48, 32))
    assert "Widersprüchliche XMP-Ausrichtungen" in invoke(binary, "plan", "--job", recipe, code=1)["message"]


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_matrix(binary, root)
        check_inline(binary, root)
        check_rgba16(binary, root)
        check_large(binary, root)
        check_errors(binary, root)
    print("EXIF tag 700 verified across 9 format pairs and 4 metadata settings, including inline and Extended XMP")
