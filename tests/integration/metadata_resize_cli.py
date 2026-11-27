"""Compare independently decoded metadata and oriented pixels for every format pair."""

import struct
import sys
import tempfile
from pathlib import Path
from xml.etree import ElementTree as ET

from PIL import Image, ImageChops, ImageOps, PngImagePlugin

from exif_resize_cli import LAYOUT, exif_tiff, reference
from icc_resize_cli import make_profile
from png_cli import chunk
from resize16_cli import read_png, write_png
from resize_cli import invoke, job, target, write_json


DATE = "2026:01:02 03:04:05"
MAKER_NOTE = b"vendor reference\0\x06\xff"
XMP_KEY = "XML:com.adobe.xmp"
TIFF = "http://ns.adobe.com/tiff/1.0/"


def camera(orientation):
    exif = Image.Exif()
    exif.endian = ">" if orientation in (None, 2, 4, 6, 8) else "<"
    if orientation is not None:
        exif[274] = orientation
    exif[256], exif[257] = 48, 32
    exif[271], exif[315] = "Reference Camera", "FX"
    exif[34665] = {36867: DATE, 37500: MAKER_NOTE, 40962: 48, 40963: 32}
    return exif


def packet(orientation, width, height, element=False, padding=0):
    # The aliased namespace, unrelated lookalike, Unicode and packet padding must survive.
    attr = "" if element else f" pic:Orientation='{orientation}'"
    node = f"<pic:Orientation>{orientation}</pic:Orientation>" if element else ""
    return (f"""<?xpacket begin="\ufeff" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pic="{TIFF}" xmlns:ex="http://ns.adobe.com/exif/1.0/"
 xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:other="urn:example:reference"
 other:Orientation="7" pic:ImageWidth="{width}" ex:PixelYDimension="{height}"{attr}>
{node}<pic:ImageLength>{height}</pic:ImageLength><ex:PixelXDimension>{width}</ex:PixelXDimension>
<dc:rights><rdf:Alt><rdf:li xml:lang="x-default">© Flo &amp; Co.</rdf:li></rdf:Alt></dc:rights>
</rdf:Description></rdf:RDF></x:xmpmeta>""" + " " * padding + '<?xpacket end="w"?>').encode()


def save_source(path, image, exif=None, xmp=None, icc=None, compressed=False):
    options = {}
    if exif is not None:
        options["exif"] = exif
    if icc is not None:
        options["icc_profile"] = icc
    if path.suffix == ".png":
        if xmp is not None:
            tags = PngImagePlugin.PngInfo()
            tags.add_itxt(XMP_KEY, xmp.decode(), zip=compressed)
            options["pnginfo"] = tags
    elif xmp is not None:
        options["xmp"] = xmp
    if path.suffix == ".jpg":
        options.update(quality=100, subsampling=0)
    elif path.suffix == ".webp":
        options["lossless"] = True
    image.save(path, **options)


def output(path, *, keep_exif=False, keep_xmp=False, width=16):
    spec = target(str(path), "width", width=width, resampling="nearest",
                  quality=100 if Path(path).suffix == ".jpg" else None)
    if keep_exif or keep_xmp:
        spec["resize"]["metadata"] = {"exif": keep_exif, "xmp": keep_xmp}
    return spec


def read_xmp(image):
    if image.format == "PNG":
        text = image.info.get(XMP_KEY)
        return text.encode() if text is not None else None
    return image.info.get("xmp")


def check_matrix(binary, root):
    recipe, saved = root / "job.json", root / "plan.json"
    colors = reference(LAYOUT[1], 16)
    profile, _ = make_profile()
    for orientation, rows in LAYOUT.items():
        # EXIF takes precedence over a stale XMP orientation.
        xmp_value = 2 if orientation == 6 else orientation
        expected = reference(rows, 8)
        inputs, fixtures, checks = [], [], []
        for ext in ("png", "jpg", "webp"):
            source = root / f"o{orientation}.{ext}"
            save_source(source, colors, camera(orientation), packet(xmp_value, 48, 32, orientation % 2),
                        profile, compressed=orientation % 2 == 0)
            fixtures.append((source, source.read_bytes()))
            outputs = []
            for dest in ("png", "jpg", "webp"):
                for exif, xmp in ((False, False), (True, False), (False, True), (True, True)):
                    path = root / f"o{orientation}-{ext}-{int(exif)}{int(xmp)}.{dest}"
                    outputs.append(output(path, keep_exif=exif, keep_xmp=xmp, width=expected.width))
                    checks.append((path, exif, xmp, 4 if "jpg" in (ext, dest) else 0))
            inputs.append((source.name, outputs))
        write_json(recipe, job(*inputs))
        plan = invoke(binary, "plan", "--job", recipe)
        write_json(saved, plan)
        reports = invoke(binary, "run", "--plan", saved)["outputs"]
        for report, (path, keep_exif, keep_xmp, tolerance) in zip(reports, checks, strict=True):
            assert report["verified"]
            resize = report["plan"]["resize"]
            assert resize["applied_orientation"] == orientation and resize["xmp_orientation"] == xmp_value
            flags = {"exif": keep_exif, "xmp": keep_xmp}
            assert resize.get("metadata_output", {"exif": False, "xmp": False}) == flags
            with Image.open(path) as im:
                im.load()
                assert im.size == expected.size and im.info["icc_profile"] == profile
                assert ImageOps.exif_transpose(im).tobytes() == im.tobytes()
                error = ImageChops.difference(im.convert("RGB"), expected)
                assert max(high for _, high in error.getextrema()) <= tolerance, path
                assert ("exif" in im.info) == keep_exif
                if keep_exif:
                    tags = im.getexif()
                    assert tags[274] == 1 and (tags[256], tags[257]) == im.size
                    assert (tags[271], tags[315]) == ("Reference Camera", "FX")
                    sub = tags.get_ifd(34665)
                    assert (sub[40962], sub[40963]) == im.size
                    assert sub[36867] == DATE and sub[37500] == MAKER_NOTE
                actual = read_xmp(im)
                assert actual == (packet(1, *expected.size, orientation % 2) if keep_xmp else None), path
                if actual:
                    ET.fromstring(actual)
        assert all(path.read_bytes() == data for path, data in fixtures)


def check_xmp_orientation(binary, root):
    image = reference(LAYOUT[1], 16)
    # The orientation is only in XMP. Exercise scalar, qualified and split XML text.
    base = packet(6, 48, 32, element=True)
    forms = [b"0<![CDATA[6]]>", b"<rdf:value>6</rdf:value>", b"&#54;"]
    for i, value in enumerate(forms):
        src, export, rerun = (root / f"xmp-{i}.{ext}" for ext in ("png", "webp", "jpg"))
        xml = base.replace(b">6</pic:Orientation>", b">" + value + b"</pic:Orientation>")
        save_source(src, image, camera(None) if i == 0 else None, xml)
        recipe = root / "repeat.json"
        write_json(recipe, job((src.name, [output(export, keep_exif=True, keep_xmp=True)])))
        plan = invoke(binary, "run", "--job", recipe)["outputs"][0]["plan"]["resize"]
        assert plan["applied_orientation"] == 6
        assert plan["metadata_output"] == {"exif": i == 0, "xmp": True}
        write_json(recipe, job((export.name, [output(rerun, keep_xmp=True)])))
        second = invoke(binary, "run", "--job", recipe)["outputs"][0]["plan"]["resize"]
        assert second["applied_orientation"] == 1
        with Image.open(rerun) as im:
            assert im.size == (16, 24)
            error = ImageChops.difference(im, reference(LAYOUT[6], 8))
            assert max(high for _, high in error.getextrema()) <= 4
            field = ET.fromstring(read_xmp(im)).find(f".//{{{TIFF}}}Orientation")
            assert "".join(field.itertext()) == "1"


def check_rgba16(binary, root):
    rows = [[(60003+i+j*3, 33, 19, (0, 1, 65535)[i]) for i in range(3)] for j in range(2)]
    src, dest = root / "16.png", root / "rotated16.png"
    write_png(src, rows)
    data = src.read_bytes()
    block = chunk(b"eXIf", camera(6).tobytes()[6:])
    block += chunk(b"iTXt", XMP_KEY.encode() + bytes(5) + packet(6, 3, 2))
    src.write_bytes(data[:33] + block + data[33:])
    recipe = root / "16.json"
    write_json(recipe, job((src.name, [output(dest, keep_exif=True, keep_xmp=True, width=2)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    assert read_png(dest, False, True) == [list(row) for row in zip(*reversed(rows))]
    with Image.open(dest) as im:
        assert im.getexif()[274] == 1 and read_xmp(im) == packet(1, 2, 3)


def check_limits(binary, root):
    image = reference(LAYOUT[1], 16)
    src, recipe = root / "limit.png", root / "limit.json"
    dest = root / "blocked" / "large.jpg"
    save_source(src, image, camera(6), packet(6, 48, 32, padding=65535), compressed=True)
    compact = root / "unpadded.jpg"
    write_json(recipe, job((src.name, [output(compact, keep_xmp=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    with Image.open(compact) as im:
        assert len(read_xmp(im)) < 65502 and ET.fromstring(read_xmp(im)) is not None
    write_json(recipe, job((src.name, [output(root / "without-xmp.jpg", keep_exif=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    for bad in (b"<open>", packet(9, 48, 32)):
        save_source(src, image, xmp=bad)
        write_json(recipe, job((src.name, [output(dest, keep_xmp=True)])))
        assert "XMP" in invoke(binary, "run", "--job", recipe, code=1)["message"]
        assert not dest.parent.exists()

    # A single oversized TIFF block likewise has no complete JPEG representation.
    exif = camera(1)
    exif[270] = "A" * 66000
    save_source(src, image, exif=exif)
    write_json(recipe, job((src.name, [output(dest, keep_exif=True)])))
    assert "APP1" in invoke(binary, "plan", "--job", recipe, code=1)["message"]
    assert not dest.parent.exists()


def check_unmodified_packet(binary, root):
    # No image-specific XMP fields: preserve every packet byte, including arbitrary keywords.
    plain = '<rdf:Description xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" ' \
            'xmlns:f="urn:fx" f:Orientation="8" f:title="Küste &amp; Meer"/>'
    src, dest = root / "thumb.png", root / "thumb.webp"
    original = exif_tiff([6], "<")
    save_source(src, reference(LAYOUT[1], 16), exif=b"Exif\0\0" + original, xmp=plain.encode())
    recipe = root / "thumb.json"
    write_json(recipe, job((src.name, [output(dest, keep_exif=True, keep_xmp=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    with Image.open(dest) as im:
        assert im.getexif()[274] == 1 and read_xmp(im) == plain.encode()
        tiff = im.info["exif"].removeprefix(b"Exif\0\0")
        directory = struct.unpack_from("<I", tiff, 4)[0]
        pointer = directory + 2 + 12 * struct.unpack_from("<H", tiff, directory)[0]
        assert original[pointer:pointer+4] != bytes(4) and tiff[pointer:pointer+4] == bytes(4)


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_matrix(binary, root)
        check_xmp_orientation(binary, root)
        check_rgba16(binary, root)
        check_limits(binary, root)
        check_unmodified_packet(binary, root)
    print("288 EXIF/XMP round trips, XMP-only orientation, second export, RGBA16 and APP1 limits verified")
