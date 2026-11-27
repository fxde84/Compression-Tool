"""Resolve conflicts from the same source in opposite directions and decode each output."""

import sys
import tempfile
from collections import Counter
from pathlib import Path
from xml.etree import ElementTree as ET

import png
from PIL import Image, ImageChops

from embedded_xmp_cli import EXIF, FORMATS, camera_with_packet
from exif_resize_cli import LAYOUT, reference
from extended_xmp_cli import RDF, TIFF, XML, jpeg_packets, segment
from metadata_resize_cli import MAKER_NOTE, XMP_KEY, output, read_xmp, save_source
from png_cli import chunk
from resize_cli import invoke, job, write_json


NATIVE, TAG = "prefer_native", "prefer_tag_700"
NS = {"r": RDF, "f": "urn:fixture:photo", "t": TIFF}


def packet(fields, attrs="", subject=""):
    return (f'<r:RDF xmlns:r="{RDF}" xmlns:f="urn:fixture:photo" xmlns:t="{TIFF}">'
            f'<r:Description r:about="{subject}" {attrs}>{fields}</r:Description></r:RDF>').encode()


def packets():
    def common(de, lang, title, authors, city, extra):
        return (f'<f:title><r:Alt><r:li xml:lang="de">{de}</r:li>'
                f'<r:li xml:lang="{lang}">{title}</r:li></r:Alt></f:title>'
                '<f:authors><r:Seq>' + ''.join(f'<r:li>{a}</r:li>' for a in authors) + '</r:Seq></f:authors>'
                f'<f:place r:parseType="Resource"><f:city>{city}</f:city>{extra}</f:place>'
                f'<f:keywords><r:Bag><r:li>Bild</r:li><r:li>{city}</r:li></r:Bag></f:keywords>')
    native = packet(common("Küste", "en", "Coast", ["Ada", "Flo"], "Kiel", "<f:country>DE</f:country>")
                    + '<f:rating r:parseType="Resource"><r:value>3</r:value><f:max>5</f:max></f:rating>'
                    + '<f:link r:resource="urn:native"/>',
                    't:Orientation="2" t:ImageWidth="48" f:editor="Ada" f:credit="Studio" f:nativeOnly="N"')
    tag = packet(common("Hafen", "fr", "Port", ["Flo", "Ada", "Kim"], "Bonn", "<f:river>Rhein</f:river>")
                 + '<f:credit r:parseType="Resource"><r:value>Archiv</r:value><f:year>2026</f:year></f:credit>'
                 + '<f:link>Adresse</f:link>',
                 't:Orientation="6" t:ImageWidth="048" f:editor="Flo" f:rating="4" f:tagOnly="T"')
    return native, tag


def target(path, policy, *, exif=False, xmp=True):
    spec = output(path, keep_exif=exif, keep_xmp=xmp)
    spec["resize"]["size"] = {"mode": "percent", "percent": 50}
    spec["resize"].setdefault("metadata", {})["xmp_conflict"] = policy
    return spec


def check_fields(data, policy, width):
    desc, = ET.fromstring(data).findall("r:Description", NS)

    def field(name):
        return desc.findtext(name, namespaces=NS)

    tag = policy == TAG
    assert field("f:editor") == ("Flo" if tag else "Ada")
    assert field("f:nativeOnly") == "N" and field("f:tagOnly") == "T"
    assert field("f:place/f:city") == ("Bonn" if tag else "Kiel")
    assert field("f:place/f:country") == "DE" and field("f:place/f:river") == "Rhein"
    assert field("f:rating/r:value") == ("4" if tag else "3") and field("f:rating/f:max") == "5"
    assert field("f:credit/r:value") == ("Archiv" if tag else "Studio") and field("f:credit/f:year") == "2026"
    titles = desc.findall("f:title/r:Alt/r:li", NS)
    assert len(titles) == 3 and {n.get(f"{{{XML}}}lang"): n.text for n in titles} == {
        "de": "Hafen" if tag else "Küste", "en": "Coast", "fr": "Port"}
    assert [n.text for n in desc.findall("f:authors/r:Seq/r:li", NS)] == (["Flo", "Ada", "Kim"] if tag else ["Ada", "Flo"])
    assert Counter(n.text for n in desc.findall("f:keywords/r:Bag/r:li", NS)) == {"Bild": 1, "Kiel": 1, "Bonn": 1}
    link = desc.find("f:link", NS)
    assert (link.text, link.get(f"{{{RDF}}}resource")) == (("Adresse", None) if tag else (None, "urn:native"))
    assert field("t:Orientation") == "1" and field("t:ImageWidth") == str(width)


def check_outputs(binary, root):
    native, tag = packets()
    image = reference(LAYOUT[1], 16)
    inputs, checks, originals = [], [], {}
    for fmt in FORMATS:
        src = root / f"input.{fmt}"
        exif_orientation = 8 if fmt == "jpg" else None
        save_source(src, image, EXIF + camera_with_packet(exif_orientation, tag, "<", 1), native)
        originals[src] = src.read_bytes()
        outputs = []
        for dst in FORMATS:
            for policy in (NATIVE, TAG):
                path = root / f"from-{fmt}-{policy}.{dst}"
                outputs.append(target(path, policy, exif=True))
                checks.append((path, fmt, policy, exif_orientation, True))
        for policy in (TAG, NATIVE):
            path = root / f"stripped-{fmt}-{policy}.png"
            outputs.append(target(path, policy, xmp=False))
            checks.append((path, fmt, policy, exif_orientation, False))
        inputs.append((src.name, outputs))
    recipe, saved = root / "outputs.json", root / "plan.json"
    write_json(recipe, job(*inputs))
    plan = invoke(binary, "plan", "--job", recipe)
    write_json(saved, plan)
    results = invoke(binary, "run", "--plan", saved)["outputs"]
    planned = [p for source in plan["inputs"] for p in source["outputs"]]
    for report, before, (path, fmt, policy, exif_orientation, keep) in zip(results, planned, checks, strict=True):
        assert report["verified"] and report["plan"] == before
        hint = 6 if policy == TAG else 2
        applied = exif_orientation or hint
        expected = reference(LAYOUT[applied], 8)
        resize = before["resize"]
        assert resize["settings"]["metadata"]["xmp_conflict"] == policy
        assert resize["xmp_orientation"] == hint and resize["applied_orientation"] == applied
        assert resize.get("xmp_conflicts_resolved", 0) == (8 if keep else 0)
        assert (before["width"], before["height"]) == (2 * expected.width, 2 * expected.height)
        with Image.open(path) as out:
            out.load()
            assert out.size == expected.size
            diff = ImageChops.difference(out.convert("RGB"), expected)
            assert max(v for _, v in diff.getextrema()) <= (4 if "jpg" in (fmt, path.suffix[1:]) else 0)
            if keep:
                check_fields(read_xmp(out), policy, expected.width)
                exif = out.getexif()
                assert 700 not in exif and exif.get_ifd(34665)[37500] == MAKER_NOTE
                assert (exif[256], exif[257]) == expected.size
            else:
                assert read_xmp(out) is None and "exif" not in out.info
    assert all(path.read_bytes() == data for path, data in originals.items())


def check_errors(binary, root):
    native, tag = packets()
    image = reference(LAYOUT[1], 16)
    src, recipe = root / "bad.webp", root / "bad.json"
    first, blocked = root / "blocked/first.png", root / "blocked/second.png"
    save_source(src, image, EXIF + camera_with_packet(None, tag, ">", 7), native)
    for strict in (output(blocked, keep_xmp=True), target(blocked, "error")):
        write_json(recipe, job((src.name, [target(first, NATIVE), strict])))
        assert "Widersprüchliche XMP-Ausrichtungen" in invoke(binary, "run", "--job", recipe, code=1)["message"]
        assert not first.parent.exists()
    write_json(recipe, job((src.name, [target(blocked, "newest")])))
    assert "newest" in invoke(binary, "plan", "--job", recipe, code=1)["message"]
    # Disagreement within either input packet has no valid cross-packet preference.
    invalid = packet("<f:name>A</f:name><f:name>B</f:name>")
    valid = packet("", 'f:name="C"')
    for bad_native, bad_tag in ((invalid, valid), (valid, invalid)):
        save_source(src, image, EXIF + camera_with_packet(None, bad_tag, ">", 7), bad_native)
        for policy in (TAG, NATIVE):
            write_json(recipe, job((src.name, [target(blocked, policy)])))
            error = invoke(binary, "plan", "--job", recipe, code=1)["message"]
            assert "Widersprüchliche XMP-Werte" in error and "name" in error
            assert not first.parent.exists()


def check_missing_and_distinct_subjects(binary, root):
    image = reference(LAYOUT[1], 16)
    native = packet("", 'f:id="N" t:Orientation="2"', "urn:first")
    tag = packet("", 'f:id="T" t:Orientation="6"', "urn:second")
    recipe = root / "subjects.json"
    for i, (first, second, expected_ids) in enumerate((
        (native, None, {"N"}), (None, tag, {"T"}), (tag, tag, {"T"}), (native, tag, {"N", "T"}),
    )):
        src = root / f"subjects-{i}.png"
        tiff = EXIF + camera_with_packet(None, second, ">", 1) if second else None
        save_source(src, image, tiff, first)
        paths = [root / f"subjects-{i}-{p}.webp" for p in (NATIVE, TAG)]
        write_json(recipe, job((src.name, [target(path, p) for path, p in zip(paths, (NATIVE, TAG), strict=True)])))
        reports = invoke(binary, "run", "--job", recipe)["outputs"]
        for p, path, report in zip((NATIVE, TAG), paths, reports, strict=True):
            hint = 2 if expected_ids == {"N"} or (len(expected_ids) == 2 and p == NATIVE) else 6
            resize = report["plan"]["resize"]
            assert report["verified"] and resize["applied_orientation"] == hint
            assert "xmp_conflicts_resolved" not in resize  # different subjects have distinct RDF fields
            with Image.open(path) as out:
                expected = reference(LAYOUT[hint], 8)
                assert out.size == expected.size and out.convert("RGB").tobytes() == expected.tobytes()
                descs = ET.fromstring(read_xmp(out)).findall("r:Description", NS)

                def values(name):
                    prefix, local = name.split(":")
                    return [d.get(f"{{{NS[prefix]}}}{local}", d.findtext(name, namespaces=NS)) for d in descs]

                assert set(values("f:id")) == expected_ids
                assert values("t:Orientation") == ["1"] * len(expected_ids)


def check_extended(binary, root):
    large = "Welle 🌊 " * 13000
    native = packet(f"<f:caption>{large}</f:caption>", 'f:nativeOnly="N"')
    tag = packet("", 'f:caption="kurz" f:tagOnly="T"')
    image = reference(LAYOUT[1], 16)
    src, recipe = root / "large.png", root / "large.json"
    tiff = EXIF + camera_with_packet(None, tag, ">", 1)
    save_source(src, image, tiff, native)
    files = [root / f"large-{policy}.jpg" for policy in (NATIVE, TAG)]
    write_json(recipe, job((src.name, [target(path, policy) for path, policy in zip(files, (NATIVE, TAG), strict=True)])))
    assert all(r["verified"] for r in invoke(binary, "run", "--job", recipe)["outputs"])
    for path, caption in zip(files, (large, "kurz"), strict=True):
        main, extension = jpeg_packets(path)
        assert (extension is not None) == (caption == large)
        roots = [ET.fromstring(p) for p in (main, extension) if p is not None]
        assert [n.text for tree in roots for n in tree.findall(".//f:caption", NS)] == [caption]
        for name in ("nativeOnly", "tagOnly"):
            assert sum(len(tree.findall(f".//f:{name}", NS)) for tree in roots) == 1
    # The chosen native source may itself consist of multiple Extended-XMP segments.
    raw = files[0].read_bytes()
    src = root / "dual-extended.jpg"
    src.write_bytes(raw[:2] + segment(tiff) + raw[2:])
    outputs = [root / f"from-extended-{p}.webp" for p in (NATIVE, TAG)]
    write_json(recipe, job((src.name, [target(path, p) for path, p in zip(outputs, (NATIVE, TAG), strict=True)])))
    assert all(r["verified"] for r in invoke(binary, "run", "--job", recipe)["outputs"])
    for path, caption in zip(outputs, (large, "kurz"), strict=True):
        with Image.open(path) as out:
            assert ET.fromstring(read_xmp(out)).findtext(".//f:caption", namespaces=NS) == caption


def check_rgba16(binary, root):
    src, recipe = root / "rgba16.png", root / "rgba16.json"
    pixels = [[(0x2345+i, 257+j, 60001+i*j, (0, 513, 65535)[i]) for i in range(3)] for j in range(2)]
    with src.open("wb") as stream:
        png.Writer(6, 4, greyscale=False, alpha=True, bitdepth=16).write(
            stream, [[v for pixel in row for _ in range(2) for v in pixel] for row in pixels for _ in range(2)])
    raw = src.read_bytes()
    native, tag = packets()
    src.write_bytes(raw[:33] + chunk(b"eXIf", camera_with_packet(None, tag, "<", 1))
                    + chunk(b"iTXt", XMP_KEY.encode() + bytes(5) + native) + raw[33:])
    outputs = [root / f"rgba16-{p}.png" for p in (NATIVE, TAG)]
    write_json(recipe, job((src.name, [target(path, p) for path, p in zip(outputs, (NATIVE, TAG), strict=True)])))
    assert all(r["verified"] for r in invoke(binary, "run", "--job", recipe)["outputs"])
    for path, expected in zip(outputs, ([row[::-1] for row in pixels], list(zip(*reversed(pixels)))), strict=True):
        w, h, rows, info = png.Reader(bytes=path.read_bytes()).read()
        assert (w, h, info["bitdepth"], info["alpha"]) == (len(expected[0]), len(expected), 16, True)
        assert [list(row) for row in rows] == [[v for pixel in row for v in pixel] for row in expected]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        binary, root = Path(sys.argv[1]).resolve(), Path(temp)
        policies = invoke(binary, "capabilities")["resize"]["metadata"]["xmp_conflict"]
        assert policies == {"default": "error", "values": ["error", NATIVE, TAG]}
        check_outputs(binary, root)
        check_errors(binary, root)
        check_missing_and_distinct_subjects(binary, root)
        check_extended(binary, root)
        check_rgba16(binary, root)
    print("Per-output XMP preference verified across nine format pairs, saved plans, Extended XMP and RGBA16")
