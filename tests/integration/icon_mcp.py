"""Verify the optional Icon Katalog workflow using synthetic masters and a temporary catalog."""
import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

from mcp_client import McpClient
from resize_cli import invoke


EXAMPLES = Path(__file__).resolve().parents[2] / "examples"
SIZES = (512, 256, 128, 64)
COLORS = {"lavendel": (167, 107, 227), "tuerkis": (40, 188, 165)}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inventory(root):
    return {f.relative_to(root).as_posix(): digest(f) for f in root.rglob("*.png")}


def check_images(client, root, paths, which):
    request = {"files": sorted(paths)}
    if which == "output":
        request["root"] = which
    result = client.call("check_images", request)
    assert result["root"] == which and len(result["images"]) == len(paths)
    hashes = {}
    for row in result["images"]:
        relative = Path(row["path"]).as_posix()
        path = root / relative
        assert row["sha256"] == digest(path) and row["bytes"] == path.stat().st_size
        with Image.open(path) as image:
            assert row["format"].lower() == "png" and row["color_type"].lower() == "rgba" and row["bit_depth"] == 8
            assert (row["width"], row["height"]) == image.size
            samples = image.tobytes()
        # 8-bit samples map to 16-bit by multiplication by 257, i.e. HH = LL.
        expanded = bytearray(len(samples) * 2)
        expanded[0::2] = expanded[1::2] = samples
        assert row["rgba16_sha256"] == hashlib.sha256(expanded).hexdigest()
        hashes[relative] = row["rgba16_sha256"]
    assert set(hashes) == set(paths)
    return hashes


def masters(root):
    identities = {}
    for motif, group in [("mikrofon", "audio-mixer"), ("aufnahme", "obs")]:
        mask = Image.new("L", (1024, 1024))
        draw = ImageDraw.Draw(mask)
        if motif == "mikrofon":
            draw.rounded_rectangle((232, 104, 792, 920), radius=212, fill=255)
        else:
            draw.ellipse((118, 118, 906, 906), outline=255, width=38)
        alpha = mask.resize((512, 512), Image.Resampling.LANCZOS)
        hidden = alpha.point(lambda value: 255 if value == 0 else 0)
        for color_id, rgb in COLORS.items():
            variant = color_id if motif == "mikrofon" else "solo-" + color_id
            relative = Path(group) / f"{motif}__{variant}.png"
            path = root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            image = Image.new("RGBA", (512, 512), (*rgb, 255))
            image.putalpha(alpha)
            image.paste((211, 38, 101, 0), (0, 0, 512, 512), hidden)
            image.save(path, compress_level=1)
            identities[motif, variant] = relative
    return identities


def relative_path(value, root):
    # Windows canonical paths from Rust can use the extended-length prefix.
    path = str(value)
    if sys.platform == "win32" and path.startswith("\\\\?\\"):
        path = "\\\\" + path[8:] if path.startswith("\\\\?\\UNC\\") else path[4:]
    return Path(path).relative_to(root).as_posix()


def normalized(value, source_root, output_root):
    if isinstance(value, list):
        return [normalized(item, source_root, output_root) for item in value]
    if not isinstance(value, dict):
        return value
    result = {}
    for key, item in value.items():
        # Memory available at the time of each call and actual task overlap
        # can differ between the persistent server and a fresh CLI process.
        if key in ("available_memory_bytes", "ram_budget_bytes", "peak_active_inputs", "peak_reserved_bytes"):
            continue
        if key == "source":
            result[key] = relative_path(item, source_root)
        elif key in ("output_root", "destination"):
            result[key] = relative_path(item, output_root)
        else:
            result[key] = normalized(item, source_root, output_root)
    return result


def execute(client, cli, source_root, mcp_root, cli_root, source_options, target, recipe_name):
    settings = EXAMPLES / recipe_name
    arguments = {"recipe": json.loads(settings.read_text(encoding="utf-8")), "output": target.as_posix(), **source_options}
    cli_source = (["--input", source_root / source_options["input"]] if "input" in source_options else
                  [arg for path in source_options["files"] for arg in ("--file", source_root / path)])
    cli_args = ["--recipe", settings, *cli_source, "--output", cli_root / target]
    planned = client.call("plan_job", arguments)
    cli_plan = invoke(cli, "plan", *cli_args)
    assert normalized(planned["plan"], source_root, mcp_root) == normalized(cli_plan, source_root, cli_root)
    assert not list((mcp_root / target).rglob("*.png"))
    job = client.call("run_job", {"plan_id": planned["plan_id"]})
    until = time.monotonic() + 300
    while True:
        status = client.call("get_job_status", {"job_id": job["job_id"]})
        if status["status"] not in ("running", "cancelling"):
            break
        if time.monotonic() >= until:
            raise TimeoutError(f"Icon export did not finish: {status}")
        time.sleep(0.1)
    assert status["status"] == "completed", status
    report = client.call("get_report", {"job_id": job["job_id"]})["report"]
    cli_report = invoke(cli, "run", *cli_args)
    assert normalized(report, source_root, mcp_root) == normalized(cli_report, source_root, cli_root)
    assert status["completed_outputs"] == status["total_outputs"] == len(report["outputs"])
    assert all(row["verified"] for row in report["outputs"]) and report["status"] == "completed"
    assert inventory(mcp_root / target) == inventory(cli_root / target)
    return report


def check_pixels(master, target, size, motif, variant):
    with Image.open(master) as source, Image.open(target) as output:
        assert output.format == "PNG" and output.mode == "RGBA" and output.size == (size, size)
        if size == 512:
            assert source.tobytes() == output.tobytes()  # Includes RGB at alpha zero.
        alpha = source.getchannel("A").resize((size, size), Image.Resampling.BILINEAR)
        expected = Image.new("RGBA", (size, size), (*COLORS[variant.removeprefix("solo-")], 255))
        expected.putalpha(alpha)
        # Compare actual composites independently on light and dark backgrounds, including edges.
        for level in (18, 245):
            background = Image.new("RGBA", (size, size), (level, level, level, 255))
            wanted = Image.alpha_composite(background, expected).convert("RGB")
            actual = Image.alpha_composite(background, output).convert("RGB")
            assert max(high for _, high in ImageChops.difference(actual, wanted).getextrema()) <= 3, target
        visible = output.getchannel("A")
        counts = visible.histogram()
        assert counts[0] and counts[255] and sum(counts[1:255]), target
        assert visible.getpixel((size // 2, size // 2)) == (255 if motif == "mikrofon" else 0)


def check_delivery(report, delivery, source_root, identities, wanted):
    expected = {(Path(f"PNG-{size}") / identities[motif, variant]).as_posix(): (motif, variant, size)
                for motif, variant, size in wanted}
    assert set(inventory(delivery)) == set(expected)
    assert len(report["outputs"]) == len(expected)
    for row in report["outputs"]:
        plan = row["plan"]
        relative = relative_path(plan["destination"], delivery)
        motif, variant, size = expected.pop(relative)
        master = source_root / "master" / identities[motif, variant]
        assert relative_path(plan["source"], source_root) == master.relative_to(source_root).as_posix()
        assert (plan["width"], plan["height"]) == (512, 512)
        assert plan["source_sha256"] == digest(master)
        assert plan["input_bytes"] == master.stat().st_size
        assert row["output_bytes"] == (delivery / relative).stat().st_size
        check_pixels(master, delivery / relative, size, motif, variant)
        if size == 512:
            print(f"{relative}: {plan['input_bytes']} -> {row['output_bytes']} bytes; master SHA-256 {plan['source_sha256']}")
    assert not expected


def catalog_check(checker, work, delivery, masters_root, identities, wanted):
    # Optional run against the catalog's own reader; CI requires no external checkout.
    def item(identity, size, relative):
        return {"motiv_id": identity[0], "variante": identity[1], "groesse": size, "pfad": relative.as_posix()}
    mapping = {
        "rueckimport": [item((m, v), s, Path(f"PNG-{s}") / identities[m, v]) for m, v, s in wanted],
        "soll": [item(identity, 512, identities[identity]) for identity in sorted({(m, v) for m, v, _ in wanted})],
    }
    manifest = work / f"zuordnung-{len(wanted)}.json"
    result = work / f"pruefbericht-{len(wanted)}.json"
    manifest.write_text(json.dumps(mapping), encoding="utf-8")
    subprocess.run([sys.executable, "-B", checker, delivery, masters_root, "--zuordnung", manifest,
                    "--bericht", result], check=True)
    report = json.loads(result.read_text(encoding="utf-8"))
    assert all(not report[k] for k in ("fehlend", "zusaetzlich", "fehlende_soll_dateien", "ohne_soll", "uneindeutig", "dateifehler")), report
    assert {(f["motiv_id"], f["variante"], f["groesse"]) for f in report["dateien"]} == set(wanted)
    assert all(row["ausserhalb_soll"] == 0 for row in report["dateien"]), report


def check_original_recipe(client, cli, sources, mcp_root, cli_root, original_hashes):
    capabilities = client.call("get_capabilities", {})
    assert "copy_original" in capabilities["core"]["operations"]
    assert relative_path(capabilities["source_root"], sources) == "."
    assert relative_path(capabilities["output_root"], mcp_root) == "."
    expected = {(Path(f"PNG-{size}") / name).as_posix(): (name, size)
                for name in original_hashes for size in SIZES}
    archive = sources / "master.zip"
    archive_hash = digest(archive)
    for container in ("master", "master.zip"):
        target = Path("mit-original") / container
        report = execute(client, cli, sources, mcp_root, cli_root, {"input": container}, target,
                         "icon-katalog-original-und-kleingroessen.json")
        delivery = mcp_root / target
        assert set(inventory(delivery)) == expected.keys()
        assert len(report["outputs"]) == len(expected)
        for row in report["outputs"]:
            plan = row["plan"]
            path = Path(plan["destination"])
            name, size = expected[relative_path(path, delivery)]
            assert plan["source_sha256"] == original_hashes[name]
            with Image.open(path) as output:
                assert output.format == "PNG" and output.mode == "RGBA" and output.size == (size, size)
            if size == 512:
                assert plan["operation"] == "copy_original" and row["status"] == "original_copied"
                assert row["reason"] == "sha256_verified"
                assert row["output_sha256"] == digest(path) == original_hashes[name]
    assert inventory(mcp_root / "mit-original/master") == inventory(mcp_root / "mit-original/master.zip")
    assert inventory(sources / "master") == original_hashes and digest(archive) == archive_hash


def exercise(cli, server, checker):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        sources = root / "quellen"
        master_root = sources / "master"
        identities = masters(master_root)
        original_hashes = inventory(master_root)
        mcp_root, cli_root = root / "mcp", root / "cli"
        mcp_root.mkdir()
        cli_root.mkdir()
        full = Path("lieferung") / "teststil"
        with McpClient([server, "--source-root", sources, "--output-root", mcp_root]) as client:
            assert {"plan_job", "run_job", "get_job_status", "get_report", "check_images"} <= {t["name"] for t in client.tools()}
            assert "lanczos3" in client.call("get_capabilities", {})["core"]["resize"]["resampling"]
            source_samples = check_images(client, sources, inventory(sources), "source")
            wanted = [(m, v, s) for m, v in identities for s in SIZES]
            report = execute(client, cli, sources, mcp_root, cli_root, {"input": "master"}, full, "icon-katalog.json")
            check_delivery(report, mcp_root / full, sources, identities, wanted)
            output_samples = check_images(client, mcp_root, inventory(mcp_root), "output")
            for name in original_hashes:
                assert output_samples[(full / "PNG-512" / name).as_posix()] == source_samples["master/" + name]
            if checker:
                catalog_check(checker, root, mcp_root / full, master_root, identities, wanted)
            stock = root / "testbestand" / "teststil"
            shutil.copytree(mcp_root / full, stock)
            assert inventory(stock) == inventory(mcp_root / full)
            selected = ("mikrofon", "lavendel")
            relative = identities[selected]
            missing = Path("PNG-128") / relative
            (stock / missing).unlink()
            existing = inventory(stock)
            assert len(existing) == 15 and (stock / "PNG-128" / identities["mikrofon", "tuerkis"]).is_file()
            second = Path("nachlieferung") / "teststil"
            report = execute(client, cli, sources, mcp_root, cli_root,
                             {"files": [(Path("master") / relative).as_posix()]},
                             second / missing.parent, "icon-katalog-128.json")
            wanted = [(*selected, 128)]
            check_delivery(report, mcp_root / second, sources, identities, wanted)
            check_images(client, mcp_root, [(second / missing).as_posix()], "output")
            if checker:
                catalog_check(checker, root, mcp_root / second, master_root, identities, wanted)
            replacement = mcp_root / second / missing
            shutil.copyfile(replacement, stock / missing)
            assert inventory(stock) == {**existing, missing.as_posix(): digest(replacement)}
            assert inventory(stock) == inventory(mcp_root / full)
            assert inventory(master_root) == original_hashes
            with zipfile.ZipFile(sources / "master.zip", "w", zipfile.ZIP_DEFLATED) as archive:
                for relative in sorted(original_hashes):
                    archive.write(master_root / relative, relative)
            check_original_recipe(client, cli, sources, mcp_root, cli_root, original_hashes)
            for container in ("master", "master.zip"):
                target = Path("schnell") / container
                report = execute(client, cli, sources, mcp_root, cli_root, {"input": container}, target,
                                 "icon-katalog-kleingroessen-schnell.json")
                assert len(report["outputs"]) == 3 * len(original_hashes)
                assert all(row["png_output"] == {"color_type": "Rgba", "bit_depth": 8}
                           for row in report["outputs"])
                for identity, relative in identities.items():
                    for size in (64, 128, 256):
                        check_pixels(master_root / relative, mcp_root / target / f"PNG-{size}" / relative, size, *identity)
            assert inventory(mcp_root / "schnell/master") == inventory(mcp_root / "schnell/master.zip")
            for container in ("master", "master.zip"):
                target = Path("filter") / container
                report = execute(client, cli, sources, mcp_root, cli_root, {"input": container}, target,
                                 "icon-katalog-lanczos-64.json")
                assert len(report["outputs"]) == 3 * len(original_hashes)
                for row in report["outputs"]:
                    plan = row["plan"]
                    resize = plan["resize"]
                    size = resize["output_width"]
                    assert size in (64, 128, 256) and size == resize["output_height"]
                    assert resize["settings"]["resampling"] == ("lanczos3" if size == 64 else "smooth")
                    relative = relative_path(plan["destination"], mcp_root / target)
                    baseline = mcp_root / "schnell" / container / relative
                    with Image.open(plan["destination"]) as actual, Image.open(baseline) as smooth:
                        assert actual.mode == "RGBA" and actual.size == (size, size)
                        assert (actual.tobytes() == smooth.tobytes()) == (size != 64)
            assert inventory(mcp_root / "filter/master") == inventory(mcp_root / "filter/master.zip")
    print("MCP and CLI verified: SHA-256 master copies, RGBA derivatives, targeted 128px update and per-size Lanczos3 for folder and ZIP.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("server", type=Path)
    parser.add_argument("--catalog-checker", type=Path, help="Optional path to icon_alpha_rueckimport.py")
    args = parser.parse_args()
    exercise(args.cli.resolve(), args.server.resolve(), args.catalog_checker)
