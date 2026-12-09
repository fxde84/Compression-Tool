"""Benchmark the three lossless PNG presets with reproducible offline inputs.

Requires Pillow, numpy, pypng and the project's Cargo dependencies (cargo fetch
--locked). Pass the release CLI and an output JSON path. All image exports live
in a fresh temporary directory. The supplied proof sheet was captured by
desktop_windows.py --proof-only --screenshot with generated test images.
"""
import argparse
import hashlib
import json
import os
import platform
import shutil
import statistics
import struct
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

import numpy as np
import PIL
import png
from PIL import Image, ImageDraw, ImageFont, PngImagePlugin

ROOT = Path(__file__).resolve().parents[2]
PRESETS = ("fast", "adaptive", "thorough")
GROUPS = ("icons", "screenshots", "photos")
PHOTOS = {
    "parrots": ("turbojpeg-1.5.1/examples/parrots.jpg",
                "7807e42caca9fa1d2679ef05f6b19f828996b0959ad47544ad4652604ae895b0"),
    "lake": ("webp-0.3.1/assets/lake.jpg",
             "363f47ad3e6772b9023e9e0bad510ad000dd9866aae3f8d2119b11eb214888c4"),
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def make_icons(folder):
    shutil.copyfile(ROOT / "apps/desktop/src-tauri/icons/icon.png", folder / "app.png")
    arrow = Image.new("RGBA", (64, 64), (15, 30, 45, 0))
    draw = ImageDraw.Draw(arrow)
    draw.ellipse((4, 4, 60, 60), fill=(14, 108, 91, 254), outline=(81, 146, 127, 144), width=3)
    draw.polygon([(14, 28), (32, 28), (32, 18), (49, 33), (32, 48), (32, 37), (14, 37)],
                 fill=(237, 247, 215, 255))
    arrow.save(folder / "arrow.png", compress_level=6)
    y, x = np.indices((256, 256))
    radius = np.hypot(x - 126, y - 126)
    rgba = np.stack(((x + y) % 256, (x * 3) % 256, (y * 2) % 256,
                     np.clip(255 - np.abs(radius - 76) * 6, 0, 255)), axis=2)
    Image.fromarray(rgba.astype("uint8")).save(folder / "glow.png", compress_level=6)
    # Native 16-bit samples with nonzero low bytes, including RGB under zero alpha.
    y, x = np.indices((128, 128))
    alpha = np.where((x - 63) ** 2 + (y - 63) ** 2 < 48 ** 2, (411 * x + 17 * y) % 65536, 0)
    rgba16 = np.stack((x * 313, y * 319, (x + y) * 241, alpha), axis=2).astype("uint16")
    with (folder / "badge16.png").open("wb") as stream:
        png.Writer(128, 128, greyscale=False, alpha=True, bitdepth=16, compression=6).write(
            stream, rgba16.reshape(128, -1))


def make_screens(folder):
    shutil.copyfile(ROOT / "tests/fixtures/pruefbogen-windows.png", folder / "proof-sheet.png")
    font = ImageFont.load_default(size=17)
    grid = Image.new("RGB", (880, 546), "#f6f7fa")
    draw = ImageDraw.Draw(grid)
    draw.rectangle((0, 0, 880, 50), fill="#163445")
    draw.text((25, 16), "Image archive", fill="white", font=font)
    for i in range(13):
        top = 72 + 34 * i
        draw.rectangle((18, top, 860, top + 32), fill="#ffffff" if i % 2 == 0 else "#edf2f4")
        for left, text in [(32, f"Photograph {i + 1:02d}.png"), (340, f"{800 + 320*i} px"),
                           (560, f"{172 + 23*i} KB"), (726, "Complete" if i < 10 else "Pending")]:
            draw.text((left, top + 6), text, fill="#293d4b", font=font)
    grid.save(folder / "file-table.png", compress_level=6)
    terminal = Image.new("RGB", (976, 578), "#192228")
    draw = ImageDraw.Draw(terminal)
    draw.rectangle((0, 0, 976, 45), fill="#30414c")
    draw.text((20, 13), "Local encoder  /  run log", font=font, fill="white")
    for i in range(18):
        top = 60 + i * 27
        draw.text((18, top), f"08:{12 + i:02d}:17", fill="#9eb1bd", font=font)
        draw.text((136, top), "VERIFY" if i % 3 else "ENCODE", fill="#85d4b9", font=font)
        draw.text((250, top), f"gallery/motif-{i + 1:03d}.png", fill="#e1e9ed", font=font)
        draw.text((562, top), f"{(17 + i) * 1511:>6} bytes", fill="#edc297", font=font)
    terminal.save(folder / "terminal.png", compress_level=6)


def make_photos(folder):
    shutil.copyfile(ROOT / "tests/fixtures/avif-astronaut.png", folder / "astronaut.png")
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/src"
    for name, (relative, expected) in PHOTOS.items():
        path = next((p for p in cargo.glob("*/" + relative) if sha(p.read_bytes()) == expected), None)
        if path is None:
            raise RuntimeError(f"Missing pinned photo {relative}. Run cargo fetch --locked.")
        with Image.open(path) as original:
            image = original.convert("RGB")
            image.thumbnail((1280, 1280), Image.Resampling.LANCZOS)
            profile = image.info.get("icc_profile")
            image.info.clear()
            tags = PngImagePlugin.PngInfo()
            tags.add_text("Subject", name)
            image.save(folder / (name + ".png"), compress_level=6, pnginfo=tags, icc_profile=profile)


def raster(path):
    data = path.read_bytes()
    chunks, preserved = [], []
    offset = 8
    while offset < len(data):
        length, kind = struct.unpack_from(">I4s", data, offset)
        chunk = data[offset:offset + 12 + length]
        # Check sBIT separately; PyPNG otherwise discards stored low bits when expanding RGBA.
        if kind != b"sBIT":
            chunks.append(chunk)
        if kind[0] & 32 and kind != b"tRNS":
            preserved.append(chunk)
        offset += len(chunk)
    reader = png.Reader(bytes=data[:8] + b"".join(chunks))
    width, height, rows, info = reader.asRGBA()
    samples = np.empty((height, width, 4), dtype="<u2")
    scale = 65535 // ((1 << info["bitdepth"]) - 1)
    for y, row in enumerate(rows):
        samples[y] = np.asarray(row, dtype="uint16").reshape(width, 4) * scale
    return samples, preserved


def bench(cli, root, repetitions, catalog_icons):
    sources = root / "sources"
    for group in GROUPS:
        (sources / group).mkdir(parents=True)
    make_icons(sources / "icons")
    if catalog_icons:
        names = ("navigation/einstellungen__mint.png", "gaming/schwert__rose.png",
                 "livestreaming/abonnent__lavendel.png")
        for index, name in enumerate(names, 1):
            shutil.copyfile(catalog_icons / name, sources / "icons" / f"catalog-{index}.png")
    make_screens(sources / "screenshots")
    make_photos(sources / "photos")
    recipes = {}
    for preset in PRESETS:
        recipes[preset] = root / (preset + ".json")
        recipes[preset].write_text(json.dumps({"schema_version": 1, "outputs": [{"preset": preset}]}),
                                   encoding="utf-8")
    measured = {group: {p: [] for p in PRESETS} for group in GROUPS}
    inputs = {g: sorted((sources / g).glob("*.png")) for g in GROUPS}
    hashes = {}
    # Serial runs in fresh output directories. Rotate presets and groups to balance order effects.
    for run in range(-1, repetitions):
        for i in range(len(GROUPS)):
            group = GROUPS[(i + max(run, 0)) % len(GROUPS)]
            for j in range(len(PRESETS)):
                preset = PRESETS[(j + max(run, 0)) % len(PRESETS)]
                output = root / "results" / str(run) / group / preset
                args = [cli, "run", "--recipe", recipes[preset], "--input", sources / group,
                        "--output", output, "--threads", "1", "--ram-mib", "1024"]
                start = time.perf_counter_ns()
                proc = subprocess.run(args, capture_output=True)
                seconds = (time.perf_counter_ns() - start) / 1e9
                if proc.returncode:
                    raise RuntimeError(proc.stderr.decode(errors="replace") + proc.stdout.decode(errors="replace"))
                report = json.loads(proc.stdout)
                if report["status"] != "completed" or len(report["outputs"]) != len(inputs[group]):
                    raise ValueError(f"Incomplete {group}/{preset} export: {report['status']}")
                for row in report["outputs"]:
                    name = Path(row["plan"]["source"]).name
                    path = output / name
                    if (not row["verified"] or Path(row["plan"]["destination"]) != path
                            or row["output_bytes"] != path.stat().st_size):
                        raise ValueError(f"Unverified or unexpected output: {name}")
                    key = (group, preset, name)
                    digest = sha(path.read_bytes())
                    if hashes.setdefault(key, digest) != digest:
                        raise ValueError(f"Output changed across repeats: {key}")
                if run >= 0:
                    measured[group][preset].append(seconds)
    # Verify after all time measurements. Each repeated run was checked against the exact output hash.
    groups = {}
    for group in GROUPS:
        files = []
        for source in inputs[group]:
            ref, metadata = raster(source)
            alpha = ref[:, :, 3]
            outputs = {}
            for preset in PRESETS:
                path = root / "results/0" / group / preset / source.name
                actual, chunks = raster(path)
                if not np.array_equal(actual, ref) or chunks != metadata:
                    raise ValueError(f"Pixels or ancillary metadata changed: {group}/{preset}/{source.name}")
                with path.open("rb") as encoded:
                    header = encoded.read(26)
                outputs[preset] = {"bytes": path.stat().st_size, "sha256": hashes[group, preset, source.name],
                                   "png_bit_depth": header[24], "png_color_type": header[25]}
            if outputs["adaptive"]["bytes"] > outputs["fast"]["bytes"]:
                raise ValueError(f"Adaptive discarded a smaller fast candidate: {source.name}")
            data = source.read_bytes()
            files.append({"file": source.name, "width": ref.shape[1], "height": ref.shape[0],
                          "source_bit_depth": data[24], "source_bytes": len(data), "source_sha256": sha(data),
                          "rgba16le_sha256": sha(ref.tobytes()), "rgba_equal_all_presets": True,
                          "transparent_pixels_with_nonzero_rgb": int(((alpha == 0) & ref[:, :, :3].any(axis=2)).sum()),
                          "partial_alpha_pixels": int(((alpha > 0) & (alpha < 65535)).sum()),
                          "ancillary_chunks_equal": [c[4:8].decode("ascii") for c in metadata],
                          "outputs": outputs})
        metrics = {}
        for preset, durations in measured[group].items():
            metrics[preset] = {"median_seconds": statistics.median(durations), "seconds": durations,
                               "bytes": sum(f["outputs"][preset]["bytes"] for f in files)}
        groups[group] = {"inputs": len(files), "input_bytes": sum(f["source_bytes"] for f in files),
                         "presets": metrics, "files": files}
    return groups


def cpu_model():
    if sys.platform == "win32":
        import winreg
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as key:
            return winreg.QueryValueEx(key, "ProcessorNameString")[0].strip()
    if Path("/proc/cpuinfo").exists():
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.partition(":")[2].strip()
    return platform.processor()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output_json", type=Path)
    parser.add_argument("--repetitions", type=int, default=6, help="Positive multiple of three.")
    parser.add_argument("--catalog-icons", type=Path, help="Optional original Soft Pastell r002 PNG-512 tree.")
    args = parser.parse_args()
    if args.repetitions < 3 or args.repetitions % 3:
        parser.error("--repetitions must be a positive multiple of three")
    cli = args.cli.resolve()
    with tempfile.TemporaryDirectory(prefix="adaptive-png-") as directory:
        groups = bench(cli, Path(directory).resolve(), args.repetitions, args.catalog_icons)
    result = {
        "timestamp_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "platform": platform.platform(), "cpu": cpu_model(), "logical_cpus": os.cpu_count(),
        "versions": {"python": platform.python_version(), "pillow": PIL.__version__,
                     "pypng": png.__version__, "numpy": np.__version__, "cli_sha256": sha(cli.read_bytes())},
        "method": {"threads": 1, "ram_mib": 1024, "repetitions": args.repetitions,
                   "warmup": "One unmeasured run per group and preset; OS filesystem cache not flushed.",
                   "time": "Whole CLI process per group including planning, reading, encoding, verification and writing.",
                   "size": "Actual final PNG file lengths, identical hashes on all repeats.",
                   "pixels": "PyPNG expands palette/tRNS to RGBA without compositing or sBIT truncation. Compare all four channels at native precision normalized to 16 bits, including hidden RGB.",
                   "metadata": "Compare ordered ancillary chunk bytes including CRC; tRNS is compared as decoded alpha."},
        "sources": {"icons": ["One original desktop app icon and three generated reference icons including RGBA16."]
                             + (["Three unmodified 512 px RGBA masters from Soft Pastell r002."] if args.catalog_icons else []),
                    "screenshots": "Original Windows test proof sheet plus two generated sample UI layouts (table, terminal).",
                    "photos": ["tests/fixtures/avif-astronaut.png (NASA/scikit-image)",
                               *[f"{path} (JPEG SHA-256 {digest})" for path, digest in PHOTOS.values()]]},
        "groups": groups,
    }
    args.output_json.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for group, values in groups.items():
        print(group, [(p, v["bytes"], round(v["median_seconds"], 3)) for p, v in values["presets"].items()])


if __name__ == "__main__":
    main()
