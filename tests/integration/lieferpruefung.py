"""Verify selective delivery repair of exactly three out of 16 exported files, from folder and ZIP."""
import copy
import hashlib
import os
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image

from resize_cli import color_pattern, invoke, write_json


def fixtures(root):
    source = root / "Bilder"
    source.mkdir()
    for index, name in enumerate(("Apfel", "Birne", "Kiwi", "Traube")):
        image = color_pattern((64 + index, 56)).convert("RGBA")
        if name == "Kiwi":
            image.putpixel((13, 11), (4, 17, 81, 77))
        image.save(source / (name + ".png"))
    archive = root / "Bilder.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for path in sorted(source.iterdir()):
            z.write(path, path.name)

    def variant(name, width, transparency=None):
        output = {"folder": name, "format": "png", "label": name,
                  "resize": {"size": {"mode": "width", "width": width}, "resampling": "nearest"}}
        if transparency:
            output["when"] = {"transparency": transparency}
        return output

    recipe = {"schema_version": 1, "outputs": [variant("Klein", 12), variant("Mittel", 21),
              variant("Gross", 31), variant("Deckend", 40, "opaque"),
              variant("Alpha", 40, "transparent")]}
    new = copy.deepcopy(recipe)
    new["outputs"][-1]["resize"]["size"]["width"] = 35
    before, after = root / "original.json", root / "aktuell.json"
    write_json(before, recipe)
    write_json(after, new)
    return source, archive, before, after


def snapshot(path):
    return hashlib.sha256(path.read_bytes()).hexdigest(), path.stat().st_mtime_ns


def statuses(report):
    result = {}
    for entry in report["entries"]:
        path = Path(entry["destination"])
        assert not path.is_absolute() and path not in result, entry
        result[path] = entry["status"]
    return result


def exercise(cli, root, source, before, after):
    out = root / "Lieferung"
    manifest = out / "bildlieferung.json"
    approval = root / "freigegeben.json"

    def recipe_args(settings, destination=out):
        return ["--recipe", settings, "--input", source, "--output", destination]

    # Reject a manifest outside the export root before the first image is published.
    wrong_manifest = root / "falscher-ordner.json"
    assert invoke(cli, "run", *recipe_args(before), "--manifest", wrong_manifest, code=1)["status"] == "error"
    assert not list(out.rglob("*.png")) and not wrong_manifest.exists()
    old = invoke(cli, "run", *recipe_args(before), "--manifest", manifest)
    assert old["status"] == "completed" and Path(old["delivery_manifest"]) == manifest
    assert len(old["outputs"]) == 16 and len(old["omitted_variants"]) == 4
    published = {Path(row["plan"]["destination"]).relative_to(out) for row in old["outputs"]}
    assert len(published) == 16 and manifest.is_file()
    initial = invoke(cli, "delivery", "check", *recipe_args(before))
    assert statuses(initial) == dict.fromkeys(published, "valid")

    # The old, distinct write times make even a byte-identical rewrite measurable.
    for index, name in enumerate(sorted(published)):
        stamp = (1_040_000_000 + index) * 1_000_000_000
        os.utime(out / name, ns=(stamp, stamp))
    original = {name: snapshot(out / name) for name in published}
    old_manifest = snapshot(manifest)
    missing = Path("Klein/Apfel.png")
    damaged = Path("Mittel/Birne.png")
    stale = Path("Alpha/Kiwi.png")
    (out / missing).unlink()
    (out / damaged).write_bytes(b"beschaedigte Ausgabe")
    expected = dict.fromkeys(published, "valid")
    expected.update({missing: "missing", damaged: "damaged", stale: "outdated"})
    current = recipe_args(after)
    before_check = {name: snapshot(out / name) for name in published if name != missing}
    assert invoke(cli, "delivery", "repair", *current, code=1)["status"] == "error"
    plan = invoke(cli, "delivery", "check", *current)
    assert statuses(plan) == expected, plan
    assert snapshot(manifest) == old_manifest and not (out / missing).exists()
    assert {name: snapshot(out / name) for name in before_check} == before_check
    write_json(approval, plan)
    run = ["delivery", "repair", *current, "--approved-plan", approval]

    # Create another file at a missing target between check and repair. The old approval must expire
    # before any other file is written, even if its own diagnosis still applies.
    (out / missing).write_bytes((out / damaged).read_bytes())
    changed = {name: snapshot(out / name) for name in published}
    failure = invoke(cli, *run, code=1)
    assert failure["status"] == "error" and snapshot(manifest) == old_manifest
    assert {name: snapshot(out / name) for name in published} == changed
    (out / missing).unlink()
    write_json(approval, invoke(cli, "delivery", "check", *current))

    repaired = invoke(cli, *run)
    assert {Path(p) for p in repaired["repaired"]} == {missing, damaged, stale}, repaired
    assert len(repaired["repaired"]) == 3
    assert {Path(p) for p in repaired["written"]} == {missing, damaged, stale}
    assert repaired["reverified"] == [] and repaired["omitted"] == []
    assert all(snapshot(out / name) == original[name] for name in published - {missing, damaged, stale})
    assert snapshot(out / missing)[0] == original[missing][0]
    assert snapshot(out / damaged)[0] == original[damaged][0]
    assert snapshot(out / stale)[0] != original[stale][0]
    with Image.open(out / stale) as image:
        assert image.width == 35

    reference = root / "Unabhaengiger-Voll-Lauf"
    report = invoke(cli, "run", *recipe_args(after, reference))
    assert len(report["outputs"]) == 16 and report["status"] == "completed"
    for name in published:
        assert (out / name).read_bytes() == (reference / name).read_bytes(), name
    final = invoke(cli, "delivery", "check", *current)
    assert statuses(final) == dict.fromkeys(published, "valid")
    write_json(approval, final)
    stable = {name: snapshot(out / name) for name in published}
    assert invoke(cli, *run)["repaired"] == []
    assert {name: snapshot(out / name) for name in published} == stable
    print(f"{source.name}: 16 Ausgaben, 1 fehlt, 1 beschädigt, 1 veraltet; "
          "3 repariert, 13 Hashes und Änderungszeiten erhalten. "
          "16 bytegleich zum frischen Export, zweiter Reparaturlauf 0 Dateien.")


def main():
    cli = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="lieferpruefung-") as tmp:
        root = Path(tmp).resolve()
        folder, archive, before, after = fixtures(root)
        originals = {path: snapshot(path) for path in [*folder.iterdir(), archive]}
        for label, source in [("Ordner", folder), ("ZIP", archive)]:
            work = root / label
            work.mkdir()
            exercise(cli, work, source, before, after)
        assert all(snapshot(path) == old for path, old in originals.items())


if __name__ == "__main__":
    main()
