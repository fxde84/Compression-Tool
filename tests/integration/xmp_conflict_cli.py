"""Resolve conflicts from the same source in opposite directions and decode each output."""

import sys
import tempfile
from collections import Counter
from copy import deepcopy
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


def literal(text, **qualifiers):
    return {"literal": {"text": text, **qualifiers}}


def name(prefixed):
    prefix, local = prefixed.split(":")
    return f"{{{NS[prefix]}}}{local}"


def check_details(details, policy):
    expected = {
        (("f:editor",), None): (literal("Ada"), literal("Flo")),
        (("f:title",), "de"): (literal("Küste"), literal("Hafen")),
        (("f:authors",), None): ({"sequence": list(map(literal, ["Ada", "Flo"]))},
                                 {"sequence": list(map(literal, ["Flo", "Ada", "Kim"]))}),
        (("f:place", "f:city"), None): (literal("Kiel"), literal("Bonn")),
        (("f:rating", "r:value"), None): (literal("3"), literal("4")),
        (("f:credit", "r:value"), None): (literal("Studio"), literal("Archiv")),
        (("f:link",), None): ({"uri": "urn:native"}, literal("Adresse")),
        (("t:Orientation",), None): (literal("2"), literal("6")),
    }
    by_path = {(tuple(d["path"]), d.get("language")): d for d in details}
    assert len(details) == len(by_path) == len(expected)
    for (path, lang), (native, tag) in expected.items():
        d = by_path[tuple(map(name, path)), lang]
        assert (d["subject"], d["native"], d["tag_700"]) == ("", native, tag)
        source = {NATIVE: "native", TAG: "tag_700", "error": None}[policy]
        assert d["selected_source"] == source and d["selected_value"] == (d[source] if source else None)
        assert d.get("normalized_text") == ("1" if source and path == ("t:Orientation",) else None)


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
        assert resize["xmp_orientation_conflict"] == {"native": 2, "tag_700": 6}
        if keep:
            check_details(resize["xmp_conflicts"], policy)
        else:
            assert "xmp_conflicts" not in resize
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
        for cmd in ("plan", "run"):
            err = invoke(binary, cmd, "--job", recipe, code=1)
            assert "Widersprüchliche XMP-Ausrichtungen" in err["message"]
            assert Path(err["destination"]) == blocked and err["xmp_orientation_conflict"] == {"native": 2, "tag_700": 6}
            check_details(err["xmp_conflicts"], "error")
        assert not first.parent.exists()
    write_json(recipe, job((src.name, [target(blocked, "error", xmp=False)])))
    err = invoke(binary, "plan", "--job", recipe, code=1)
    assert err["xmp_conflicts"] == [] and err["xmp_orientation_conflict"] == {"native": 2, "tag_700": 6}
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
            assert "xmp_conflicts" not in resize
            assert ("xmp_orientation_conflict" in resize) == (len(expected_ids) == 2)
            with Image.open(path) as out:
                expected = reference(LAYOUT[hint], 8)
                assert out.size == expected.size and out.convert("RGB").tobytes() == expected.tobytes()
                descs = ET.fromstring(read_xmp(out)).findall("r:Description", NS)

                def values(name):
                    prefix, local = name.split(":")
                    return [d.get(f"{{{NS[prefix]}}}{local}", d.findtext(name, namespaces=NS)) for d in descs]

                assert set(values("f:id")) == expected_ids
                assert values("t:Orientation") == ["1"] * len(expected_ids)


def check_blocked_batch(binary, root):
    base = root / "stapel"
    base.mkdir()
    out = base / "ausgaben"
    a, b, missing = base / "küste.png", base / "hafen.jpg", base / "see.webp"
    image = reference(LAYOUT[1], 16)
    native, tag = packets()
    save_source(a, image, EXIF + camera_with_packet(None, tag, ">", 1), native)
    save_source(b, image, EXIF + camera_with_packet(1, packet("", 'f:city="Bonn"'), "<", 1),
                packet("", 'f:city="Kiel"'))
    originals = {p: p.read_bytes() for p in (a, b)}
    recipe, saved = base / "auftrag.json", base / "plan.json"
    batch = job(
        (a.name, [target(out / "fertig.webp", NATIVE), target(out / "eins.jpg", "error"),
                  target(out / "nur-drehung.png", "error", xmp=False), target(out / "zwei.webp", "error")]),
        (missing.name, [target(out / "fehlt.png", TAG), {"destination": str(out / "fehlt.webp")}]),
        (b.name, [target(out / "ort.webp", "error"), target(out / "format.unknown", TAG)]),
    )
    write_json(recipe, batch)
    err = invoke(binary, "plan", "--job", recipe, code=1)
    assert invoke(binary, "run", "--job", recipe, "--progress", code=1) == err
    blocked = err["blocked_outputs"]
    assert err["status"] == "error" and "inputs" not in err
    assert [(Path(d["source"]), Path(d["destination"]).name) for d in blocked] == [
        (a, "eins.jpg"), (a, "nur-drehung.png"), (a, "zwei.webp"), (missing, "fehlt.png"),
        (missing, "fehlt.webp"), (b, "ort.webp"), (b, "format.unknown")]
    for key in ("message", "destination", "xmp_conflicts", "xmp_orientation_conflict"):
        assert err[key] == blocked[0][key]
    for d in blocked[:3]:
        assert d["xmp_orientation_conflict"] == {"native": 2, "tag_700": 6}
    check_details(blocked[0]["xmp_conflicts"], "error")
    assert blocked[1]["xmp_conflicts"] == [] and blocked[2]["xmp_conflicts"] == blocked[0]["xmp_conflicts"]
    city, = blocked[5]["xmp_conflicts"]
    assert (city["path"], city["native"], city["tag_700"], city["selected_value"]) == (
        [name("f:city")], literal("Kiel"), literal("Bonn"), None)
    assert "xmp_orientation_conflict" not in blocked[5]
    for d in (blocked[3], blocked[4], blocked[6]):
        assert "xmp_conflicts" not in d and "xmp_orientation_conflict" not in d and d["message"]

    # An earlier read failure must leave later XMP diagnostics available.
    reordered = deepcopy(batch)
    reordered["inputs"][0:2] = reversed(reordered["inputs"][0:2])
    write_json(recipe, reordered)
    err = invoke(binary, "run", "--job", recipe, code=1)
    assert err["blocked_outputs"] == blocked[3:5] + blocked[:3] + blocked[5:]
    assert err["message"] == blocked[3]["message"] and "xmp_conflicts" not in err
    assert not out.exists()

    # Use the listed destinations to fix the job and independently read its exports.
    fixes = {d["destination"]: p for d, p in zip(blocked[:3], (TAG, NATIVE, NATIVE), strict=True)}
    fixes[blocked[5]["destination"]] = TAG
    for entry in batch["inputs"]:
        for spec in entry["outputs"]:
            if spec["destination"] in fixes:
                spec["resize"]["metadata"]["xmp_conflict"] = fixes[spec["destination"]]
    batch["inputs"][2]["outputs"][1]["destination"] = str(out / "format.png")
    save_source(missing, image)
    write_json(recipe, batch)
    write_json(saved, invoke(binary, "plan", "--job", recipe))
    result = invoke(binary, "run", "--plan", saved)
    assert result["status"] == "completed" and len(result["outputs"]) == 8
    assert all(r["verified"] for r in result["outputs"])
    for filename, policy in (("eins.jpg", TAG), ("zwei.webp", NATIVE), ("fertig.webp", NATIVE)):
        with Image.open(out / filename) as exported:
            check_fields(read_xmp(exported), policy, exported.width)
    with Image.open(out / "nur-drehung.png") as exported:
        assert read_xmp(exported) is None and exported.tobytes() == reference(LAYOUT[2], 8).tobytes()
    with Image.open(out / "ort.webp") as exported:
        assert ET.fromstring(read_xmp(exported)).findtext(".//f:city", namespaces=NS) == "Bonn"
    assert all(p.read_bytes() == before for p, before in originals.items())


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
    reports = invoke(binary, "run", "--job", recipe)["outputs"]
    for report, chosen in zip(reports, (large, "kurz"), strict=True):
        detail, = report["plan"]["resize"]["xmp_conflicts"]
        assert report["verified"] and detail["path"] == [name("f:caption")]
        assert (detail["native"], detail["tag_700"], detail["selected_value"]) == (
            literal(large), literal("kurz"), literal(chosen))
    for path, caption in zip(files, (large, "kurz"), strict=True):
        main, extension = jpeg_packets(path)
        assert (extension is not None) == (caption == large)
        roots = [ET.fromstring(p) for p in (main, extension) if p is not None]
        assert [n.text for tree in roots for n in tree.findall(".//f:caption", NS)] == [caption]
        for field in ("nativeOnly", "tagOnly"):
            assert sum(len(tree.findall(f".//f:{field}", NS)) for tree in roots) == 1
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


def check_subjects_and_types(binary, root):
    # Reuse a prefix for a different namespace, and reuse a field name on distinct subjects.
    def source_packet(native):
        prefix = "photo" if native else "q"
        fields = (
            '<f:item r:parseType="Resource"><f:value>A &amp; B</f:value></f:item>'
            '<f:titles><r:Alt><r:li xml:lang="de">Grün</r:li></r:Alt></f:titles>'
            '<f:label xml:space="preserve" xml:lang="EN">  North  </f:label>'
            if native else
            '<f:item><r:Bag><r:li>z</r:li><r:li>z</r:li></r:Bag></f:item>'
            '<f:titles><r:Alt><r:li>Erste</r:li><r:li>Zweite</r:li></r:Alt></f:titles>'
            '<f:label r:datatype="urn:code">  North  </f:label>')
        return (f'<r:RDF xmlns:r="{RDF}" xmlns:{prefix}="urn:fixture:photo" xmlns:t="{TIFF}" '
                f'xmlns:k="urn:{"a" if native else "b"}"><r:Description r:about="urn:image" '
                f't:ImageWidth="{"48" if native else "50"}" k:id="extra">{fields.replace("f:", prefix + ":")}'
                f'</r:Description><r:Description r:about="urn:preview" {prefix}:label="{"A" if native else "B"}"/>'
                '</r:RDF>').encode()

    src, recipe, saved = root / "types.png", root / "types.json", root / "types-plan.json"
    save_source(src, reference(LAYOUT[1], 16), EXIF + camera_with_packet(None, source_packet(False), "<", 1),
                source_packet(True))
    sizes = (12, 21)
    paths = [root / f"types-{width}.png" for width in sizes]
    targets = [target(p, policy) for p, policy in zip(paths, (NATIVE, TAG), strict=True)]
    for output_spec, width in zip(targets, sizes, strict=True):
        output_spec["resize"]["size"] = {"mode": "width", "width": width}
    write_json(recipe, job((src.name, targets)))
    plan = invoke(binary, "plan", "--job", recipe)
    repeat = invoke(binary, "plan", "--job", recipe)
    # Available RAM is sampled afresh; the planned image operations and XMP
    # decisions must be identical.
    assert {k: v for k, v in plan.items() if k != "performance"} == {
        k: v for k, v in repeat.items() if k != "performance"
    }

    # A changed detail is rejected on replay. Version-1 plans with only the count still run.
    altered = deepcopy(plan)
    altered_targets = altered["inputs"][0]["outputs"]
    del altered_targets[1:]
    altered_targets[0]["resize"]["xmp_conflicts"][0]["selected_value"] = literal("falsch")
    write_json(saved, altered)
    failed, = invoke(binary, "run", "--plan", saved, code=1)["outputs"]
    assert failed["status"] == "error" and not paths[0].exists()
    legacy = deepcopy(plan)
    for out in legacy["inputs"][0]["outputs"]:
        del out["resize"]["xmp_conflicts"]
    write_json(saved, legacy)
    reports = invoke(binary, "run", "--plan", saved)["outputs"]
    expected = {
        ("urn:image", "f:item"): ({"record": {name("f:value"): literal("A & B")}}, {"bag": [literal("z")] * 2}),
        ("urn:image", "f:titles"): ({"languages": {"de": literal("Grün")}},
                                   {"alternatives": [literal("Erste"), literal("Zweite")]}),
        ("urn:image", "f:label"): (literal("  North  ", lang="en", space="preserve"),
                                   literal("  North  ", datatype="urn:code")),
        ("urn:image", "t:ImageWidth"): (literal("48"), literal("50")),
        ("urn:preview", "f:label"): (literal("A"), literal("B")),
    }
    for i, (report, path) in enumerate(zip(reports, paths, strict=True)):
        planned = plan["inputs"][0]["outputs"][i]
        assert report["verified"] and report["plan"] == planned
        records = planned["resize"]["xmp_conflicts"]
        by_key = {(d["subject"], tuple(d["path"])): d for d in records}
        assert len(records) == len(by_key) == len(expected)
        with Image.open(path) as out:
            descriptions = {d.get(name("r:about")): d for d in ET.fromstring(read_xmp(out)).findall("r:Description", NS)}
            assert out.width == sizes[i]
            for (subject, field), pair in expected.items():
                d = by_key[subject, (name(field),)]
                assert (d["native"], d["tag_700"]) == pair and d["selected_value"] == pair[i]
                node = descriptions[subject].find(name(field))
                if field == "t:ImageWidth":
                    assert node.text == d["normalized_text"] == str(out.width)
                elif field == "f:label":
                    chosen = d["selected_value"]["literal"]
                    assert node.text == chosen["text"] and node.get(name("r:datatype")) == chosen.get("datatype")
                    for attr in ("lang", "space"):
                        assert node.get(f"{{{XML}}}{attr}") == chosen.get(attr)
                elif field == "f:item" and i == 0:
                    assert node.findtext(name("f:value")) == pair[i]["record"][name("f:value")]["literal"]["text"]
                else:
                    entries = list(node.iter(name("r:li")))
                    values = next(iter(pair[i].values()))
                    if isinstance(values, dict):
                        assert {e.get(f"{{{XML}}}lang"): literal(e.text) for e in entries} == values
                    else:
                        assert [literal(e.text) for e in entries] == values
    write_json(recipe, job((src.name, [target(root / "strict-types.webp", "error")])))
    error = invoke(binary, "plan", "--job", recipe, code=1)
    assert len(error["xmp_conflicts"]) == len(expected) and "xmp_orientation_conflict" not in error
    assert all(d["selected_value"] is None and d["selected_source"] is None for d in error["xmp_conflicts"])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        binary, root = Path(sys.argv[1]).resolve(), Path(temp)
        capabilities = invoke(binary, "capabilities")
        metadata = capabilities["resize"]["metadata"]
        assert capabilities["batch"]["reports_blocked_outputs"]
        assert metadata["xmp_conflict_details"]
        assert metadata["xmp_conflict"] == {"default": "error", "values": ["error", NATIVE, TAG]}
        check_outputs(binary, root)
        check_errors(binary, root)
        check_blocked_batch(binary, root)
        check_missing_and_distinct_subjects(binary, root)
        check_extended(binary, root)
        check_rgba16(binary, root)
        check_subjects_and_types(binary, root)
    print("Per-output XMP conflict values and exports verified across nine format pairs, saved plans, Extended XMP and RGBA16")
