"""Prepare the portable Windows x64 download from a release build and the pinned FFmpeg archive."""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

from package_windows import desktop, root, stage_desktop


FFMPEG_BUILD = "ffmpeg-n9.0.2-17-g2a571b6068-win64-lgpl-shared-9.0"
FFMPEG_URL = "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-09-30-13-08/" + FFMPEG_BUILD + ".zip"
FFMPEG_SHA256 = "7157177b8a6cb2174c1650ba8c71b363f2c78cba5330f88c4c02cf5b2b880646"
FFMPEG_FILES = (
    "ffmpeg.exe", "ffprobe.exe", "avcodec-63.dll", "avdevice-63.dll", "avfilter-12.dll",
    "avformat-63.dll", "avutil-61.dll", "swresample-7.dll", "swscale-10.dll",
)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def stage_ffmpeg(archive, dest):
    if sha256(archive) != FFMPEG_SHA256:
        raise ValueError(f"Unerwartete FFmpeg-Prüfsumme. Benötigtes x64-Archiv: {FFMPEG_URL}")
    tools = dest / "tools/ffmpeg"
    tools.mkdir(parents=True)
    notices = dest / "licenses/FFmpeg"
    notices.mkdir()
    with zipfile.ZipFile(archive) as upstream:
        for name in FFMPEG_FILES:
            with upstream.open(f"{FFMPEG_BUILD}/bin/{name}") as source, (tools / name).open("wb") as target:
                shutil.copyfileobj(source, target)
        (notices / "COPYING.LGPLv3").write_bytes(upstream.read(f"{FFMPEG_BUILD}/LICENSE.txt"))
    shutil.copyfile(root / "licenses/ffmpeg/COPYING.GPLv3", notices / "COPYING.GPLv3")

    # Run the staged programs without any FFmpeg installation from the developer's PATH.
    env = dict(os.environ, PATH=str(Path(os.environ["SystemRoot"]) / "System32"))
    build = subprocess.check_output([tools / "ffmpeg.exe", "-version"], cwd=dest, env=env, encoding="utf-8")
    probe = subprocess.check_output([tools / "ffprobe.exe", "-version"], cwd=dest, env=env, encoding="utf-8")
    if probe.splitlines()[0].split()[2] != build.splitlines()[0].split()[2]:
        raise ValueError("FFmpeg und FFprobe melden unterschiedliche Versionen.")
    provenance = (
        "FFmpeg und FFprobe – FFmpeg-Entwickler, Windows-x64-Build von BtbN\n"
        "WinGet: BtbN.FFmpeg.LGPL.Shared.9.0, Version 9.0.2-20260930\n"
        f"Originalarchiv: {FFMPEG_URL}\nSHA-256: {FFMPEG_SHA256}\n"
        "FFmpeg-Quellstand: https://github.com/FFmpeg/FFmpeg/tree/2a571b606854520cf89804d8030c8b328e621689\n"
        "Buildskripte: https://github.com/BtbN/FFmpeg-Builds/tree/6c9aec5fc9a72ec3abedd1fa84db141fa18cf52b\n"
        "Paketlizenz: GNU Lesser General Public License, Version 3.\n"
        "Die Programmdateien und ihre gemeinsam genutzten DLLs wurden unverändert übernommen.\n\n"
    )
    (notices / "Herkunft.txt").write_text(provenance + build, encoding="utf-8")


def package(release, codec_licenses, archive, output):
    version = json.loads((desktop / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"]
    name = f"FX-Compress-Convert-{version}-Windows-x64-portabel"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as temp:
        staging = Path(temp)
        app = staging / name
        stage_desktop(release, codec_licenses, app)
        stage_ffmpeg(archive, app)
        (app / "portable.flag").touch()
        shutil.copyfile(desktop / "portabel-starten.txt", app / "Erste Schritte.txt")
        shutil.copyfile(desktop / "portabel-starten.en.txt", app / "Getting Started.txt")

        bundle = staging / (name + ".zip")
        with zipfile.ZipFile(bundle, "w", compression=zipfile.ZIP_DEFLATED, strict_timestamps=False) as zipped:
            for file in sorted(app.rglob("*")):
                if file.is_file():
                    zipped.write(file, file.relative_to(staging).as_posix())
        checksum = bundle.with_suffix(".zip.sha256")
        checksum.write_text(f"{sha256(bundle)}  {bundle.name}\n", encoding="ascii")
        bundle.replace(output / bundle.name)
        checksum.replace(output / checksum.name)
    print(output / bundle.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release-dir", type=Path, default=root / "target/release",
                        help="Directory containing the tested compression-desktop.exe")
    parser.add_argument("--codec-licenses", type=Path, default=root / "target/release/licenses",
                        help="Codec notices from the same revision's CLI build (see Build und Abnahme)")
    parser.add_argument("--ffmpeg-archive", type=Path, required=True, help=f"Original ZIP from {FFMPEG_URL}")
    parser.add_argument("--output-dir", type=Path, default=root / "target/portable-windows")
    args = parser.parse_args()
    package(args.release_dir.resolve(), args.codec_licenses.resolve(), args.ffmpeg_archive.resolve(), args.output_dir.resolve())
