"""Check per-recording OBS exports, saved plans, partial completion and MCP job reporting."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from mcp_client import McpClient
from video_cli import FIXTURE, check_mp4, check_webm, completed_job, sizes


def recording(name, track, limit=None):
    item = {"source": name, "audio_stream_index": track}
    if limit is not None:
        item["max_bytes"] = limit
    return item


def write_json(path, value):
    path.write_text(json.dumps(value), encoding="utf-8")


def command(binary, *args, exitcode=0):
    process = subprocess.run([binary, *args], capture_output=True, timeout=120)
    assert process.returncode == exitcode, (args, process.returncode, process.stdout, process.stderr)
    return json.loads(process.stdout), [json.loads(line) for line in process.stderr.splitlines() if line]


def outputs(source, output, report, ext, check):
    assert report["kind"] == "video_batch"
    assert [row["status"] for row in report["items"]] == [
        "written", "failed", "byte_limit_unmet", "skipped_existing", "written"]
    assert report["status"] == "partial"
    for index, name, cap, track in [(0, "Spiel", 62_000, 1), (4, "Mikrofon", 55_001, 2)]:
        path = output / f"{name}-web.{ext}"
        single = report["items"][index]["report"]
        sizes(single, source / f"{name}.mp4", path)
        assert cap == single["max_bytes"] >= path.stat().st_size
        assert single["audio_stream_index"] == track
        check(path, 440 if track == 1 else 880)
        print(f"{ext}: {name} {path.stat().st_size} / {cap} bytes", flush=True)
    assert report["items"][1]["error"]
    assert report["items"][2]["report"]["smallest_tested_bytes"] > 1
    assert (output / f"Vorhanden-web.{ext}").read_bytes() == b"unveraendert"
    assert not (output / f"Falsche Spur-web.{ext}").exists()
    assert not (output / f"Zu klein-web.{ext}").exists()
    assert not list(output.glob(".video-*"))


def cli_batch(binary, root, source, output, items):
    write_json(root / "job.json", {"format": "mp4", "output_root": output.name,
               "items": [{**item, "source": f"{source.name}/{item['source']}"} for item in items]})
    (output / "Vorhanden-web.mp4").write_bytes(b"unveraendert")
    plan, _ = command(binary, "video", "plan", "--batch", root / "job.json")
    assert plan["items"][1]["error"] and plan["items"][0]["plan"]["audio_stream_index"] == 1
    write_json(root / "plan.json", plan)
    report, events = command(binary, "run", "--plan", root / "plan.json", "--progress", exitcode=1)
    assert all(e["schema_version"] == 1 and e["total"] == len(items) for e in events)
    assert [e["index"] for e in events if e["status"] != "started"] == list(range(1, len(items) + 1))
    outputs(source, output, report, "mp4", check_mp4)
    latest, _ = command(binary, "video", "run", "--batch", root / "job.json", exitcode=1)
    assert latest["items"][0]["status"] == latest["items"][4]["status"] == "skipped_existing"


def rejected(client, name, params):
    try:
        client.call(name, params)
    except RuntimeError:
        return
    raise AssertionError(f"{name} accepted {params}")


def mcp_batch(server, root, source, output, items):
    params = {"format": "webm", "output_root": ".", "items": items}
    (output / "Vorhanden-web.webm").write_bytes(b"unveraendert")
    with McpClient([server, "--source-root", source, "--output-root", output]) as client:
        rejected(client, "plan_video_batch", {**params, "output_root": "../extern"})
        rejected(client, "plan_video_batch", {**params, "items": [recording("../extern.mp4", 1)]})
        plan = client.call("plan_video_batch", params)
        assert plan["workload"] == {"total_outputs": 5, "existing_outputs": 1, "planning_errors": 1}
        state, response = completed_job(client, plan)
        assert state["status"] == "partial" and state["completed_outputs"] == state["total_outputs"] == 5
        report = response["report"]
        outputs(source, output, report, "webm", check_webm)
        summary = response["summary"]
        assert (summary["written"], summary["failed"], summary["skipped"]) == (2, 2, 1)
        key = {"job_id": state["job_id"]}
        assert client.call("get_report", {**key, "view": "summary"})["mode"] == "summary"
        pages = []
        offset = 0
        while offset is not None:
            page = client.call("get_report", {**key, "offset": offset, "limit": 2})
            pages.extend(page["outputs"])
            offset = page["next_offset"]
        assert pages == report["items"]
        assert json.loads((output / response["report_file"]["path"]).read_bytes()) == report

        # Ordinary row failures must not invalidate the other authorized recordings.
        folder = output / "Zielkonflikt"
        folder.mkdir()
        (folder / "Spiel-web.webm").mkdir()
        examples = [items[0], recording("Verschwunden.mkv", 1), items[-1]]
        conflict = client.call("plan_video_batch", {**params, "output_root": folder.name, "items": examples})
        assert conflict["workload"]["planning_errors"] == 2
        state, response = completed_job(client, conflict)
        assert state["status"] == "partial"
        assert [row["status"] for row in response["report"]["items"]] == ["failed", "failed", "written"]
        check_webm(folder / "Mikrofon-web.webm", 880)

        # A destination replaced by a hard link between approval and start must be rechecked.
        plan = client.call("plan_video_batch", {**params, "output_root": "wechsel", "items": [items[0]]})
        outside = root / "extern.webm"
        outside.write_bytes(b"extern")
        target = output / "wechsel" / "Spiel-web.webm"
        target.parent.mkdir()
        target.hardlink_to(outside)
        rejected(client, "run_job", {"plan_id": plan["plan_id"]})
        assert target.samefile(outside) and outside.read_bytes() == b"extern"


def cancel_batch(server, source, output):
    long_clip = source / "Lange Aufnahme.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-stream_loop", "99", "-i", FIXTURE,
                    "-map", "0", "-c", "copy", long_clip], check=True)
    items = [recording("Spiel.mp4", 1), recording(long_clip.name, 2, 1_000_000),
             recording("Mikrofon.mp4", 2)]
    with McpClient([server, "--source-root", source, "--output-root", output]) as client:
        plan = client.call("plan_video_batch", {"items": items, "format": "webm", "output_root": "abbruch"})
        key = {"job_id": client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]}
        folder = output / "abbruch"
        finished = folder / "Spiel-web.webm"
        deadline = time.monotonic() + 60
        while not (finished.exists() and list(folder.glob(".video-*.webm"))):
            assert time.monotonic() < deadline, "second encoder did not start"
            time.sleep(0.01)
        client.call("cancel_job", key)
        while client.call("get_job_status", key)["status"] in ("running", "cancelling"):
            assert time.monotonic() < deadline, "cancel did not finish"
            time.sleep(0.05)
        report = client.call("get_report", key)["report"]
        assert report["status"] == "cancelled"
        assert [row["status"] for row in report["items"]] == ["written", "cancelled", "cancelled"]
        assert list(folder.iterdir()) == [finished]
        check_webm(finished, 440)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("server", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="obs-stapel-") as directory:
        root = Path(directory)
        source, output = root / "Quellen", root / "Lieferung"
        source.mkdir()
        output.mkdir()
        items = [recording("Spiel.mp4", 1, 62_000), recording("Falsche Spur.mp4", 99),
                 recording("Zu klein.mp4", 2, 1), recording("Vorhanden.mp4", 1),
                 recording("Mikrofon.mp4", 2, 55_001)]
        for item in items:
            shutil.copyfile(FIXTURE, source / item["source"])
        cli_batch(args.binary.resolve(strict=True), root, source, output, items)
        server = args.server.resolve(strict=True)
        mcp_batch(server, root, source, output, items)
        cancel_batch(server, source, output)
        original = hashlib.sha256(FIXTURE.read_bytes()).digest()
        assert all(hashlib.sha256((source / item["source"]).read_bytes()).digest() == original for item in items)
    print("OBS batch: per-file tracks, limits, progress, partial success, cancellation and paged reports passed.")
