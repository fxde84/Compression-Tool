"""Verify resource-limited folder, ZIP and saved-plan exports through the CLI."""

import hashlib
import json
import math
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from PIL import Image

from resize_cli import invoke, write_json


def verify_run(report, output, plan, expected):
    assert report["status"] == "completed", report
    stats = report["performance"]
    assert 1 <= stats["peak_active_inputs"] <= min(stats["max_threads"], len(plan["inputs"])), stats
    assert 0 < stats["peak_reserved_bytes"] <= stats["ram_budget_bytes"], stats
    planned = [p["destination"] for row in plan["inputs"] for p in row["outputs"]]
    assert [row["plan"]["destination"] for row in report["outputs"]] == planned
    files = {}
    for row in report["outputs"]:
        path = Path(row["plan"]["destination"])
        assert row["verified"] and path.stat().st_size == row["output_bytes"]
        files[path.relative_to(output).as_posix()] = hashlib.sha256(path.read_bytes()).digest()
    assert len(files) == 12 and (expected is None or files == expected)
    return files


def check(binary, root):
    source = root / "sources"
    source.mkdir()
    archive = root / "sources.zip"
    with ZipFile(archive, "w", ZIP_DEFLATED) as zipped:
        for index in range(12):
            folder = source / f"group-{index % 2}"
            folder.mkdir(exist_ok=True)
            path = folder / f"{index:02}.png"
            Image.new("RGBA", (512, 512), (13 * index, 30, 180, 125)).save(path)
            zipped.write(path, path.relative_to(source))
    recipe = root / "recipe.json"
    write_json(recipe, {"schema_version": 1, "outputs": [{
        "format": "png", "preset": "fast_rgba",
        "resize": {"size": {"mode": "width", "width": 128}, "resampling": "smooth"},
    }]})
    expected = None
    for label, inputs, threads in [("single", source, 1), ("parallel", archive, 8), ("limited", source, 8)]:
        output = root / label
        args = ["--recipe", recipe, "--input", inputs, "--output", output, "--threads", str(threads)]
        if label == "limited":
            # Just enough space for one picture, computed from the actual preview.
            args.extend(["--ram-mib", str(math.ceil(largest / 2**20))])
        plan = invoke(binary, "plan", *args)
        largest = max(row["estimated_ram_bytes"] for row in plan["inputs"])
        stats = plan["performance"]
        assert 1 <= stats["max_threads"] <= min(threads, stats["logical_cpus"])
        assert len(plan["inputs"]) == 12 and largest > 0
        saved = root / "saved.json"
        if label == "parallel":
            # Old plans contain neither a performance preview nor requested limits.
            legacy = {key: value for key, value in plan.items() if key not in ("performance", "performance_options")}
            for row in legacy["inputs"]:
                row.pop("estimated_ram_bytes")
            write_json(saved, legacy)
            report = invoke(binary, "run", "--plan", saved, "--threads", str(threads))
        else:
            write_json(saved, plan)
            report = invoke(binary, "run", "--plan", saved)
        expected = verify_run(report, output, plan, expected)
        if label in ("single", "limited"):
            assert stats["estimated_parallel_inputs"] == report["performance"]["peak_active_inputs"] == 1
        if label == "limited":
            assert report["performance"]["ram_budget_bytes"] == stats["ram_budget_bytes"]
    blocked = root / "blocked"
    error = invoke(binary, "run", "--recipe", recipe, "--input", archive, "--output", blocked,
                   "--ram-mib", "1", code=1)
    assert error["status"] == "error" and "RAM" in json.dumps(error) and not blocked.exists(), error

    # Stored preview values are display data. New limits, including a lower
    # ceiling inherited by the process, apply when a plan is reopened.
    replay_dest = root / "replay"
    saved = root / "replay.json"
    plan = invoke(binary, "plan", "--recipe", recipe, "--input", source, "--output", replay_dest,
                  "--ram-mib", "512", "--threads", "8")
    plan["performance"]["max_threads"] = 999
    for row in plan["inputs"]:
        row["estimated_ram_bytes"] = 1
    write_json(saved, plan)
    refused = invoke(binary, "run", "--plan", saved, "--ram-mib", "1", code=1)
    assert "RAM" in refused["message"] and not replay_dest.exists()
    run = subprocess.run([binary, "run", "--plan", saved, "--threads", "8"], check=True,
                         env={**os.environ, "BILDKERN_THREADS": "1"}, capture_output=True)
    replay = json.loads(run.stdout)
    assert replay["performance"]["max_threads"] == replay["performance"]["peak_active_inputs"] == 1
    verify_run(replay, replay_dest, plan, expected)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temporary:
        check(Path(sys.argv[1]).resolve(), Path(temporary))
    print("Ordner, ZIP, Threadlimit, knappes RAM-Budget und ältere Stapelpläne geprüft.")
