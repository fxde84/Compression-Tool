"""Check recipe output roots and per-output byte comparisons through the CLI."""
import math
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image

from png_cli import write_savings_example
from resize_cli import invoke, job, write_json


PHOTO = Path(__file__).resolve().parents[1] / "fixtures/avif-astronaut.png"


def check_change(change, before, after):
    assert change["delta_bytes"] == after - before, change
    if before:
        assert math.isclose(change["delta_percent"], 100 * (after - before) / before, abs_tol=1e-10), change
    else:
        assert change["delta_percent"] is None, change


def check_report_sizes(report, input_total, sizes):
    for row, (before, after) in zip(report["outputs"], sizes, strict=True):
        assert row["plan"]["input_bytes"] == before
        if after is None:
            assert row.get("size_change") is None, row
        else:
            assert row["output_bytes"] == after and row["verified"], row
            check_change(row["size_change"], before, after)
    total = report["size_totals"]
    output_total = sum(after for _, after in sizes if after is not None)
    assert (total["input_bytes"], total["output_bytes"]) == (input_total, output_total), total
    check_change(total, input_total, output_total)


def check_folders(binary, root):
    album = root / "Fotos"
    settings = root / "ordner.json"
    names = [Path(day, "DSC.png") for day in ("Tag 1", "Tag 2")]
    originals = {}
    with Image.open(PHOTO) as photo:
        for i, name in enumerate(names):
            source = album / name
            source.parent.mkdir(parents=True)
            photo.crop((i * 16, 0, i * 16 + 32, 24)).save(source)
            originals[name] = source.read_bytes()

    variant = {"folder": "Vorschau", "resize": {"size": {"mode": "width", "width": 16},
                                                "resampling": "nearest"}}
    write_json(settings, {"schema_version": 1, "outputs": [variant]})
    args = ["--recipe", settings, "--input", album]
    assert "--output" in invoke(binary, "plan", *args, code=1)["message"]
    recipe = {"schema_version": 1, "use_input_folder": True, "outputs": [variant]}
    write_json(settings, recipe)
    for base in (root / "Separat", album):
        options = [] if base == album else ["--output", base]
        plan = invoke(binary, "plan", *args, *options)
        dests = [Path(group["outputs"][0]["destination"]) for group in plan["inputs"]]
        assert dests == [base / "Vorschau" / name for name in names], (base, dests)
        assert all(not path.exists() for path in dests)
        saved = root / "plan.json"
        write_json(saved, plan)
        report = invoke(binary, "run", "--plan", saved)
        assert report["status"] == "completed"
        check_report_sizes(report, sum(map(len, originals.values())),
                           [(len(originals[name]), path.stat().st_size) for path, name in zip(dests, names)])
        for row, path, name in zip(report["outputs"], dests, names, strict=True):
            assert row["verified"] and Path(row["plan"]["destination"]) == path
            with Image.open(album / name) as source, Image.open(path) as actual:
                expected = source.convert("RGB").resize((16, 12), Image.Resampling.NEAREST)
                assert actual.size == expected.size
                assert actual.convert("RGB").tobytes() == expected.tobytes()

    write_json(settings, {**recipe, "preserve_folders": False})
    error = invoke(binary, "plan", *args, code=1)["message"]
    assert all(str(album / name) in error for name in names)
    assert not (album / "Vorschau/DSC.png").exists()
    write_json(settings, {**recipe, "outputs": [{}]})
    error = invoke(binary, "run", *args, code=1)["message"]
    assert "Quelle" in error or "identisch" in error
    assert all((album / name).read_bytes() == data for name, data in originals.items())


def check_sizes(binary, root):
    album = root / "Original"
    album.mkdir()
    original = album / "Foto.png"
    with Image.open(PHOTO) as photo:
        photo.crop((48, 64, 80, 88)).save(root / "ausschnitt.png", compress_level=0)
    invoke(binary, "run", root / "ausschnitt.png", original)
    data = original.read_bytes()
    large = {"resize": {"size": {"mode": "width", "width": 160}, "allow_upscale": True}}
    settings = root / "groessen.json"
    write_json(settings, {"schema_version": 1, "use_input_folder": True, "skip_if_larger": True,
                          "outputs": [
                              {"folder": "Klein", "resize": {"size": {"mode": "width", "width": 4}}},
                              {"folder": "Gleich"}, {"folder": "Gross", **large},
                              {"folder": "Vergleich", **large, "skip_if_larger": False}]})
    archive = root / "ZIP" / "Original.zip"
    archive.parent.mkdir()
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr("Original/Foto.png", data)
        z.comment = b"x" * 60000
    archive_bytes = archive.read_bytes()
    for source, base in ((album, album), (archive, archive.parent)):
        args = ["--recipe", settings, "--input", source]
        plan = invoke(binary, "plan", *args)
        outputs, = [group["outputs"] for group in plan["inputs"]]
        assert [p.get("skip_if_larger", False) for p in outputs] == [True, True, True, False]
        assert all(p["input_bytes"] == len(data) for p in outputs)
        dests = [base / folder / "Foto.png" for folder in ("Klein", "Gleich", "Gross", "Vergleich")]
        assert [Path(p["destination"]) for p in outputs] == dests
        assert all(not p.parent.exists() for p in dests)
        saved = root / "groessen-plan.json"
        write_json(saved, plan)
        report = invoke(binary, "run", "--plan", saved) if source == album else invoke(binary, "run", *args)
        assert report["status"] == "completed"
        small, equal, skipped, large_output = report["outputs"]
        assert small["verified"] and small["output_bytes"] == dests[0].stat().st_size < len(data)
        with Image.open(dests[0]) as image:
            assert image.size == (4, 3)
        assert equal["verified"] and equal["output_bytes"] == len(data) and dests[1].read_bytes() == data
        assert skipped["status"] == "skipped" and skipped["reason"] == "larger_than_original"
        assert not dests[2].parent.exists()
        count = dests[3].stat().st_size
        assert len(data) < count < len(archive_bytes)
        assert large_output["verified"] and large_output["output_bytes"] == skipped["output_bytes"] == count
        check_report_sizes(report, len(data), [(len(data), size) for size in
                                                (dests[0].stat().st_size, len(data), None, count)])
        with Image.open(dests[3]) as image:
            assert image.size == (160, 120)
        repeated = invoke(binary, "run", "--plan", saved)
        assert [row["reason"] for row in repeated["outputs"]] == [
            "destination_exists", "destination_exists", "larger_than_original", "destination_exists"]
        check_report_sizes(repeated, 0, [(len(data), None)] * len(dests))
    assert original.read_bytes() == data and archive.read_bytes() == archive_bytes


def check_restored_jpeg(binary, root):
    photo = root / "Foto.jpg"
    archive = photo.with_suffix(".jxl")
    with Image.open(PHOTO) as source:
        source.convert("RGB").crop((48, 64, 80, 88)).save(photo, comment=b"x" * 16000)
    invoke(binary, "run", photo, archive)
    assert archive.stat().st_size < photo.stat().st_size
    destination = root / "Restauriert" / photo.name
    settings = root / "archivauftrag.json"
    write_json(settings, job((str(archive), [{"destination": str(destination), "skip_if_larger": True}])))
    plan = invoke(binary, "plan", "--job", settings)["inputs"][0]["outputs"][0]
    saved = root / "einzelplan.json"
    write_json(saved, plan)
    result = invoke(binary, "run", "--plan", saved)
    assert result["status"] == "skipped" and result["reason"] == "larger_than_original"
    assert result["output_bytes"] == photo.stat().st_size and not destination.parent.exists()


def check_exact_size_examples(binary, root):
    for optimized, copies in ((750, 1), (600, 2)):
        base = root / str(optimized)
        base.mkdir()
        source = base / "Original.png"
        write_savings_example(source, optimized)
        assert source.stat().st_size == 1000
        destinations = [base / f"Variante-{i}.png" for i in range(copies)]
        settings = base / "Auftrag.json"
        write_json(settings, job((str(source), [{"destination": str(p)} for p in destinations])))
        result = invoke(binary, "run", "--job", settings)
        assert result["status"] == "completed" and len(result["outputs"]) == copies
        sizes = [(source.stat().st_size, path.stat().st_size) for path in destinations]
        assert sizes == [(1000, optimized)] * copies
        check_report_sizes(result, 1000, sizes)
        for path in destinations:
            with Image.open(path) as output:
                assert output.getpixel((0, 0)) == (72, 48, 90)
        totals = result["size_totals"]
        assert (totals["delta_bytes"], totals["delta_percent"]) == (
            (-250, -25) if copies == 1 else (200, 20))


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_folders(binary, root)
        check_sizes(binary, root)
        check_exact_size_examples(binary, root)
        check_restored_jpeg(binary, root)
    print("Folder and ZIP destinations, source protection and smaller/equal/larger outputs verified.")
