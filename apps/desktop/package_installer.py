"""Build the per-user Windows x64 setup from a release build and the pinned FFmpeg archive."""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path

from package_portable import FFMPEG_URL, sha256, stage_ffmpeg
from package_windows import desktop, root, stage_desktop


def package(release, codec_licenses, archive, compiler, output):
    version = json.loads((desktop / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"]
    name = f"FX-Compress-Convert-{version}-Windows-x64-Setup"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as temp:
        staging = Path(temp)
        app = staging / "app"
        stage_desktop(release, codec_licenses, app)
        stage_ffmpeg(archive, app)
        (app / "installed.flag").touch()

        subprocess.run([
            compiler, "/Q", f"/DAppVersion={version}", f"/DStageDir={app}",
            f"/O{staging}", f"/F{name}", desktop / "windows-installer.iss",
        ], check=True)
        setup = staging / (name + ".exe")
        checksum = staging / (setup.name + ".sha256")
        checksum.write_text(f"{sha256(setup)}  {setup.name}\n", encoding="ascii")
        setup.replace(output / setup.name)
        checksum.replace(output / checksum.name)
    print(output / setup.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release-dir", type=Path, default=root / "target/release",
                        help="Directory containing the tested compression-desktop.exe")
    parser.add_argument("--codec-licenses", type=Path, default=root / "target/release/licenses",
                        help="Codec notices from the same revision's CLI build")
    parser.add_argument("--ffmpeg-archive", type=Path, required=True, help=f"Original ZIP from {FFMPEG_URL}")
    parser.add_argument("--iscc", default="ISCC.exe", help="Path to the Inno Setup 6 compiler (tested with 6.7.4)")
    parser.add_argument("--output-dir", type=Path, default=root / "target/installer-windows")
    args = parser.parse_args()
    package(args.release_dir.resolve(), args.codec_licenses.resolve(), args.ffmpeg_archive.resolve(),
            args.iscc, args.output_dir.resolve())
