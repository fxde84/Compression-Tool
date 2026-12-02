"""Compare direct 512→64 resampling on a synthetic RGBA8 chart (requires Pillow).

Build the release CLI first. Run this from the repository root, for example:
    python tests/benchmarks/lanczos64.py target/release/compression-tool.exe

The script compiles lanczos64.rs against the existing CLI build's fast_image_resize
library. --rlib selects an explicit build. --out keeps the synthetic example PNGs.
"""
import argparse
import json
import os
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageStat


def chart():
    image = Image.new("RGBA", (512, 512), (255, 0, 255, 0))
    draw = ImageDraw.Draw(image)
    draw.rounded_rectangle((40, 40, 471, 471), 55, fill=(56, 68, 84, 255))
    draw.rectangle((64, 80, 255, 185), fill=(80, 80, 80))
    draw.rectangle((256, 80, 447, 185), fill=(176, 176, 176))
    for x in range(64, 448, 8):
        level = (48, 208)[((x - 64) // 8) % 2]
        draw.rectangle((x, 208, x + 7, 303), fill=(level, level, level))
    draw.ellipse((77, 337, 182, 445), fill=(92, 178, 183, 255))
    draw.ellipse((91, 351, 168, 431), fill=(255, 0, 255, 0))
    for i, width in enumerate((2, 4, 8, 12)):
        draw.line((210 + i * 44, 428, 258 + i * 44, 343), (255, 231, 153), width=width)
    return image


def native_filters(probe, work, source):
    (work / "input.rgba").write_bytes(source.tobytes())
    subprocess.run([probe, work], check=True)
    return {name: Image.frombytes("RGBA", (64, 64), (work / (name + ".rgba")).read_bytes())
            for name in ("bilinear", "lanczos3")}


def measure(image, reference):
    differences = []
    for color in ("black", "white"):
        base = Image.new("RGBA", image.size, color)
        first, second = [Image.alpha_composite(base, item).convert("RGB") for item in (image, reference)]
        differences.append(ImageChops.difference(first, second))
    red = image.getchannel("R")
    return {"stripe_range": red.crop((16, 31, 48, 32)).getextrema(),
            "step_range": red.crop((16, 16, 48, 17)).getextrema(),
            "mean_rgb_error_vs_pillow_black_and_white": round(sum(sum(ImageStat.Stat(d).mean) for d in differences) / 6, 4)}


def run(cli, rlib, out, work):
    probe = work / ("filter.exe" if os.name == "nt" else "filter")
    subprocess.run(["rustc", "--edition", "2024", "-C", "opt-level=1", "-C", "panic=abort",
                    Path(__file__).with_suffix(".rs").resolve(), "--extern", f"fast_image_resize={rlib}",
                    "-L", f"dependency={rlib.parent}", "-o", probe], check=True)
    source = chart()
    source.save(work / "chart.png")
    recipe = {"schema_version": 1, "outputs": [{"folder": mode, "resize": {
        "size": {"mode": "width", "width": 64}, "resampling": mode}} for mode in ("smooth", "lanczos3")]}
    settings = work / "recipe.json"
    settings.write_text(json.dumps(recipe), encoding="utf-8")
    export = work / "cli"
    result = subprocess.run([cli, "run", "--recipe", settings, "--file", work / "chart.png", "--output", export],
                            capture_output=True, encoding="utf-8")
    assert result.returncode == 0, (result.stdout, result.stderr)
    images = native_filters(probe, work, source)
    with Image.open(export / "smooth/chart.png") as actual:
        assert actual.convert("RGBA").tobytes() == images["bilinear"].tobytes()
    alpha_zero = source.getchannel("A").point(lambda x: 255 if x == 0 else 0)
    alt = source.copy()
    alt.paste((12, 223, 27, 0), (0, 0, *source.size), alpha_zero)
    alternate = native_filters(probe, work, alt)
    assert all(alternate[k].tobytes() == v.tobytes() for k, v in images.items())
    reference = source.resize((64, 64), Image.Resampling.LANCZOS)
    assert reference.tobytes() == alt.resize((64, 64), Image.Resampling.LANCZOS).tobytes()
    images["prototype_lanczos3"] = images.pop("lanczos3")
    with Image.open(export / "lanczos3/chart.png") as actual:
        images["lanczos3"] = actual.convert("RGBA")
    images["pillow_lanczos"] = reference
    print(json.dumps({"pillow": Image.__version__, "hidden_rgb_changed": alpha_zero.histogram()[255],
                      "filters": {k: measure(v, reference) for k, v in images.items()}}, indent=2))
    if out:
        out.mkdir(parents=True, exist_ok=False)
        source.save(out / "master.png")
        for key, image in images.items():
            image.save(out / (key + ".png"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--rlib", type=Path)
    parser.add_argument("--out", type=Path, help="New directory for example PNGs")
    args = parser.parse_args()
    cli = args.cli.resolve()
    rlib = args.rlib
    if rlib is None:
        builds = list((cli.parent / "deps").glob("libfast_image_resize-*.rlib"))
        if not builds:
            parser.error("Build the release CLI or pass --rlib.")
        rlib = max(builds, key=lambda p: p.stat().st_mtime_ns)
    with tempfile.TemporaryDirectory() as temp:
        run(cli, rlib.resolve(), args.out, Path(temp).resolve())


if __name__ == "__main__":
    main()
