"""Build dual-source XMP in real containers and compare the exported RDF and pixels."""

import sys
import tempfile
from collections import Counter
from pathlib import Path
from xml.etree import ElementTree as ET

from PIL import Image, ImageChops

from embedded_xmp_cli import EXIF, FORMATS, camera_with_packet
from exif_resize_cli import LAYOUT, reference
from extended_xmp_cli import RDF, STANDARD, TIFF, XML, fixture_packets, fragments, jpeg_packets, segment
from metadata_resize_cli import MAKER_NOTE, output, read_xmp, save_source
from resize_cli import invoke, job, write_json


DC = "http://purl.org/dc/elements/1.1/"
NS = {"r": RDF, "d": DC, "f": "urn:photo", "t": TIFF}
NATIVE = f'''<r:RDF xmlns:r="{RDF}" xmlns:d="{DC}" xmlns:f="urn:photo" xmlns:p="urn:native"
 xmlns:t="{TIFF}" xml:base="https://example.org/a/b/">
 <r:Description r:about="image" t:ImageWidth="48" f:by="Flo &amp; Co" p:id="1">
  <d:title><r:Alt><r:li xml:lang="de">Küste</r:li></r:Alt></d:title>
  <d:subject><r:Bag><r:li>Meer</r:li><r:li>Meer</r:li></r:Bag></d:subject>
  <d:creator><r:Seq><r:li>Ada</r:li><r:li>Flo</r:li></r:Seq></d:creator>
  <f:place r:parseType="Resource"><f:city>Kiel</f:city></f:place>
  <f:link xml:base="../links/" r:resource="one"/>
  <f:rating r:parseType="Resource"><r:value>4</r:value><f:scale>5</f:scale></f:rating>
 </r:Description>
 <r:Description r:about="other" f:by="Andere Person"/>
</r:RDF>'''.encode()
TAG = f'''<x:xmpmeta xmlns:x="adobe:ns:meta/"><z:RDF xmlns:z="{RDF}" xmlns:q="{DC}"
 xmlns:a="urn:photo" xmlns:p="urn:embedded" xmlns:pic="{TIFF}">
 <z:Description z:about="https://example.org/a/b/image" pic:Orientation="6" pic:ImageWidth="048" p:id="2" a:rating="4">
  <a:by>Flo &#38; Co</a:by>
  <q:title><z:Alt><z:li xml:lang="x-default">Coast</z:li><z:li xml:lang="DE">Küste</z:li></z:Alt></q:title>
  <q:subject><z:Bag><z:li>Segeln</z:li><z:li>Meer</z:li></z:Bag></q:subject>
  <q:creator><z:Seq><z:li>Ada</z:li><z:li>Flo</z:li></z:Seq></q:creator>
  <a:place><z:Description a:country="DE" a:city="Kiel"/></a:place>
  <a:link z:resource="https://example.org/a/links/one"/>
  <a:note xml:lang="en-GB"><![CDATA[ Keep <this> & that ]]></a:note>
 </z:Description>
</z:RDF></x:xmpmeta>'''.encode()


def check_packet(data):
    descriptions = ET.fromstring(data).findall(".//r:Description", NS)
    image, = [d for d in descriptions if d.get(f"{{{RDF}}}about") == "https://example.org/a/b/image"]
    other, = [d for d in descriptions if d.get(f"{{{RDF}}}about") == "https://example.org/a/b/other"]
    assert other.findtext("f:by", namespaces=NS) == "Andere Person"
    assert len(image.findall("f:by", NS)) == 1 and image.findtext("f:by", namespaces=NS) == "Flo & Co"
    assert image.findtext("{urn:native}id") == "1" and image.findtext("{urn:embedded}id") == "2"
    assert image.findtext("t:Orientation", namespaces=NS) == "1"
    assert image.findtext("t:ImageWidth", namespaces=NS) == "16"
    assert [(n.get(f"{{{XML}}}lang"), n.text) for n in image.findall("d:title/r:Alt/r:li", NS)] == [
        ("x-default", "Coast"), ("de", "Küste")]
    assert Counter(n.text for n in image.findall("d:subject/r:Bag/r:li", NS)) == {"Meer": 2, "Segeln": 1}
    assert [n.text for n in image.findall("d:creator/r:Seq/r:li", NS)] == ["Ada", "Flo"]
    assert image.findtext("f:place/f:city", namespaces=NS) == "Kiel"
    assert image.findtext("f:place/f:country", namespaces=NS) == "DE"
    assert image.find("f:link", NS).get(f"{{{RDF}}}resource") == "https://example.org/a/links/one"
    assert image.findtext("f:rating/r:value", namespaces=NS) == "4"
    assert image.findtext("f:rating/f:scale", namespaces=NS) == "5"
    note = image.find("f:note", NS)
    assert note.text == " Keep <this> & that " and note.get(f"{{{XML}}}lang").lower() == "en-gb"


def check_formats(binary, root):
    image, expected = reference(LAYOUT[1], 16), reference(LAYOUT[6], 8)
    recipe, saved = root / "matrix.json", root / "saved.json"
    originals, inputs, checks = {}, [], []
    for fmt in FORMATS:
        # Reverse the two copies for WebP. Merge semantics must be independent of location.
        native, tag = (TAG, NATIVE) if fmt == "webp" else (NATIVE, TAG)
        src = root / f"dual.{fmt}"
        tiff = camera_with_packet(None, tag, "<" if fmt == "png" else ">", 7)
        save_source(src, image, EXIF + tiff, native, compressed=True)
        originals[src] = src.read_bytes()
        targets = []
        for dst in FORMATS:
            for exif, xmp in ((False, False), (True, False), (False, True), (True, True)):
                path = root / f"{fmt}-{int(exif)}{int(xmp)}.{dst}"
                targets.append(output(path, keep_exif=exif, keep_xmp=xmp))
                checks.append((path, fmt, exif, xmp))
        inputs.append((src.name, targets))
    write_json(recipe, job(*inputs))
    write_json(saved, invoke(binary, "plan", "--job", recipe))
    reports = invoke(binary, "run", "--plan", saved)["outputs"]
    for report, (path, fmt, exif, xmp) in zip(reports, checks, strict=True):
        assert report["verified"] and report["plan"]["resize"]["applied_orientation"] == 6
        with Image.open(path) as out:
            out.load()
            assert out.size == expected.size
            diff = ImageChops.difference(out.convert("RGB"), expected)
            assert max(v for _, v in diff.getextrema()) <= (4 if "jpg" in (fmt, path.suffix[1:]) else 0)
            assert ("exif" in out.info) == exif
            if exif:
                assert 700 not in out.getexif() and out.getexif().get_ifd(34665)[37500] == MAKER_NOTE
            if xmp:
                check_packet(read_xmp(out))
            else:
                assert read_xmp(out) is None
    assert all(path.read_bytes() == before for path, before in originals.items())

    again = root / "rerun.webp"
    write_json(recipe, job(("png-11.jpg", [output(again, keep_xmp=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["plan"]["resize"]["applied_orientation"] == 1
    with Image.open(again) as out:
        assert out.size == expected.size
        check_packet(read_xmp(out))


def check_conflicts(binary, root):
    src, out, recipe = root / "conflict.png", root / "blocked" / "out.png", root / "conflicts.json"
    image = reference(LAYOUT[1], 16)
    write_json(recipe, job((src.name, [output(out, keep_xmp=True)])))
    for before, after, details in (
        ("Flo &#38; Co", "Ada", ("by", "Flo & Co", "Ada")),
        ("Küste", "Berge", ("title", "de", "Küste", "Berge")),
        ('a:city="Kiel"', 'a:city="Bonn"', ("place", "city", "Kiel", "Bonn")),
        ("<z:li>Ada</z:li><z:li>Flo", "<z:li>Flo</z:li><z:li>Ada", ("creator", "Listenposition 1")),
        ('a:rating="4"', 'a:rating="2"', ("rating", "4", "2")),
        ('pic:ImageWidth="048"', 'pic:ImageWidth="32"', ("ImageWidth", "48", "32")),
        ("https://example.org/a/links/one", "https://example.org/a/links/two", ("link", "one", "two")),
        ('<a:link z:resource="https://example.org/a/links/one"/>',
         '<a:link>https://example.org/a/links/one</a:link>', ("link", "Widersprüchliche XMP-Werte")),
        ('a:rating="4">', '><a:rating a:city="Kiel"/>', ("rating", "Widersprüchliche XMP-Werte")),
    ):
        altered = TAG.replace(before.encode(), after.encode())
        assert altered != TAG
        save_source(src, image, EXIF + camera_with_packet(6, altered, "<", 1), NATIVE)
        msg = invoke(binary, "run", "--job", recipe, code=1)["message"]
        assert "Tag 700" in msg and all(key in msg for key in details), msg
        assert not out.parent.exists()
    stripped = root / "without-xmp.jpg"
    write_json(recipe, job((src.name, [output(stripped, keep_exif=True)])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    with Image.open(stripped) as out:
        assert read_xmp(out) is None and 700 not in out.getexif() and out.size == (16, 24)


def check_combined_limit(binary, root):
    def large(field):
        return (f'<r:Description xmlns:r="{RDF}" xmlns:f="urn:large"><f:{field}>'.encode()
                + b"z" * (4 * 1024**2) + f"</f:{field}></r:Description>".encode())
    src, dest, recipe = root / "limit.webp", root / "too-large.png", root / "limit.json"
    save_source(src, reference(LAYOUT[1], 16), EXIF + camera_with_packet(None, large("a"), "<", 1), large("b"))
    for policy in (None, "prefer_native", "prefer_tag_700"):
        spec = output(dest, keep_xmp=True)
        if policy is not None:
            spec["resize"]["metadata"]["xmp_conflict"] = policy
        write_json(recipe, job((src.name, [spec])))
        assert "8 MiB" in invoke(binary, "plan", "--job", recipe, code=1)["message"]
        assert not dest.exists()


def check_extended(binary, root):
    # Put one logical XMP packet in Adobe's two JPEG partitions and another in EXIF.
    main, extension, _ = fixture_packets()
    src, result, reread = root / "ext-src.jpg", root / "ext-out.jpg", root / "ext-final.png"
    extra = f'<r:Description xmlns:r="{RDF}" xmlns:f="urn:job" f:batch="27"/>'.encode()
    save_source(src, reference(LAYOUT[1], 16), EXIF + camera_with_packet(None, extra, ">", 1))
    raw = src.read_bytes()
    src.write_bytes(raw[:2] + segment(STANDARD + main) + b"".join(map(segment, fragments(extension))) + raw[2:])
    recipe = root / "extended.json"
    for origin, dest, orientation in ((src, result, 6), (result, reread, 1)):
        write_json(recipe, job((origin.name, [output(dest, keep_xmp=True)])))
        report = invoke(binary, "run", "--job", recipe)["outputs"][0]
        assert report["verified"] and report["plan"]["resize"]["applied_orientation"] == orientation
    _, exported = jpeg_packets(result)
    assert len(exported) > 65502
    with Image.open(reread) as out:
        tree = ET.fromstring(read_xmp(out))
        assert tree.findtext(".//{urn:job}batch") == "27"
        assert tree.findtext(".//{urn:large}data") == ET.fromstring(extension).findtext(".//{urn:large}data")
        assert tree.findtext(".//{urn:small}by") == "FX & Co"
        assert tree.findtext(".//t:Orientation", namespaces=NS) == "1"


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        binary, root = Path(sys.argv[1]).resolve(), Path(temp)
        check_formats(binary, root)
        check_conflicts(binary, root)
        check_extended(binary, root)
        check_combined_limit(binary, root)
    print("Dual-source XMP: 36 format/metadata combinations, RDF values, conflicts and Extended XMP round trip verified")
