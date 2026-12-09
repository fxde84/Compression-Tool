"""Check shared bounds and native RGBA samples independently for folder, ZIP and MCP."""
import copy
import hashlib
import sys
import tempfile
import zipfile
from pathlib import Path

import png
from PIL import Image

from mcp_client import McpClient
from mcp_jobs import finished
from resize_cli import invoke, write_json

WIDTH, HEIGHT = 16, 12
FULL = (0, 2, 13, 9)
SUBSET = (0, 2, 6, 4)
RECIPE = {
    "schema_version": 1,
    "series_crop": {"padding": 2},
    "outputs": [
        {"folder": "Rahmen", "format": "png"},
        {"folder": "Doppelt", "format": "png", "resize": {
            "size": {"mode": "percent", "percent": 200}, "allow_upscale": True, "resampling": "nearest"}},
        {"folder": "Master", "copy_original": True},
    ],
}


def write_fixture(path, depth, hidden, details):
    with path.open("wb") as stream:
        png.Writer(WIDTH, HEIGHT, greyscale=False, alpha=True, bitdepth=depth).write(stream, (
            [v for x in range(WIDTH) for v in details.get((x, y), hidden)] for y in range(HEIGHT)))


def fixtures(folder):
    folder.mkdir()
    write_fixture(folder / "Schatten.png", 16, (0x1234, 0x2345, 0x3456, 0),
                  {(0, 2): (231, 402, 0x23ab, 1), (5, 5): (0xabcd, 711, 301, 65535)})
    write_fixture(folder / "Detail.png", 8, (17, 91, 73, 0),
                  {(4, 6): (100, 33, 82, 255), (12, 10): (91, 25, 30, 101)})
    write_fixture(folder / "Leer.png", 8, (11, 99, 22, 0), {})
    # The opaque unused palette entry must not extend the frame.
    indexed = Image.new("P", (WIDTH, HEIGHT))
    indexed.putpalette([51, 41, 31, 255, 255, 255, 98, 21, 33])
    indexed.info["transparency"] = bytes([0, 255, 1])
    indexed.putpixel((8, 7), 2)
    indexed.save(folder / "Palette.png", bits=2)


def read_rgba(path):
    w, h, samples, info = png.Reader(bytes=path.read_bytes()).asRGBA()
    data = [[tuple(row[x:x+4]) for x in range(0, 4*w, 4)] for row in samples]
    assert len(data) == h
    return data, info["bitdepth"]


def reference(src, rect, padding, scale):
    x, y, w, h = rect
    original, depth = read_rgba(src)
    width = w + 2 * padding
    blank = [(0, 0, 0, 0)] * width
    canvas = [blank] * padding + [
        [(0, 0, 0, 0)] * padding + row[x:x+w] + [(0, 0, 0, 0)] * padding
        for row in original[y:y+h]] + [blank] * padding
    enlarged = [[px for px in row for _ in range(scale)] for row in canvas for _ in range(scale)]
    return enlarged, depth


def check_plan(plan, rect, padding, names):
    x, y, width, height = rect
    assert len(plan["inputs"]) == len(names)
    seen = set()
    for group in plan["inputs"]:
        assert len(group["outputs"]) == 3
        for row in group["outputs"]:
            name = Path(row.get("archive_member") or row["source"]).name
            seen.add(name)
            folder = Path(row["destination"]).parent.name
            if folder == "Master":
                assert row["operation"] == "copy_original" and not row.get("resize")
                continue
            resize = row["resize"]
            frame = resize["series_crop"]
            assert (frame["x"], frame["y"], frame["width"], frame["height"], frame["padding"]) == (
                x, y, width, height, padding), frame
            assert frame["empty"] is (name == "Leer.png")
            factor = 2 if folder == "Doppelt" else 1
            assert (resize["output_width"], resize["output_height"]) == (
                (width + 2*padding)*factor, (height + 2*padding)*factor)
    assert seen == set(names)


def verify_files(target, source, names, rect=FULL, padding=2):
    hashes = {}
    for name in names:
        for folder in ("Rahmen", "Doppelt", "Master"):
            relative = Path(folder, name)
            dst = target / relative
            if folder == "Master":
                assert dst.read_bytes() == (source / name).read_bytes()
            else:
                assert read_rgba(dst) == reference(source / name, rect, padding, 2 if folder == "Doppelt" else 1), dst
            hashes[relative] = hashlib.sha256(dst.read_bytes()).digest()
    return hashes


def invalid(cli, recipe, root, source, *extra):
    target = root / "ungueltig"
    result = invoke(cli, "run", "--recipe", recipe, "--input", source, "--output", target, *extra, code=1)
    assert result["status"] == "error" and not target.exists(), result
    return result


def check_oriented_icons(cli, root):
    source = root / "Ausrichtung"
    source.mkdir()
    raw = Image.new("RGBA", (5, 7), (0, 0, 0, 0))
    raw.putpixel((1, 4), (17, 81, 210, 1))
    exif = Image.Exif()
    exif[274] = 6
    rotated = source / "Gedreht.png"
    raw.save(rotated, exif=exif)
    opaque = source / "Deckend.png"
    solid = Image.new("RGB", (7, 5), (109, 88, 14))
    solid.save(opaque)
    recipe = root / "ausrichtung.json"
    write_json(recipe, {"schema_version": 1, "series_crop": {"padding": 1}, "outputs": [{}]})
    dest = root / "Ausgerichtet"
    report = invoke(cli, "run", "--recipe", recipe, "--file", rotated, "--file", opaque, "--output", dest)
    assert report["status"] == "completed" and len(report["outputs"]) == 2
    for name, image in ((rotated, raw.transpose(Image.Transpose.ROTATE_270)), (opaque, solid)):
        expected = Image.new("RGBA", (9, 7))
        expected.paste(image.convert("RGBA"), (1, 1))
        with Image.open(dest / name.name) as actual:
            assert actual.size == expected.size and actual.convert("RGBA").tobytes() == expected.tobytes()

    # Schema-v1 saved plans can express Resize positionally (settings, width, height).
    standard = {"schema_version": 1, "outputs": [{"format": "png", "resize": {
        "size": {"mode": "percent", "percent": 100}, "resampling": "nearest"}}]}
    write_json(recipe, standard)
    legacy_dir = root / "Altplan"
    legacy = invoke(cli, "plan", "--recipe", recipe, "--file", opaque, "--output", legacy_dir)
    target = legacy["inputs"][0]["outputs"][0]
    resize = target["resize"]
    target["resize"] = [resize["settings"], resize["output_width"], resize["output_height"]]
    saved = root / "alter-plan.json"
    write_json(saved, legacy)
    assert invoke(cli, "run", "--plan", saved)["status"] == "completed"
    with Image.open(legacy_dir / opaque.name) as actual:
        assert actual.size == solid.size and actual.convert("RGB").tobytes() == solid.tobytes()

    write_json(recipe, {"schema_version": 1, "series_crop": {"padding": 1}, "outputs": [{}]})
    moving = source / "Animation.png"
    raw.save(moving, save_all=True, append_images=[Image.new("RGBA", raw.size, "blue")], duration=100)
    invalid(cli, recipe, root, source, "--include-source", moving.name)


def exercise(cli, server, root):
    source, archive = root / "Serie", root / "Serie.zip"
    fixtures(source)
    names = sorted(p.name for p in source.iterdir())
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for name in reversed(names):
            z.write(source / name, name)
    originals = [source / name for name in names] + [archive]
    original_bytes = [p.read_bytes() for p in originals]
    recipe = root / "rezept.json"
    write_json(recipe, RECIPE)
    mcp_root = root / "MCP"
    mcp_root.mkdir()
    common = None
    with McpClient([server, "--source-root", root, "--output-root", mcp_root]) as client:
        caps = client.call("get_capabilities", {})
        assert "series_crop" in caps["core"]["recipe"]
        for container in (source, archive):
            label = "ZIP" if container == archive else "Ordner"
            dest = root / label
            args = ["--recipe", recipe, "--input", container, "--output", dest]
            plan = invoke(cli, "plan", *args)
            check_plan(plan, FULL, 2, names)
            assert not dest.exists()
            saved = root / "freigegeben.json"
            write_json(saved, plan)
            assert invoke(cli, "run", "--plan", saved)["status"] == "completed"
            hashes = verify_files(dest, source, names)
            assert common is None or common == hashes
            common = hashes
            checked = client.call("plan_job", {"recipe": RECIPE, "input": container.name, "output": label})
            check_plan(checked["plan"], FULL, 2, names)
            job = client.call("run_job", {"plan_id": checked["plan_id"]})
            assert finished(client, job["job_id"])["status"] == "completed"
            assert verify_files(mcp_root / label, source, names) == hashes

            # Omitting the displaced motif changes the shared coordinate system.
            subset = ["Schatten.png", "Leer.png"]
            subset_target = root / ("Auswahl-" + label)
            args = ["--recipe", recipe, "--input", container, "--output", subset_target,
                    "--include-source", subset[0], "--include-source", subset[1]]
            check_plan(invoke(cli, "plan", *args), SUBSET, 2, subset)
            assert invoke(cli, "run", *args)["status"] == "completed"
            verify_files(subset_target, source, subset, SUBSET)
            invalid(cli, recipe, root, container, "--include-source", "Leer.png")

    # Manifest verification recognizes the changed recipe only for derived images.
    delivery = root / "Lieferung"
    args = ["--recipe", recipe, "--input", source, "--output", delivery]
    assert invoke(cli, "run", *args, "--manifest", delivery/"bildlieferung.json")["status"] == "completed"
    no_padding = copy.deepcopy(RECIPE)
    no_padding["series_crop"]["padding"] = 0
    write_json(recipe, no_padding)
    review = invoke(cli, "delivery", "check", *args)
    assert len(review["entries"]) == len(names) * 3
    for row in review["entries"]:
        assert row["status"] == ("valid" if Path(row["destination"]).parent.name == "Master" else "outdated")
    approval = root / "reparaturplan.json"
    write_json(approval, review)
    result = invoke(cli, "delivery", "repair", *args, "--approved-plan", approval)
    assert len(result["written"]) == len(names)*2
    verify_files(delivery, source, names, FULL, 0)

    assert original_bytes == [p.read_bytes() for p in originals]
    bad = root / "Andere"
    fixtures(bad)
    Image.new("RGBA", (18, 12)).save(bad / "Abweichend.png")
    invalid(cli, recipe, root, bad)
    huge = copy.deepcopy(RECIPE)
    huge["series_crop"]["padding"] = 32767
    write_json(recipe, huge)
    invalid(cli, recipe, root, source)
    check_oriented_icons(cli, root)
    print("Ordner und ZIP: 4 Master, je 8 Zuschnitte und 4 bytegleiche Originalkopien. "
          "Alle RGBA-Samples einschließlich Alpha 1/65535 geprüft. Auswahl, Nullrand, "
          "Reparatur und ungültige Gruppen geprüft.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="serienzuschnitt-") as directory:
        exercise(*(Path(arg).resolve() for arg in sys.argv[1:]), Path(directory).resolve())
