"""Time release MCP folder jobs on temporary copies of 512px RGBA8 masters.

python tests/benchmarks/mcp_png_throughput.py SERVER SOURCE_DIR --json result.json
Requires Pillow. All image copies and exports are removed when the command exits.
The optional JSON includes relative source filenames and their SHA-256 hashes.
"""
import argparse
import hashlib
import json
import platform
import shutil
import statistics
import struct
import sys
import tempfile
import time
from collections import defaultdict
from pathlib import Path

from PIL import Image, ImageChops, ImageMath

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "integration"))
from mcp_client import McpClient


SIZES = (64, 128, 256)
ALPHA = [i / 255 for i in range(256)]
LINEAR = [255 * (v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4) for v in ALPHA]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def header(path):
    with path.open("rb") as stream:
        raw = stream.read(26)
    if len(raw) != 26 or raw[:16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR":
        raise ValueError(f"Invalid PNG header: {path}")
    return struct.unpack(">IIBB", raw[16:26])


def sample(root, files, count):
    # Split across top-level categories, then span master file sizes within each.
    groups = defaultdict(list)
    for path in sorted(files):
        groups[path.parts[0] if len(path.parts) > 1 else ""].append(path)
    groups = {key: sorted(paths, key=lambda p: ((root / p).stat().st_size, p.as_posix()))
              for key, paths in sorted(groups.items())}
    quotas = dict.fromkeys(groups, 0)
    remaining = min(count, len(files))
    while remaining:
        for key, paths in groups.items():
            if quotas[key] < len(paths):
                quotas[key] += 1
                remaining -= 1
                if remaining == 0:
                    break
    return sorted(paths[(2 * i + 1) * len(paths) // (2 * quotas[key])]
                  for key, paths in groups.items() for i in range(quotas[key]))


def copied_sources(root, files, target):
    target.mkdir()
    for rel in files:
        dst = target / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root / rel, dst)


def run_job(client, source, output, preset, total, output_root):
    recipe = {"schema_version": 1, "preserve_folders": True, "outputs": [
        {"folder": str(size), "format": "png", "preset": preset,
         "resize": {"size": {"mode": "width", "width": size}, "resampling": "smooth"}}
        for size in SIZES]}
    start = time.perf_counter()
    plan = client.call("plan_job", {"recipe": recipe, "input": source, "output": output})
    planned = time.perf_counter() - start
    assert sum(len(group["outputs"]) for group in plan["plan"]["inputs"]) == total
    start = time.perf_counter()
    job = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
    polls = 0
    while True:
        status = client.call("get_job_status", {"job_id": job})
        polls += 1
        if status["status"] not in ("running", "cancelling"):
            break
        time.sleep(0.05)
    elapsed = time.perf_counter() - start
    assert status["status"] == "completed" and status["completed_outputs"] == total, status
    response = client.call("get_report", {"job_id": job})
    if "report" in response:
        report = response["report"]
    else:
        artifact = response["report_file"]
        path = (output_root / artifact["path"]).resolve()
        assert path.is_relative_to(output_root.resolve())
        raw = path.read_bytes()
        assert len(raw) == artifact["bytes"] and hashlib.sha256(raw).hexdigest() == artifact["sha256"]
        report = json.loads(raw)
    assert report["status"] == "completed" and len(report["outputs"]) == total
    return report, {"preset": preset, "outputs": total, "plan_s": planned, "run_s": elapsed,
                    "outputs_per_s": total / elapsed, "polls": polls}


def linear_premultiplied(image):
    alpha = image.getchannel("A").point(ALPHA, mode="F")
    return [ImageMath.lambda_eval(lambda d: d["c"] * d["a"],
                                  c=image.getchannel(c).point(LINEAR, mode="F"), a=alpha)
            for c in "RGB"]


def verify(report, source, files, export, previous):
    rows = {Path(row["plan"]["destination"]): row for row in report["outputs"]}
    expected = {export / str(size) / rel for rel in files for size in SIZES}
    assert set(rows) == expected == set(export.rglob("*.png"))
    rasters = {}
    byte_counts = {size: 0 for size in SIZES}
    alpha_error = 0
    linear_error = None
    for rel in files:
        with Image.open(source / rel) as master:
            assert master.mode == "RGBA" and master.size == (512, 512)
            alpha = master.getchannel("A")
            # Untagged or explicitly sRGB sources have a known transfer curve.
            srgb = "icc_profile" not in master.info and ("gamma" not in master.info or "srgb" in master.info)
            reference = linear_premultiplied(master) if srgb else None
        for size in SIZES:
            path = export / str(size) / rel
            row = rows[path]
            assert row["verified"] and row["output_bytes"] == path.stat().st_size
            assert header(path) == (size, size, 8, 6), path
            if row["plan"]["preset"] != "fast":
                assert row["png_output"] == {"color_type": "Rgba", "bit_depth": 8}
            with Image.open(path) as output:
                raster = hashlib.sha256(output.tobytes()).hexdigest()
                alpha_ref = alpha.resize((size, size), Image.Resampling.BILINEAR)
                diff = ImageChops.difference(output.getchannel("A"), alpha_ref).getextrema()[1]
                if reference is not None:
                    for channel, actual in zip(reference, linear_premultiplied(output), strict=True):
                        wanted = channel.resize(output.size, Image.Resampling.BILINEAR)
                        error = ImageMath.lambda_eval(lambda d: abs(d["a"] - d["b"]),
                                                      a=actual, b=wanted).getextrema()[1]
                        assert error <= 3, (rel, size, error)
                        linear_error = max(linear_error or 0, error)
            assert diff <= 2, (rel, size, diff)
            alpha_error = max(alpha_error, diff)
            key = rel, size
            if previous is not None:
                assert raster == previous[key], (rel, size)
            rasters[key] = raster
            byte_counts[size] += path.stat().st_size
    assert sum(byte_counts.values()) == report["size_totals"]["output_bytes"]
    return rasters, byte_counts, alpha_error, linear_error


def color_contract(client, sources, outputs):
    """Verify source optimization and resizing separately, including PNG storage type."""
    root = sources / "types"
    root.mkdir()
    rgb = (18, 123, 212)
    colors = {"RGB": Image.new("RGB", (32, 32), rgb),
              "RGBA-opaque": Image.new("RGBA", (32, 32), rgb + (255,))}
    for mode in ("P", "P-tRNS"):
        palette = Image.new("P", (32, 32), 0)
        palette.putpalette([*rgb, 70, 0, 100])
        if mode == "P-tRNS":
            palette.info["transparency"] = bytes([149, 255])
        colors[mode] = palette
    expected_fast = {"RGB": (2, 2), "RGBA-opaque": (6, 6), "P": (3, 2), "P-tRNS": (3, 6)}
    observations = []
    for mode, image in colors.items():
        path = root / (mode + ".png")
        image.save(path)
        with Image.open(path) as original:
            pixel = original.convert("RGBA").getpixel((0, 0))
        for resize in (False, True):
            expected_type = expected_fast[mode][resize]
            for preset in ("fast", "fast_rgba", "smallest_pixel_exact_rgba"):
                variant = {"format": "png", "preset": preset}
                if resize:
                    variant["resize"] = {"size": {"mode": "width", "width": 16}, "resampling": "smooth"}
                target = f"types-{mode}-{int(resize)}-{preset}"
                args = {"recipe": {"schema_version": 1, "outputs": [variant]},
                        "files": ["types/" + path.name], "output": target}
                reply = client.request("tools/call", {"name": "plan_job", "arguments": args})
                record = {"source": mode, "resize": resize, "preset": preset}
                if preset != "fast" and expected_type != 6:
                    assert reply.get("isError") and "RGBA" in str(reply["structuredContent"]), reply
                    assert not (outputs / target).exists()
                    record["result"] = "blocked"
                else:
                    assert not reply.get("isError"), reply
                    job = client.call("run_job", {"plan_id": reply["structuredContent"]["plan_id"]})["job_id"]
                    while client.call("get_job_status", {"job_id": job})["status"] == "running":
                        time.sleep(0.02)
                    report = client.call("get_report", {"job_id": job})["report"]
                    row, = report["outputs"]
                    dest = outputs / target / path.name
                    assert row["verified"] and row["output_bytes"] == dest.stat().st_size
                    width, height, depth, kind = header(dest)
                    assert (width, height) == ((16, 16) if resize else (32, 32))
                    assert kind == expected_type, record
                    if preset != "fast":
                        assert row["png_output"] == {"color_type": "Rgba", "bit_depth": depth}
                    with Image.open(dest) as encoded:
                        assert encoded.convert("RGBA").tobytes() == bytes(pixel) * width * height
                    record.update(result="verified", png_color_type=kind, bit_depth=depth)
                observations.append(record)
    return observations


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path)
    parser.add_argument("source", type=Path)
    parser.add_argument("--count", type=int, default=72)
    parser.add_argument("--slow-count", type=int, default=6)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if not 1 <= args.slow_count <= args.count or args.repeats < 1:
        parser.error("Require 1 <= slow-count <= count, repeats >= 1")
    root = args.source.resolve()
    eligible = [p.relative_to(root) for p in root.rglob("*")
                if p.is_file() and p.suffix.lower() == ".png" and header(p) == (512, 512, 8, 6)]
    if not eligible:
        parser.error("No 512×512 RGBA8 PNG masters found")
    fast = sample(root, eligible, args.count)
    slow = sample(root, fast, args.slow_count)
    results = {"machine": platform.platform(), "pillow": Image.__version__, "sizes": SIZES,
               "server_sha256": digest(args.server), "eligible_count": len(eligible),
               "sources": {p.as_posix(): digest(root / p) for p in fast},
               "slow_sources": [p.as_posix() for p in slow], "runs": []}
    with tempfile.TemporaryDirectory() as work:
        work = Path(work).resolve()
        sources, outputs = work / "inputs", work / "outputs"
        sources.mkdir()
        outputs.mkdir()
        copied_sources(root, fast, sources / "fast")
        copied_sources(root, slow, sources / "slow")
        reference = None
        with McpClient([args.server.resolve(), "--source-root", sources, "--output-root", outputs], timeout=120) as client:
            jobs = [("fast", "fast", fast)] * args.repeats + [
                ("fast_rgba", "fast", fast), ("fast", "slow", slow), ("smallest_pixel_exact_rgba", "slow", slow)]
            for number, (preset, folder, files) in enumerate(jobs, 1):
                target = f"run-{number}"
                assert not (outputs / target).exists()
                report, metrics = run_job(client, folder, target, preset, len(files) * len(SIZES), outputs)
                rasters, amounts, error, linear_error = verify(report, sources / folder, files, outputs / target, reference)
                if preset == "fast_rgba":
                    for rel in files:
                        for size in SIZES:
                            path = Path(str(size)) / rel
                            assert (outputs / target / path).read_bytes() == (outputs / "run-1" / path).read_bytes()
                if reference is None:
                    reference = rasters
                metrics.update(sample="full" if folder == "fast" else "subset",
                               source_count=len(files), bytes_per_size=amounts, max_alpha_error=error,
                               max_linear_premultiplied_rgb_error_255=linear_error)
                results["runs"].append(metrics)
                print(json.dumps(metrics), flush=True)
            subset = {size: sum((outputs / "run-1" / str(size) / p).stat().st_size for p in slow)
                      for size in SIZES}
            results["fast_bytes_for_slow_subset"] = subset
            results["color_contract"] = color_contract(client, sources, outputs)
        for rel in fast:
            assert digest(root / rel) == digest(sources / "fast" / rel) == results["sources"][rel.as_posix()]
    results["fast_median_outputs_per_s"] = statistics.median(
        run["outputs_per_s"] for run in results["runs"] if run["preset"] == "fast" and run["sample"] == "full")
    if args.json:
        with args.json.open("x", encoding="utf-8") as file:
            json.dump(results, file, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    main()
