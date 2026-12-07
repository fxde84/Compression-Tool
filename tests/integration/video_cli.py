"""Exercise an OBS Hybrid MP4 through the CLI and the local MCP server."""

import hashlib
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import time

from mcp_client import McpClient


FIXTURE = Path(__file__).resolve().parents[1] / "fixtures" / "obs-hybrid-2spuren.mp4"


def cli(binary, *args, success=True):
    result = subprocess.run([binary, *args], capture_output=True, timeout=90)
    if success:
        assert result.returncode == 0, (args, result.stderr, result.stdout)
        return json.loads(result.stdout)
    assert result.returncode != 0, (args, result.stdout)


def check_mp4(path, frequency):
    metadata = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_format", "-show_streams", "-of", "json", path,
    ]))
    streams = metadata["streams"]
    assert [s["codec_name"] for s in streams] == (["h264", "aac"] if frequency else ["h264"])
    video = streams[0]
    assert (video["width"], video["height"], video["pix_fmt"]) == (160, 90, "yuv420p")
    assert video["avg_frame_rate"] == "15/1"
    assert abs(float(video["duration"]) - 3.0) < 0.1
    with path.open("rb") as stream:
        atoms = []
        while header := stream.read(8):
            length, kind = struct.unpack(">I4s", header)
            assert length >= 8
            atoms.append(kind)
            stream.seek(length - 8, 1)
        assert atoms.index(b"moov") < atoms.index(b"mdat"), atoms
    if frequency:
        pcm = subprocess.check_output(["ffmpeg", "-v", "error", "-nostdin", "-i", path, "-map",
                                       "0:a:0", "-ss", "1", "-t", "1", "-ac", "1", "-ar",
                                       "8000", "-f", "s16le", "-"])
        samples = [v for v, in struct.iter_unpack("<h", pcm)]
        assert len(samples) == 8000
        crossings = sum(a <= 0 < b for a, b in zip(samples, samples[1:]))
        assert abs(crossings - frequency) <= 3, crossings
        assert abs(float(streams[1]["duration"]) - 2.88) < 0.12


def sizes(report, source, output):
    before, after = source.stat().st_size, output.stat().st_size
    assert report["status"] == "written", report
    assert (report["input_bytes"], report["output_bytes"], report["saved_bytes"]) == (
        before, after, before - after)
    assert abs(report["saved_percent"] - (before - after) * 100 / before) < 0.02


def test_cli(binary, source, output):
    clip = source / "Aufnahme zwei Spuren.mp4"
    shutil.copyfile(FIXTURE, clip)
    original = hashlib.sha256(clip.read_bytes()).digest()
    assert original.hex() == "3f542e849cedef3e9afe09c96489982cd508b1a941b8b1fb5b14b2c91668e903"
    info = cli(binary, "video", "inspect", clip)
    assert [(t["index"], t["title"]) for t in info["audio_tracks"]] == [(1, "Spiel"), (2, "Mikrofon")]
    dest = output / "Web Mikrofon.mp4"
    cli(binary, "video", "plan", clip, dest, success=False)
    cli(binary, "video", "plan", clip, dest, "--audio-stream", "0", success=False)
    cli(binary, "video", "run", clip, clip, "--audio-stream", "2", success=False)
    plan = cli(binary, "video", "plan", clip, dest, "--audio-stream", "2")
    assert plan["kind"] == "video_mp4" and plan["audio_stream_index"] == 2
    saved = output / "plan.json"
    saved.write_text(json.dumps(plan), encoding="utf-8")
    report = cli(binary, "run", "--plan", saved)
    sizes(report, clip, dest)
    check_mp4(dest, 880)
    first_export = dest.read_bytes()
    assert cli(binary, "video", "run", clip, dest, "--audio-stream", "1")["status"] == "skipped_existing"
    assert dest.read_bytes() == first_export
    assert hashlib.sha256(clip.read_bytes()).digest() == original

    stale = source / "Geändert.mp4"
    shutil.copyfile(clip, stale)
    blocked = output / "Geändert.mp4"
    saved.write_text(json.dumps(cli(binary, "video", "plan", stale, blocked, "--audio-stream", "2")))
    with stale.open("ab") as stream:
        stream.write(struct.pack(">I4s", 8, b"free"))
    cli(binary, "run", "--plan", saved, success=False)
    assert not blocked.exists()

    silent = source / "Stumm.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-i", clip, "-map", "0:v:0", "-c",
                    "copy", silent], check=True)
    silent_out = output / "Stumm.mp4"
    sizes(cli(binary, "video", "run", silent, silent_out), silent, silent_out)
    check_mp4(silent_out, None)

    large = source / "Große Aufnahme.mp4"
    shutil.copyfile(clip, large)
    with large.open("r+b") as stream:
        stream.seek(0, 2)
        size = 129 * 1024 * 1024
        stream.write(struct.pack(">I4s", size, b"free"))
        stream.seek(size - 9, 1)
        stream.write(b"\0")
    assert cli(binary, "video", "plan", large, output / "Gross.mp4",
               "--audio-stream", "1")["source"]["input_bytes"] == large.stat().st_size
    return clip


def test_mcp(server, clip, output):
    with McpClient([server, "--source-root", clip.parent, "--output-root", output]) as client:
        try:
            client.call("plan_video", {"source": clip.name, "destination": "../ausserhalb.mp4", "audio_stream": 1})
        except RuntimeError:
            pass
        else:
            raise AssertionError("MCP accepted a destination outside its root")
        tracks = client.call("inspect_video", {"source": clip.name})["audio_tracks"]
        assert [t["title"] for t in tracks] == ["Spiel", "Mikrofon"]
        dst = output / "Spiel.mp4"
        plan = client.call("plan_video", {"source": clip.name, "destination": dst.name, "audio_stream": 1})
        job = client.call("run_job", {"plan_id": plan["plan_id"]})
        key = {"job_id": job["job_id"]}
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            state = client.call("get_job_status", key)
            if state["status"] not in ("running", "cancelling"):
                break
            time.sleep(0.1)
        assert state["status"] == "completed", state
        sizes(client.call("get_report", key)["report"], clip, dst)
        check_mp4(dst, 440)


def recheck_video_destination(server, clip, output):
    # This file only becomes a hard link after planning. The approved plan
    # needs a fresh root and path check even when its original target was free.
    outside = output.parent / "Original außerhalb der Freigabe.mp4"
    original = b"existing file"
    outside.write_bytes(original)
    target = output / "Geplante Ausgabe.mp4"
    with McpClient([server, "--source-root", clip.parent, "--output-root", output]) as client:
        plan = client.call("plan_video", {"source": clip.name, "destination": target.name, "audio_stream": 1})
        target.hardlink_to(outside)
        try:
            client.call("run_job", {"plan_id": plan["plan_id"]})
        except RuntimeError as error:
            assert "hartverlinkt" in str(error), error
        else:
            raise AssertionError("MCP accepted a hard-linked destination introduced after planning")
        assert target.samefile(outside) and outside.read_bytes() == original


def cancel_video(server, clip, output):
    source = clip.parent / "Lange Aufnahme.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-stream_loop", "99", "-i", clip,
                    "-map", "0", "-c", "copy", source], check=True)
    dest = output / "Abgebrochen.mp4"
    with McpClient([server, "--source-root", clip.parent, "--output-root", output]) as client:
        plan = client.call("plan_video", {"source": source.name, "destination": dest.name, "audio_stream": 2})
        job = client.call("run_job", {"plan_id": plan["plan_id"]})
        key = {"job_id": job["job_id"]}
        deadline = time.monotonic() + 30
        while not any(output.glob(".video-*.mp4")):
            assert time.monotonic() < deadline, "Encoder did not start"
            time.sleep(0.01)
        client.call("cancel_job", key)
        while client.call("get_job_status", key)["status"] in ("running", "cancelling"):
            assert time.monotonic() < deadline, "Encoder did not stop"
            time.sleep(0.05)
        assert client.call("get_report", key)["report"]["status"] == "cancelled"
        assert not dest.exists() and not any(output.glob(".video-*.mp4"))


if __name__ == "__main__":
    binary, server = (Path(arg).resolve(strict=True) for arg in sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="obs-mp4-") as directory:
        source, output = (Path(directory) / part for part in ("Quellen", "Ausgaben"))
        source.mkdir()
        output.mkdir()
        clip = test_cli(binary, source, output)
        test_mcp(server, clip, output)
        recheck_video_destination(server, clip, output)
        cancel_video(server, clip, output)
    print("OBS Hybrid MP4, silent MKV, absolute audio selection, faststart, size reports and plan checks passed.")
