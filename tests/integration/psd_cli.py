"""Verify layered PSD imports via the local CLI, recipe and MCP entry points."""
import argparse
import hashlib
import json
import struct
import tempfile
import time
import zipfile
from pathlib import Path

from PIL import Image, ImageChops

from mcp_client import McpClient
from png_cli import invoke
from psd_fixture import write_fixture
from variant_conditions import delivery, source_key


def verify_webp(path, expected, *, lossless=True):
    with Image.open(path) as output:
        assert output.format == "WEBP" and output.size == expected.size
        assert output.info.get("icc_profile") == expected.info["icc_profile"]
        actual = output.convert("RGBA")
    assert actual.getchannel("A").tobytes() == expected.getchannel("A").tobytes()
    if lossless:
        for color in ("black", "white"):
            backdrop = Image.new("RGBA", expected.size, color)
            assert Image.alpha_composite(backdrop, actual).tobytes() == Image.alpha_composite(backdrop, expected).tobytes()


def check_cli(cli, root, source):
    dest = root / "export"
    manifest = root / "plan.json"
    assert invoke(cli, "capabilities")["resize"]["psd"]["output_formats"] == ["webp"]
    for compressed, transparent in ((False, True), (True, True), (True, False)):
        src = source / f"motif-{compressed}-{transparent}.PSD"
        expected = write_fixture(src, compressed=compressed, transparent=transparent)
        original = src.read_bytes()
        out = dest / (src.stem + ".webp")
        plan = invoke(cli, "plan", src, out)
        assert not out.exists() and plan["input_bytes"] == len(original)
        manifest.write_text(json.dumps(plan), encoding="utf-8")
        report = invoke(cli, "run", "--plan", manifest)
        assert report["verified"] and report["output_bytes"] == out.stat().st_size
        verify_webp(out, expected)
        before = out.read_bytes()
        assert invoke(cli, "run", "--plan", manifest)["status"] == "skipped"
        assert out.read_bytes() == before and src.read_bytes() == original
    lossy = dest / "quality.webp"
    invoke(cli, "run", src, lossy, "--webp-lossy", "72")
    verify_webp(lossy, expected, lossless=False)
    assert b"VP8 " in lossy.read_bytes()

    recipe = root / "recipe.json"
    recipe.write_text(json.dumps({"schema_version": 1, "outputs": [{
        "format": "webp", "resize": {"size": {"mode": "width", "width": 20}}
    }]}), encoding="utf-8")
    batch = invoke(cli, "run", "--recipe", recipe, "--input", source, "--output", root / "small")
    assert batch["status"] == "completed" and len(batch["outputs"]) == 3
    for row in batch["outputs"]:
        assert row["verified"]
        with Image.open(row["plan"]["destination"]) as image:
            assert image.format == "WEBP" and image.size == (20, 14)

    # Omitted target format resolves per source. Only an explicit copy keeps PSD bytes.
    archive = root / "selected.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as zipped:
        zipped.write(src, "Layers/Motiv.PSD")
    recipe.write_text(json.dumps({"schema_version": 1, "outputs": [
        {}, {"folder": "Master", "copy_original": True},
        {"folder": "Klein", "format": "webp", "quality": 75, "min_quality": 75, "max_bytes": 10000}
    ]}), encoding="utf-8")
    bundle = root / "bundle"
    report = invoke(cli, "run", "--recipe", recipe, "--input", archive, "--output", bundle)
    assert report["status"] == "completed" and all(row["verified"] for row in report["outputs"])
    verify_webp(bundle / "Layers/Motiv.webp", expected)
    copy, = [row for row in report["outputs"] if row["plan"]["operation"] == "copy_original"]
    archived = Path(copy["plan"]["destination"])
    assert archived.relative_to(bundle).as_posix().lower() == "master/layers/motiv.psd"
    assert archived.read_bytes() == original
    assert (bundle / "Klein/Layers/Motiv.webp").stat().st_size <= 10000

    blocked = root / "blocked"
    invalid = root / "invalid.psd"
    write_fixture(invalid, real_composite=False)

    def reject(message):
        error = invoke(cli, "plan", invalid, blocked / "never.webp", success=False)
        assert message.lower() in error["message"].lower(), error

    reject("Kompatibil")
    raw = bytearray(original)
    for offset, value, message in ((4, 2, "PSB"), (22, 16, "8 Bit"), (24, 4, "RGB")):
        modified = raw.copy()
        struct.pack_into(">H", modified, offset, value)
        invalid.write_bytes(modified)
        reject(message)
    invalid.write_bytes(raw[:-6])
    invoke(cli, "plan", invalid, blocked / "never.webp", success=False)
    invoke(cli, "run", src, blocked / "never.png", success=False)
    assert not blocked.exists()


def check_conditional_variants(cli, root):
    folder = root / "PSD-Varianten"
    folder.mkdir()
    originals = {}
    for name, transparent in (("Logo.psd", True), ("Plakat.psd", False)):
        write_fixture(folder / name, transparent=transparent)
        originals[name] = (folder / name).read_bytes()
    archive = root / "PSD-Varianten.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zipped:
        for name, data in originals.items():
            zipped.writestr(name, data)

    size = {"source_formats": ["psd"], "min_width": 40, "min_height": 28}
    recipe = root / "PSD-Bedingungen.json"
    recipe.write_text(json.dumps({"schema_version": 1, "outputs": [
        {"folder": "Logo", "format": "webp", "resize": {"size": {"mode": "width", "width": 20}},
         "when": {**size, "transparency": "transparent"}},
        {"folder": "Plakat", "format": "webp", "resize": {"size": {"mode": "width", "width": 10}},
         "when": {**size, "transparency": "opaque"}},
        {"folder": "Archiv", "copy_original": True, "when": size},
        {"folder": "Gross", "format": "webp", "when": {"min_width": 41, "min_height": 29}},
    ]}), encoding="utf-8")
    expected_files = {Path("Logo/Logo.webp"), Path("Plakat/Plakat.webp"),
                      Path("Archiv/Logo.psd"), Path("Archiv/Plakat.psd")}
    results = []
    for source, tag in ((folder, "Ordner"), (archive, "ZIP")):
        dest = root / tag
        plan = invoke(cli, "plan", "--recipe", recipe, "--input", source, "--output", dest)
        assert not dest.exists()
        planned = [Path(row["destination"]).relative_to(dest)
                   for group in plan["inputs"] for row in group["outputs"]]
        assert len(planned) == 4 and set(planned) == expected_files
        omitted = {(source_key(row, source), row["variant_index"]): row["reasons"]
                   for row in plan["omitted_variants"]}
        assert len(plan["omitted_variants"]) == 4
        assert set(omitted) == {("Logo.psd", 1), ("Plakat.psd", 0), ("Logo.psd", 3), ("Plakat.psd", 3)}
        for name in originals:
            assert all(str(n) in " ".join(omitted[name, 3]) for n in (40, 41, 28, 29))
        saved = root / f"PSD-Plan-{tag}.json"
        saved.write_text(json.dumps(plan), encoding="utf-8")
        report = invoke(cli, "run", "--plan", saved)
        assert report["omitted_variants"] == plan["omitted_variants"]
        results.append(delivery(report, dest))
        assert set(results[-1]) == expected_files
        for name, data in originals.items():
            assert (dest / "Archiv" / name).read_bytes() == data
        for name, dimensions, transparent in (("Logo", (20, 14), True), ("Plakat", (10, 7), False)):
            with Image.open(dest / name / f"{name}.webp") as image:
                assert image.format == "WEBP" and image.size == dimensions
                assert (image.convert("RGBA").getchannel("A").getextrema()[0] < 255) == transparent
    assert results[0] == results[1]


def check_mcp(server, root):
    source, output = root / "source", root / "mcp"
    output.mkdir()
    src = source / "Auswahl.psd"
    expected = write_fixture(src)
    with McpClient([server, "--source-root", source, "--output-root", output]) as client:
        info, = client.call("check_images", {"files": [src.name]})["images"]
        assert (info["format"], info["width"], info["height"]) == ("psd", *expected.size)
        plan = client.call("plan_job", {"recipe": {"schema_version": 1, "outputs": [{"format": "webp"}]},
                                        "files": [src.name], "output": "web"})
        job_id = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
        deadline = time.monotonic() + 30
        while True:
            state = client.call("get_job_status", {"job_id": job_id})
            if state["status"] not in ("running", "cancelling"):
                break
            assert time.monotonic() < deadline, state
            time.sleep(0.05)
        assert state["status"] == "completed", state
        row, = client.call("get_report", {"job_id": job_id})["report"]["outputs"]
        assert row["verified"]
    verify_webp(output / "web" / "Auswahl.webp", expected)


# Photoshop-authored files from a pinned psd-tools revision, see tests/fixtures/README.md.
PHOTOSHOP_FILES = {
    "adjustment_clipping.psd": "7dc81242cc78a22cf11a9b587e335299235de37e29b869a7bbb37c6ad7bf29d8",
    "knockout-deep-nobg.psd": "fe1de1727f836bcaf86fd76845aae29e66a268abf4977b80571e30413a57deeb",
    "background-red-opacity-80.psd": "391f4c009b9bd4cc5fdffb3799c3476f7d690874e6ca458463ab7fe3b5739aee",
}


def check_photoshop_files(cli, samples, root):
    for name, digest in PHOTOSHOP_FILES.items():
        src = samples / name
        assert hashlib.sha256(src.read_bytes()).hexdigest() == digest
        with Image.open(src) as original:
            # Pillow exposes the stored, white-matted composite and its alpha channel.
            merged = original.convert("RGBA")
            icc = original.info.get("icc_profile")
        out = root / (src.stem + ".webp")
        assert invoke(cli, "run", src, out)["verified"]
        with Image.open(out) as image:
            assert image.format == "WEBP" and image.info.get("icc_profile") == icc
            actual = image.convert("RGBA")
        assert merged.size == actual.size and merged.getchannel("A").tobytes() == actual.getchannel("A").tobytes()
        white = Image.new("RGBA", actual.size, "white")
        displayed = Image.alpha_composite(white, actual).convert("RGB")
        difference = ImageChops.difference(displayed, merged.convert("RGB"))
        assert max(hi for lo, hi in difference.getextrema()) <= 1, (name, difference.getextrema())
        if name == "knockout-deep-nobg.psd":
            assert actual.getcolors() == [(32 * 32, (0, 0, 255, 128))]
        if name == "adjustment_clipping.psd":
            reference = samples / "adjustment_clipping.png"
            assert hashlib.sha256(reference.read_bytes()).hexdigest() == "23148fddfbace93de337e368ce3eebdef4bf97afbb9be029d9dd4fbd5d2b3253"
            with Image.open(reference) as png:
                assert png.size == actual.size and png.convert("RGBA").tobytes() == actual.tobytes()
        print(f"{name}: {merged.width} × {merged.height}, alpha, visible RGB and ICC checked")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--mcp", type=Path)
    parser.add_argument("--photoshop-samples", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        source = root / "source"
        source.mkdir()
        check_cli(args.cli.resolve(), root, source)
        check_conditional_variants(args.cli.resolve(), root)
        if args.mcp:
            check_mcp(args.mcp.resolve(), root)
        if args.photoshop_samples:
            check_photoshop_files(args.cli.resolve(), args.photoshop_samples, root)
    print("PSD export checks passed.")
