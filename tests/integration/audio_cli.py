"""Verify audio exports with a generated stereo recording and an independent decode."""

import hashlib
import json
import math
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import wave

from mcp_client import McpClient
from video_cli import FIXTURE as VIDEO_FIXTURE, cli, sizes


def recording(path, seconds=3, rate=44100):
    """Keep distinct tones in the two channels and exercise the low bits of 24-bit PCM."""
    frames = bytearray()
    for i in range(rate):
        for hz in (440, 880):
            sample = round(6_000_000 * math.sin(2 * math.pi * hz * i / rate))
            frames.extend(sample.to_bytes(3, "little", signed=True))
    with wave.open(str(path), "wb") as stream:
        stream.setparams((2, 3, rate, 0, "NONE", "not compressed"))
        for _ in range(seconds):
            stream.writeframesraw(frames)
    return bytes(frames) * seconds


def decode(path, fmt):
    return subprocess.check_output([
        "ffmpeg", "-v", "error", "-nostdin", "-i", path, "-map", "0:a:0", "-f", fmt, "-",
    ])


def check_audio(path, codec, rate=44100):
    info = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", path,
    ]))
    stream, = info["streams"]
    assert stream["codec_name"] == codec, stream
    assert (int(stream["sample_rate"]), stream["channels"]) == (rate, 2), stream
    # Some demuxers include padding and encoder delay in the container duration.
    assert abs(float(info["format"]["duration"]) - 3) <= max(0.1, 2304 / rate), info["format"]
    pcm = decode(path, "s16le")
    assert abs(len(pcm) // 4 - 3 * rate) <= 2048
    samples = list(struct.iter_unpack("<hh", pcm[rate * 4:rate * 8]))
    assert len(samples) == rate
    for ch, hz in enumerate((440, 880)):
        crossings = sum(a[ch] <= 0 < b[ch] for a, b in zip(samples, samples[1:]))
        assert abs(crossings - hz) <= 2, (ch, crossings)


def test_cli(binary, src, out):
    source = src / "Sprache und Musik.wav"
    original_pcm = recording(source)
    original_file = source.read_bytes()
    profiles = cli(binary, "capabilities")["audio"]["profiles"]
    for ext in ("flac", "mp3", "m4a", "opus", "wav"):
        assert profiles[ext]["available"], profiles[ext]
    meta = cli(binary, "audio", "inspect", source)
    assert (meta["codec"], meta["channels"], meta["sample_rate"]) == ("pcm_s24le", 2, 44100)

    saved = out / "plan.json"
    for ext, codec, rate in [("flac", "flac", 44100), ("mp3", "mp3", 44100),
                             ("m4a", "aac", 44100), ("opus", "opus", 48000)]:
        dest = out / f"Export.{ext}"
        options = [] if ext == "flac" else ["--bitrate-kbps", "96"]
        plan = cli(binary, "audio", "plan", source, dest, *options)
        assert plan["kind"] == "audio_export" and not plan["destination_exists"]
        assert plan["bitrate_kbps"] == (None if ext == "flac" else 96)
        saved.write_text(json.dumps(plan), encoding="utf-8")
        report = cli(binary, "run", "--plan", saved)
        sizes(report, source, dest)
        assert report["saved_bytes"] > 0, report
        check_audio(dest, codec, rate)
        assert cli(binary, "audio", "inspect", dest)["codec"] == codec
        if ext == "flac":
            assert decode(dest, "s24le") == original_pcm
            cli(binary, "audio", "run", dest, dest, success=False)

    mp3 = out / "Export.mp3"
    before = mp3.read_bytes()
    assert cli(binary, "audio", "run", source, mp3)["status"] == "skipped_existing"
    assert mp3.read_bytes() == before
    smaller = out / "64 kbps.mp3"
    cli(binary, "audio", "run", source, smaller, "--bitrate-kbps", "64")
    assert smaller.stat().st_size < mp3.stat().st_size
    wav = out / "Bearbeitung.wav"
    sizes(cli(binary, "audio", "run", mp3, wav), mp3, wav)
    assert wav.stat().st_size > mp3.stat().st_size
    assert decode(mp3, "f32le") == decode(wav, "f32le")

    vorbis = src / "Test.ogg"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-i", source, "-c:a", "libvorbis", vorbis],
                   check=True)
    assert cli(binary, "audio", "inspect", vorbis)["codec"] == "vorbis"
    assert source.read_bytes() == original_file
    for filename, options in [("invalid.flac", ["--bitrate-kbps", "128"]),
                              ("invalid.wav", ["--bitrate-kbps", "128"]),
                              ("invalid.mp3", ["--bitrate-kbps", "0"]), ("invalid.zip", [])]:
        invalid = out / filename
        cli(binary, "audio", "run", source, invalid, *options, success=False)
        assert not invalid.exists()
    phone = src / "Telefon.wav"
    recording(phone, rate=8000)
    telephone_mp3 = out / "Telefon.mp3"
    cli(binary, "audio", "plan", phone, telephone_mp3, "--bitrate-kbps", "128", success=False)
    cli(binary, "audio", "run", phone, telephone_mp3, "--bitrate-kbps", "64")
    check_audio(telephone_mp3, "mp3", 8000)
    video = src / "Video.m4a"
    video.write_bytes(VIDEO_FIXTURE.read_bytes())
    cli(binary, "audio", "inspect", video, success=False)
    stale = src / "Geänderte Quelle.wav"
    stale.write_bytes(original_file)
    dest = out / "Veralteter Plan.mp3"
    plan = cli(binary, "audio", "plan", stale, dest)
    assert plan["bitrate_kbps"] == 128
    saved.write_text(json.dumps(plan), encoding="utf-8")
    changed = bytearray(original_file)
    changed[-1] ^= 1
    stale.write_bytes(changed)
    cli(binary, "run", "--plan", saved, success=False)
    assert not dest.exists()
    return source


def wait_for_report(client, job_id):
    key = {"job_id": job_id}
    deadline = time.monotonic() + 30
    while client.call("get_job_status", key)["status"] in ("running", "cancelling"):
        assert time.monotonic() < deadline, "Audio export did not finish in time"
        time.sleep(0.05)
    return client.call("get_report", key)


def test_mcp(server, source, out):
    with McpClient([server, "--source-root", source.parent, "--output-root", out]) as client:
        assert client.call("inspect_audio", {"source": source.name})["channels"] == 2
        request = {"source": source.name, "destination": "Clips/Sprache.opus", "bitrate_kbps": 64}
        try:
            client.call("plan_audio", {**request, "destination": "../Sprache.opus"})
        except RuntimeError:
            pass
        else:
            raise AssertionError("Expected the configured output root to be enforced")
        plan = client.call("plan_audio", request)
        job = client.call("run_job", {"plan_id": plan["plan_id"]})
        result = wait_for_report(client, job["job_id"])
        dest = out / request["destination"]
        assert result["summary"]["kind"] == result["report"]["kind"] == "audio_export"
        sizes(result["report"], source, dest)
        check_audio(dest, "opus", 48000)
        page = client.call("get_report", {"job_id": job["job_id"], "view": "page", "offset": 0, "limit": 1})
        assert page["outputs"] == [result["report"]] and page["next_offset"] is None
        persisted = (out / result["report_file"]["path"]).read_bytes()
        assert json.loads(persisted) == result["report"]
        assert hashlib.sha256(persisted).hexdigest() == result["report_file"]["sha256"]

        long_file = source.with_name("Lange Aufnahme.wav")
        recording(long_file, seconds=45)
        plan = client.call("plan_audio", {"source": long_file.name, "destination": "Abbruch.flac"})
        job = client.call("run_job", {"plan_id": plan["plan_id"]})
        client.call("cancel_job", {"job_id": job["job_id"]})
        assert wait_for_report(client, job["job_id"])["report"]["status"] == "cancelled"
        assert not (out / "Abbruch.flac").exists()


if __name__ == "__main__":
    binary, server = (Path(arg).resolve(strict=True) for arg in sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="audio-export-") as directory:
        src, out = (Path(directory) / part for part in ("Quellen", "Ausgaben"))
        src.mkdir()
        out.mkdir()
        test_mcp(server, test_cli(binary, src, out), out)
    print("Audio CLI and MCP passed: five formats, sample accuracy, stereo, sizes, cancellation and plan checks.")
