"""Probe web exports from synthetic MKV and fragmented MP4 with two audio tracks.

Run with Python 3 and ffmpeg/ffprobe on PATH. The fragmented MP4 is a test
fixture for the demuxer. Actual OBS Hybrid MP4 requires a separate recording.
"""

import hashlib
import json
from pathlib import Path
import struct
import subprocess
from tempfile import TemporaryDirectory


def ffmpeg(*args):
    return subprocess.check_output(["ffmpeg", "-nostdin", "-hide_banner", "-v", "error", *args])


def inspect(path):
    return json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_format", "-show_streams", "-of", "json", path,
    ]))


def verify(condition, detail):
    if not condition:
        raise ValueError(detail)


def make_sources(folder, h264):
    mkv = folder / "source.mkv"
    fragmented = folder / "fragmented.mp4"
    ffmpeg(
        "-f", "lavfi", "-i", "testsrc2=size=480x270:rate=30",
        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000",
        "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=48000",
        "-map", "0:v:0", "-map", "1:a:0", "-map", "2:a:0",
        "-t", "4", "-c:v", h264, "-b:v", "2000k", "-g", "30",
        "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "96k", mkv,
    )
    ffmpeg("-i", mkv, "-map", "0", "-c", "copy", "-movflags", "+frag_keyframe+empty_moov",
           fragmented)
    return mkv, fragmented


def tone_frequency(path, track):
    # Measure one second well inside the clip to avoid codec startup delay.
    pcm = ffmpeg("-i", path, "-map", f"0:a:{track}", "-ss", "1", "-t", "1",
                 "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1")
    samples = [sample for sample, in struct.iter_unpack("<h", pcm)]
    verify(len(samples) == 8000, f"{path.name}: incomplete audio sample")
    return sum(left <= 0 < right for left, right in zip(samples, samples[1:]))


def verify_export(path, video_codec, audio_codec, expected_hz):
    metadata = inspect(path)
    streams = metadata["streams"]
    verify([s["codec_name"] for s in streams] == [video_codec, audio_codec],
           f"{path.name}: unexpected streams")
    verify((streams[0]["width"], streams[0]["height"]) == (480, 270),
           f"{path.name}: changed dimensions")
    duration = float(metadata["format"]["duration"])
    verify(abs(duration - 4.0) < 0.1, f"{path.name}: duration {duration}")
    hz = tone_frequency(path, 0)
    verify(abs(hz - expected_hz) <= 3, f"{path.name}: selected audio is {hz} Hz")
    print(f"  {path.name}: {path.stat().st_size} B, 480x270, {duration:.3f} s, {hz} Hz")


def main():
    print(subprocess.check_output(["ffmpeg", "-version"], text=True).splitlines()[0])
    encoders = {line.split()[1] for line in ffmpeg("-encoders").decode().splitlines()
                if len(line.split()) >= 2}
    h264 = next((name for name in ("libx264", "libopenh264") if name in encoders), None)
    if h264 is None:
        raise SystemExit("Install FFmpeg with libx264 or libopenh264.")
    missing = {"aac", "libvpx-vp9", "libopus"} - encoders
    if missing:
        raise SystemExit("Missing FFmpeg encoders: " + ", ".join(sorted(missing)))
    print(f"H.264 encoder: {h264}")
    with TemporaryDirectory(prefix="compression-web-video-") as directory:
        folder = Path(directory)
        sources = make_sources(folder, h264)
        fingerprints = {p: hashlib.sha256(p.read_bytes()).digest() for p in sources}
        for source in sources:
            print(f"{source.name}: {source.stat().st_size} B")
            for track, hz in enumerate((440, 880)):
                verify(abs(tone_frequency(source, track) - hz) <= 3,
                       f"{source.name}: invalid reference track {track}")
            mp4 = folder / f"{source.stem}-web.mp4"
            ffmpeg("-i", source, "-map", "0:v:0", "-map", "0:a:1", "-c:v", h264, "-b:v",
                   "450k", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "80k",
                   "-movflags", "+faststart", mp4)
            verify_export(mp4, "h264", "aac", 880)
            webm = folder / f"{source.stem}-web.webm"
            ffmpeg("-i", source, "-map", "0:v:0", "-map", "0:a:0", "-c:v", "libvpx-vp9",
                   "-crf", "36", "-b:v", "0", "-cpu-used", "5", "-c:a", "libopus",
                   "-b:a", "64k", webm)
            verify_export(webm, "vp9", "opus", 440)
        for source, fingerprint in fingerprints.items():
            verify(hashlib.sha256(source.read_bytes()).digest() == fingerprint,
                   f"{source.name}: source modified")


if __name__ == "__main__":
    main()
