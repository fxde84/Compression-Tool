"""Measure real image exports over MCP stdio in an isolated test directory."""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time

from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "integration"))
from mcp_client import McpClient


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def generate(root, count, size):
    root.mkdir(exist_ok=True, parents=True)
    for i in range(count):
        folder = root / f"group-{i % 25:02}" / f"set-{i // 500:02}"
        folder.mkdir(exist_ok=True, parents=True)
        path = folder / f"item-{i:05}.png"
        if path.exists():
            continue
        rgb = (i // 256, i % 256, i * 139 % 256)
        im = Image.new("RGBA", (size, size), (17, 7, 85, 0))
        draw = ImageDraw.Draw(im)
        draw.rounded_rectangle((size//8, size//8, size*7//8, size*7//8), radius=size//6, fill=(*rgb, 255))
        draw.line((0, size//2, size-1, i % size), fill=(*rgb, 1), width=2)
        im.save(path, compress_level=1)


def request(sizes, dest):
    return {"input": "masters", "output": dest, "recipe": {"schema_version": 1, "outputs": [
        {"folder": str(n), "format": "png", "preset": "fast_rgba",
         "resize": {"size": {"mode": "width", "width": n}, "resampling": "smooth"}}
        for n in sizes]}}


def peak(process):
    if os.name == "nt":
        info = (ctypes.c_size_t * 12)()
        info[0] = ctypes.sizeof(info)
        ok = ctypes.windll.psapi.GetProcessMemoryInfo(ctypes.c_void_p(int(process._handle)),
                                                       ctypes.byref(info), ctypes.sizeof(info))
        assert ok
        return info[1]
    status = Path(f"/proc/{process.pid}/status")
    if status.exists():
        return next(int(s.split()[1])*1024 for s in status.read_text().splitlines() if s.startswith("VmHWM:"))
    return None


def wait(client, job, *, stop=False):
    end = time.monotonic() + 1800
    while time.monotonic() < end:
        state = client.call("get_job_status", {"job_id": job})
        if state["status"] not in ("running", "cancelling"):
            return state
        if stop and state["completed_outputs"] >= 500:
            client.call("cancel_job", {"job_id": job})
            stop = False
        time.sleep(0.35)
    raise TimeoutError(job)


def plan_with_pages(client, args, expected):
    first = client.call("plan_job", dict(args, background=True))
    assert first["status"] == "planning"
    begin = time.monotonic()
    while True:
        reply = client.call("get_plan_status", {"planning_id": first["planning_id"]})
        if reply["status"] != "planning":
            break
        assert time.monotonic() - begin < 600
        time.sleep(0.25)
    assert reply["status"] == "ready" and reply["mode"] == "summary", str(reply)[:500]
    assert "inputs" not in reply["plan"] and reply["total_inputs"] == len(expected["inputs"])
    assert reply["plan"]["output_root"] == expected["output_root"]
    print("plan", round(time.monotonic()-begin, 3), "s", client.last_response_bytes, "bytes", flush=True)
    offsets, pages = 0, 0
    expected_rows = ((i, j, group, out) for i, group in enumerate(expected["inputs"])
                     for j, out in enumerate(group["outputs"]))
    while offsets is not None:
        page = client.call("get_plan_page", {"plan_id": reply["plan_id"], "offset": offsets, "limit": 100})
        assert page["offset"] == offsets and 0 < len(page["rows"]) <= 100
        assert client.last_response_bytes < 512 * 1024
        for row in page["rows"]:
            i, j, group, output = next(expected_rows)
            assert (i, j) == (row["input_index"], row["output_index"])
            assert group["estimated_ram_bytes"] == row["estimated_ram_bytes"]
            assert group["original_action"] == row["original_action"]
            assert output == row["output"], (i, j)
        pages += 1
        offsets = page["next_offset"]
    assert next(expected_rows, None) is None
    print("pages", pages, "verified against reference", flush=True)
    return reply


def inventory(folder, count, sizes, report, job):
    actual = {}
    seen = set()
    raw = (folder.parent/".bildkompression-auftraege"/f"{job}.proof").read_bytes()
    assert len(raw) == count * len(sizes) * 40
    proofs = {int.from_bytes(raw[i:i+8], "little"): raw[i+8:i+40].hex() for i in range(0, len(raw), 40)}
    for index, row in enumerate(report["outputs"]):
        p = row["plan"]
        path = Path(p["destination"])
        relative = path.relative_to(folder)
        i = int(path.stem.split("-")[1])
        size = int(relative.parts[0])
        assert size in sizes and 0 <= i < count
        assert (i, size) not in seen and row["verified"]
        seen.add((i, size))
        assert relative.parts[1:] == (f"group-{i % 25:02}", f"set-{i // 500:02}", f"item-{i:05}.png")
        sha = digest(path)
        assert proofs[index] == sha and row["output_bytes"] == path.stat().st_size
        with Image.open(path) as image:
            assert image.mode == "RGBA" and image.size == (size, size)
            image.load()
            assert image.getpixel((0, 0))[3] == 0
            assert any(image.getpixel((size//2, y)) == (i//256, i%256, i*139%256, 255)
                       for y in (size//4, 3*size//4))
            assert p["source"].endswith(path.name)
        actual[relative] = sha
    assert len(seen) == len(actual) == count * len(sizes)
    assert set(actual) == {p.relative_to(folder) for p in folder.rglob("*.png")}
    return actual


def session(binary, root, *, reference=False):
    measures = {}
    def observe(method, params, size, response):
        name = params.get("name", method)
        measures[name] = max(measures.get(name, 0), size)
        if not reference:
            assert size < 512 * 1024, (name, size)
    client = McpClient([binary, "--source-root", root/"in", "--output-root", root/"out"],
                       timeout=600, observe_response=observe, stderr=subprocess.PIPE)
    client.measures = measures
    return client


def run(binary, root, reference, count, dimension, sizes, restart):
    src, dest = root/"in", root/"out"
    dest.mkdir(parents=True, exist_ok=True)
    generate(src/"masters", count, dimension)
    baseline = root / "baseline.json"
    if not baseline.exists():
        with session(reference, root, reference=True) as client:
            start = time.monotonic()
            full = client.call("plan_job", request(sizes, "result"))
            print("reference", client.initialized["serverInfo"]["version"], digest(reference),
                  client.last_response_bytes, round(time.monotonic()-start, 3), peak(client.process), flush=True)
            baseline.write_text(json.dumps(full["plan"]), encoding="utf-8")
            del full
    expected = json.loads(baseline.read_text(encoding="utf-8"))
    total = count * len(sizes)
    print("server", binary, digest(binary), "outputs", total, flush=True)
    first, previous = None, None
    stamps = {}
    for step in (["result","stop","resume"] if restart else ["result"]):
        folder = "result" if step == "result" else "restart"
        args = request(sizes, folder)
        start = time.monotonic()
        client = session(binary, root)
        try:
            with client:
                print(step, client.initialized["serverInfo"]["version"], flush=True)
                assert client.call("check_access", {})["output_writable"]
                if step == "result":
                    plan = plan_with_pages(client, args, expected)
                else:
                    if step == "resume":
                        saved = client.call("get_job_status", {"job_id": previous})
                        assert saved["status"] == "cancelled"
                        args["resume_job_id"] = previous
                    plan = client.call("plan_job", args)
                assert plan["workload"]["total_outputs"] == total and not plan["conflicts"]
                if step == "resume":
                    assert plan["resume"]["reused"] == len(stamps)
                print("planned + reviewed", round(time.monotonic()-start, 3), flush=True)
                before = time.monotonic()
                job = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
                print("started", round(time.monotonic()-before, 3), job, flush=True)
                status = wait(client, job, stop=step == "stop")
                print("finished", round(time.monotonic()-before, 3), status["status"],
                      status["completed_outputs"], "peak", peak(client.process), flush=True)
                result = client.call("get_report", {"job_id": job})
                assert result["mode"] == "summary", result.keys()
                path = dest / result["report_file"]["path"]
                assert digest(path) == result["report_file"]["sha256"]
                report = json.loads(path.read_bytes())
                assert client.call("get_job_status", {"job_id": job}) == status
                assert len(report["outputs"]) == total
                if step == "stop":
                    assert status["status"] == "cancelled" and 0 < status["completed_outputs"] < total
                    previous = job
                    for row in report["outputs"]:
                        if row.get("verified"):
                            path = Path(row["plan"]["destination"])
                            stamps[path] = (path.stat().st_mtime_ns, digest(path))
                    assert len(stamps) == status["completed_outputs"]
                else:
                    assert status["status"] == "completed" and status["completed_outputs"] == total
                    verified = inventory(dest/folder, count, sizes, report, job)
                    if step == "result":
                        first = verified
                    else:
                        assert first == verified
                        assert result["summary"]["reused"] == len(stamps)
                        for path, stamp in stamps.items():
                            assert (path.stat().st_mtime_ns, digest(path)) == stamp
                    print("verified", len(verified), "reused", len(stamps), flush=True)
        finally:
            print("elapsed", round(time.monotonic()-start, 3), client.measures,
                  "exit", client.process.poll(), "stderr", client.process.stderr.read()[:512], flush=True)
    with session(binary, root) as fresh:
        assert fresh.call("get_job_status", {"job_id": job})["status"] == "completed"
        assert fresh.call("get_report", {"job_id": job, "offset": total-1})["outputs"] == report["outputs"][-1:]
        print("reopened", fresh.measures, peak(fresh.process), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("reference", type=Path)
    parser.add_argument("root", type=Path, help="New, empty benchmark directory")
    parser.add_argument("--large", action="store_true")
    options = parser.parse_args()
    options.root.mkdir(parents=True)
    case = (10000, 128, [96, 64, 48, 32], True) if options.large else (3575, 512, [256, 128, 64], False)
    run(options.binary.resolve(), options.root.resolve(), options.reference.resolve(), *case)
