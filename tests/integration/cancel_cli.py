"""Interrupt a real batch at an output boundary and resume the saved plan."""

import json
import os
import random
import signal
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

from resize_cli import invoke, job, write_json


def check(binary, root, mode):
    Image.new("RGB", (18, 11), "green").save(root / "small.png", compress_level=0)
    samples = random.Random(31).randbytes(512 * 512 * 4)
    Image.frombytes("RGBA", (512, 512), samples).save(root / "detail.png", compress_level=0)
    targets = ["out/small.png", "out/detail.png", "out/last.png"]
    recipe, saved = root / "job.json", root / "plan.json"
    write_json(recipe, job(
        ("small.png", [{"destination": targets[0]}]),
        ("detail.png", [{"destination": targets[1], "preset": "thorough"},
                        {"destination": targets[2]}]),
    ))
    write_json(saved, invoke(binary, "plan", "--job", recipe))
    # Target an exact output boundary with one active input. The parallel case
    # checks per-source event order independently of other workers.
    command = [binary, "run", mode, {"--job": recipe, "--plan": saved}[mode], "--progress", "--threads", "1"]
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
    with subprocess.Popen(command, creationflags=flags, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, text=True, encoding="utf-8") as child:
        events = []
        try:
            for line in child.stderr:
                event = json.loads(line)
                assert event["total"] == 3 and event["schema_version"] == 1
                events.append((event["index"], event["status"]))
                if (event["index"], event["status"]) == (2, "started"):
                    child.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGINT)
            stdout, _ = child.communicate(timeout=60)
        finally:
            if child.poll() is None:
                child.kill()
        assert child.returncode == 130, (child.returncode, events, stdout)
    report = json.loads(stdout)
    assert report["status"] == "cancelled" and len(report["outputs"]) == 3
    first, active, pending = report["outputs"]
    assert first["verified"] and active["verified"] and pending["status"] == "cancelled"
    assert events == [(1, "started"), (1, first["status"]), (2, "started"), (2, active["status"])]
    assert sorted(p.name for p in (root / "out").iterdir()) == ["detail.png", "small.png"]
    before = [(root / path).read_bytes() for path in targets[:2]]
    resumed = invoke(binary, "run", "--plan", saved)
    assert resumed["status"] == "completed"
    assert [entry["status"] for entry in resumed["outputs"][:2]] == ["skipped", "skipped"]
    assert [(root / path).read_bytes() for path in targets[:2]] == before
    assert resumed["outputs"][2]["verified"]
    with Image.open(root / targets[2]) as result:
        assert result.tobytes() == samples


def check_webp_cancel(binary, root):
    source = root / "detail.png"
    pixels = random.Random(16).randbytes(768 * 768 * 4)
    Image.frombytes("RGBA", (768, 768), pixels).save(source, compress_level=0)
    spec = root / "comparison.json"
    dest = root / "result.webp"
    write_json(spec, job((source.name, [{"destination": dest.name, "preset": "webp_max_lossless"}])))
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
    with subprocess.Popen([binary, "run", "--job", spec, "--progress"], creationflags=flags,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8") as child:
        try:
            assert json.loads(child.stderr.readline())["status"] == "started"
            child.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGINT)
            stdout, _ = child.communicate(timeout=60)
        finally:
            if child.poll() is None:
                child.kill()
    report = json.loads(stdout)
    assert child.returncode == 130 and report["status"] == "cancelled"
    assert report["outputs"][0]["status"] == "cancelled" and not dest.exists()
    with Image.open(source) as image:
        assert image.tobytes() == pixels


def main():
    binary = Path(sys.argv[1]).resolve()
    if os.name == "nt" and "--console" not in sys.argv:
        # CI workers can start without a console. Give only our test processes
        # a hidden console so CTRL_BREAK_EVENT can target the child's group.
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        result = subprocess.run([sys.executable, __file__, binary, "--console"],
                                creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=startup,
                                capture_output=True, timeout=150)
        sys.stdout.buffer.write(result.stdout)
        sys.stderr.buffer.write(result.stderr)
        return result.returncode
    for mode in ("--job", "--plan"):
        with tempfile.TemporaryDirectory() as temp:
            check(binary, Path(temp), mode)
    with tempfile.TemporaryDirectory() as temp:
        check_parallel(binary, Path(temp))
    with tempfile.TemporaryDirectory() as temp:
        check_webp_cancel(binary, Path(temp))
    print("Stapelabbruch, Fortschrittskanal und Wiederaufnahme mit beiden Startwegen geprüft.")
    return 0


def check_parallel(binary, root):
    source = root / "detail.png"
    pixels = random.Random(37).randbytes(384 * 384 * 4)
    Image.frombytes("RGBA", (384, 384), pixels).save(source, compress_level=0)
    spec, saved = root / "job.json", root / "plan.json"
    targets = [f"out/image-{i}.png" for i in range(10)]
    write_json(spec, job(*[(source.name, [{"destination": name, "preset": "thorough"}]) for name in targets]))
    write_json(saved, invoke(binary, "plan", "--job", spec, "--threads", "2"))
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
    report_file = root / "cancelled.json"
    with report_file.open("wb") as stream, subprocess.Popen(
        [binary, "run", "--plan", saved, "--progress"], creationflags=flags,
        stdout=stream, stderr=subprocess.PIPE, text=True, encoding="utf-8",
    ) as child:
        per_output = {}
        interrupted = False
        for line in child.stderr:
            event = json.loads(line)
            per_output.setdefault(event["index"], []).append(event["status"])
            if not interrupted and event["status"] == "started":
                child.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGINT)
                interrupted = True
        child.wait(timeout=60)
    assert interrupted and child.returncode == 130
    report = json.loads(report_file.read_text(encoding="utf-8"))
    assert report["status"] == "cancelled" and len(report["outputs"]) == len(targets)
    assert 1 <= report["performance"]["peak_active_inputs"] <= 2
    written = 0
    for index, (row, name) in enumerate(zip(report["outputs"], targets, strict=True), start=1):
        destination = root / name
        if row["status"] == "cancelled":
            assert not destination.exists()
        else:
            assert row["verified"] and per_output[index] == ["started", row["status"]]
            with Image.open(destination) as result:
                assert result.tobytes() == pixels
            written += 1
    assert 0 < written < len(targets)


if __name__ == "__main__":
    sys.exit(main())
