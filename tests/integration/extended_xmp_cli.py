"""Build Adobe APP1 segments independently and compare the decoded RDF and displayed pixels."""

import hashlib
import struct
import sys
import tempfile
from pathlib import Path
from xml.etree import ElementTree as ET

from PIL import Image, ImageChops

from exif_resize_cli import LAYOUT, reference
from icc_resize_cli import make_profile
from metadata_resize_cli import output, read_xmp, save_source
from resize_cli import invoke, job, write_json


STANDARD = b"http://ns.adobe.com/xap/1.0/\0"
EXTENDED = b"http://ns.adobe.com/xmp/extension/\0"
RDF = "http://www.w3.org/1999/02/22-rdf-syntax-ns#"
NOTE = "http://ns.adobe.com/xmp/note/"
TIFF = "http://ns.adobe.com/tiff/1.0/"
XML = "http://www.w3.org/XML/1998/namespace"
BLOB = "Größe 🌊/東京 " * 11000


def guid(data):
    return hashlib.md5(data, usedforsecurity=False).hexdigest().upper().encode()


def segment(data):
    return b"\xff\xe1" + struct.pack(">H", len(data) + 2) + data


def fragments(ext):
    # Deliberately split inside a UTF-8 character, then vary segment sizes.
    cuts = [0, ext.index("🌊".encode()) + 1, *range(50000, len(ext), 50000), len(ext)]
    return [EXTENDED + guid(ext) + struct.pack(">II", len(ext), start) + ext[start:end]
            for start, end in zip(cuts, cuts[1:])]


def fixture_packets():
    # Namespaces on wrappers are inherited; the same prefix has different meanings in each part.
    start = f'<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:r="{RDF}"><r:RDF'
    end = '</r:RDF></x:xmpmeta>'
    small = '<r:Description r:about="" p:by="FX &amp; Co"><p:list><r:Seq><r:li>A</r:li>' \
            '<r:li>B</r:li></r:Seq></p:list>{link}</r:Description>'
    large = f'<r:Description r:about="" t:Orientation="6" t:ImageWidth="48">' \
            f'<t:ImageLength>32</t:ImageLength><p:data>{BLOB}</p:data></r:Description>'
    ext = (start + f' xmlns:t="{TIFF}" xmlns:p="urn:large">' + large + end).encode()
    ref = f'<n:HasExtendedXMP>{guid(ext).decode()}</n:HasExtendedXMP>'
    main = (start + f' xmlns:n="{NOTE}" xmlns:p="urn:small" xml:lang="de">'
            + small.format(link=ref) + end).encode()
    joined = (start + '><r:Description xmlns:p="urn:small" xml:lang="de" '
              + small.format(link="").split(" ", 1)[1] + large.replace('<r:Description ',
                  f'<r:Description xmlns:p="urn:large" xmlns:t="{TIFF}" ') + end).encode()
    return main, ext, joined


def jpeg_packets(path):
    with Image.open(path) as image:
        app1 = [body for name, body in image.applist if name == "APP1"]
    main, = [body[len(STANDARD):] for body in app1 if body.startswith(STANDARD)]
    blocks = [body[len(EXTENDED):] for body in app1 if body.startswith(EXTENDED)]
    assert len(main) <= 65502
    if not blocks:
        return main, None
    assert all(len(b) <= 65458 + 40 for b in blocks)
    ext = b"".join(b[40:] for b in blocks)
    position = 0
    for b in blocks:
        size, offset = struct.unpack(">II", b[32:40])
        assert b[:32] == guid(ext) and size == len(ext) and offset == position
        position += len(b) - 40
    assert b"<?xpacket" not in ext and position == len(ext)
    marker = f"{{{NOTE}}}HasExtendedXMP"
    descs = ET.fromstring(main).iter(f"{{{RDF}}}Description")
    links = [d.attrib[marker] for d in descs if marker in d.attrib]
    assert links == [guid(ext).decode()]
    return main, ext


def check_model(packets, size, extended):
    roots = [ET.fromstring(p) for p in packets]
    descriptions = [d for tree in roots for d in tree.iter(f"{{{RDF}}}Description")]
    assert [d.get("{urn:small}by") for d in descriptions if "{urn:small}by" in d.attrib] == ["FX & Co"]
    assert [node.text for d in descriptions for node in d.findall(f"{{urn:small}}list/{{{RDF}}}Seq/{{{RDF}}}li")] == ["A", "B"]
    parents = {child: parent for tree in roots for parent in tree.iter() for child in parent}
    for d in descriptions:
        if "{urn:small}by" in d.attrib:
            while f"{{{XML}}}lang" not in d.attrib:
                d = parents[d]
            assert d.get(f"{{{XML}}}lang") == "de"
    assert [n.text for d in descriptions for n in d.findall("{urn:large}data")] == [BLOB]
    assert [d.get(f"{{{TIFF}}}Orientation") for d in descriptions if f"{{{TIFF}}}Orientation" in d.attrib] == ["1"]
    assert [d.get(f"{{{TIFF}}}ImageWidth") for d in descriptions if f"{{{TIFF}}}ImageWidth" in d.attrib] == [str(size[0])]
    assert [n.text for d in descriptions for n in d.findall(f"{{{TIFF}}}ImageLength")] == [str(size[1])]
    if not extended:
        tag = f"{{{NOTE}}}HasExtendedXMP"
        assert all(tag not in d.attrib and d.find(tag) is None for d in descriptions)


def check_formats(binary, root, main, ext, joined, plain):
    image = reference(LAYOUT[1], 16)
    profile, _ = make_profile()
    recipe, saved = root / "job.json", root / "plan.json"
    for fmt in ("jpg", "png", "webp"):
        src = root / f"source.{fmt}"
        if fmt == "jpg":
            parts = list(reversed(fragments(ext)))
            parts.insert(2, STANDARD + main)
            src.write_bytes(plain[:2] + b"".join(map(segment, parts)) + plain[2:])
        else:
            save_source(src, image, xmp=joined, icc=profile, compressed=True)
        before = src.read_bytes()
        paths = [root / f"from-{fmt}.{dst}" for dst in ("png", "webp", "jpg")]
        strip = root / f"stripped-{fmt}.jpg"
        write_json(recipe, job((src.name, [*(output(p, keep_xmp=True) for p in paths), output(strip)])))
        write_json(saved, invoke(binary, "plan", "--job", recipe))
        results = invoke(binary, "run", "--plan", saved)["outputs"]
        assert all(r["verified"] for r in results) and src.read_bytes() == before
        with Image.open(strip) as out:
            assert out.size == (16, 24) and not any(b.startswith((STANDARD, EXTENDED)) for _, b in out.applist)
        for dst in paths:
            with Image.open(dst) as out:
                assert out.size == (16, 24) and out.info["icc_profile"] == profile
                diff = ImageChops.difference(out.convert("RGB"), reference(LAYOUT[6], 8))
                assert max(high for _, high in diff.getextrema()) <= (4 if "jpg" in (fmt, dst.suffix[1:]) else 0)
                if dst.suffix != ".jpg":
                    check_model([read_xmp(out)], out.size, False)
                    continue
            first, remainder = jpeg_packets(dst)
            assert len(remainder) > 2 * 65458 and b"Orientation" in first
            check_model([first, remainder], (16, 24), True)
            repeated = root / f"again-{fmt}.png"
            write_json(recipe, job((dst.name, [output(repeated, keep_xmp=True)])))
            result = invoke(binary, "run", "--job", recipe)["outputs"][0]
            assert result["plan"]["resize"]["applied_orientation"] == 1
            with Image.open(repeated) as out:
                assert out.size == (16, 24)
                check_model([read_xmp(out)], out.size, False)


def check_errors(binary, root, main, ext, plain):
    src, dest, recipe = root / "invalid.jpg", root / "blocked/out.png", root / "errors.json"
    write_json(recipe, job((src.name, [output(dest, keep_xmp=True)])))
    std, parts = STANDARD + main, fragments(ext)
    first = parts[0]
    pos = len(EXTENDED) + 32
    wrong_length = first[:pos] + struct.pack(">I", len(ext)+1) + first[pos+4:]
    outside = first[:pos+4] + struct.pack(">I", 0xffffffff) + first[pos+8:]
    changed = first[:-1] + bytes([first[-1] ^ 1])
    for segments in ([std], parts, [std, *parts[1:]], [std, first, *parts], [std, changed, *parts[1:]],
                     [std, wrong_length, *parts[1:]], [std, outside, *parts[1:]], [std, EXTENDED+b"short"],
                     [std.replace(guid(ext), b"0"*32), *parts], [std, first.replace(guid(ext), b"F"*32), *parts[1:]]):
        src.write_bytes(plain[:2] + b"".join(map(segment, segments)) + plain[2:])
        assert "XMP" in invoke(binary, "run", "--job", recipe, code=1)["message"]
        assert not dest.parent.exists()


def check_boundaries(binary, root):
    source, recipe = root / "sized.webp", root / "boundary.json"
    image = reference(LAYOUT[1], 8)
    for size in (65502, 65503, 8 * 1024**2, 8 * 1024**2 + 1):
        start = f'<r:RDF xmlns:r="{RDF}"><r:Description r:about="" xmlns:b="urn:big"><b:data>'.encode()
        end = b'</b:data></r:Description></r:RDF>'
        blob = b"z" * (size - len(start) - len(end))
        xml = start + blob + end
        dest = root / f"boundary-{size}.jpg"
        save_source(source, image, xmp=xml)
        write_json(recipe, job((source.name, [output(dest, keep_xmp=True)])))
        if size > 8 * 1024**2:
            assert "8 MiB" in invoke(binary, "run", "--job", recipe, code=1)["message"]
            assert not dest.exists()
            continue
        assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
        main, ext = jpeg_packets(dest)
        assert (ext is None) == (size == 65502)
        assert (main if ext is None else ext) == xml
        png = dest.with_suffix(".png")
        write_json(recipe, job((dest.name, [output(png, keep_xmp=True)])))
        assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
        with Image.open(png) as out:
            assert read_xmp(out) == xml


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        base = root / "base.jpg"
        save_source(base, reference(LAYOUT[1], 16), icc=make_profile()[0])
        main, ext, joined = fixture_packets()
        check_formats(binary, root, main, ext, joined, base.read_bytes())
        check_errors(binary, root, main, ext, base.read_bytes())
        check_boundaries(binary, root)
    print(f"Extended XMP: {len(ext)} bytes, 9 format pairs, out-of-order UTF-8 chunks, repeated export and malformed inputs verified")
