"""Check Lanczos3 using a double-precision windowed-sinc oracle (no native resize library)."""
import math
import struct
import sys
import tempfile
import zlib
from pathlib import Path

import png
from PIL import Image

from icc_resize_cli import make_profile, png_source
from png_cli import chunk
from resize_cli import invoke, job, target, write_json


def sinc(x):
    return 1.0 if x == 0 else math.sin(math.pi * x) / (math.pi * x)


def weights(src, dst, x):
    scale = src / dst
    center = (x + .5) * scale - .5
    offsets = [(u - center) / max(scale, 1) for u in range(src)]
    taps = [sinc(t) * sinc(t / 3) if abs(t) < 3 else 0 for t in offsets]
    total = sum(taps)
    return [t / total for t in taps]


def light(v, gamma):
    if gamma is not None:
        return v ** gamma
    return v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4


def code(v, gamma):
    v = min(1., max(0., v))
    if gamma is not None:
        return v ** (1 / gamma)
    return 12.92 * v if v <= .0031308 else 1.055 * v ** (1 / 2.4) - .055


def reference(pixels, width, max_sample, gammas):
    output = []
    raw_coverage = []
    for x in range(width):
        coeff = weights(len(pixels), width, x)
        coverage = sum(p[3] * w for p, w in zip(pixels, coeff))
        raw_coverage.append(coverage)
        a = min(max_sample, max(0, round(coverage)))
        channels = []
        for i, gamma in enumerate(gammas):
            premul = sum(w * p[3] * light(p[i] / max_sample, gamma) for p, w in zip(pixels, coeff))
            channels.append(round(max_sample * code(premul / coverage, gamma)) if a else 0)
        output.append((*channels, a))
    return output, raw_coverage


def write_source(path, pixels, depth, metadata):
    with path.open("wb") as file:
        png.Writer(len(pixels), 1, bitdepth=depth, alpha=True, greyscale=False).write(
            file, [[v for pixel in pixels for v in pixel]])
    if metadata:
        data = path.read_bytes()
        path.write_bytes(data[:33] + metadata + data[33:])


def decode(path, depth):
    w, h, rows, info = png.Reader(filename=str(path)).read()
    assert h == 1 and info["bitdepth"] == depth and info["alpha"] and not info["greyscale"]
    row, = rows
    return [tuple(row[4 * i:4 * i + 4]) for i in range(w)]


def check_samples(binary, root):
    profile, icc_gammas = make_profile(private_tag=b"sample")
    icc = chunk(b"iCCP", b"Reference\0\0" + zlib.compress(profile))
    srgb = chunk(b"sRGB", b"\x00")
    gamma = chunk(b"gAMA", struct.pack(">I", 62500))
    cases = []
    outputs = []
    for depth in (8, 16):
        m = 2 ** depth - 1
        # A non-integer ratio and phase probe the kernel, border normalization and alpha weighting.
        values = [(m * (22 + (i * 3) % 46) // 100, m * (70 - i % 45) // 100,
                   m * (10 + (i * 7) % 75) // 100, m * (55 + (i * 11) % 39) // 100) for i in range(37)]
        for tag, metadata, curves in (("srgb", srgb, (None,) * 3), ("gamma", gamma, (1.6,) * 3),
                                      ("icc", icc, icc_gammas)):
            families = [("gradient", values, 14)]
            # Raw Lanczos alpha dips below 0 and exceeds the maximum either side of this edge.
            if tag in ("srgb", "icc"):
                edge = [(m, 0, m, 0)] * 16 + [(m, 0, 0, m)] * 16
                families.extend([("edge", edge, 16), ("hidden", [(0, m, m, 0)] * 16 + edge[16:], 16)])
            if depth == 16:
                # All RGB high bytes are constant; detail and very low coverage live in the lower bits.
                low = [(0x1200 + i * 5, 0x5400 + 181 - i * 3, 0x2400 + i, 3) for i in range(31)]
                families.append(("low", low, 11))
            for kind, pixels, width in families:
                name = f"{tag}-{kind}-{depth}"
                src, dst = root / (name + ".png"), root / (name + "-out.png")
                write_source(src, pixels, depth, metadata)
                outputs.append((src.name, [target(dst.name, "width", width=width, resampling="lanczos3")]))
                cases.append((name, tag, kind, pixels, width, depth, curves, dst))
    recipe = root / "samples.json"
    write_json(recipe, job(*outputs))
    plan = invoke(binary, "plan", "--job", recipe)
    assert all(p["resize"]["settings"]["resampling"] == "lanczos3" for group in plan["inputs"] for p in group["outputs"])
    write_json(root / "plan.json", plan)
    report = invoke(binary, "run", "--plan", root / "plan.json")
    assert report["status"] == "completed" and all(row["verified"] for row in report["outputs"])
    edges = {}
    for name, tag, kind, original, width, depth, curves, dest in cases:
        actual = decode(dest, depth)
        with Image.open(dest) as image:
            if tag == "icc":
                assert image.info["icc_profile"] == profile
            elif tag == "gamma":
                assert image.info["gamma"] == .625 and "srgb" not in image.info
        m = 2 ** depth - 1
        expected, raw = reference(original, width, m, curves)
        assert len(actual) == width
        for i, (pixel, want) in enumerate(zip(actual, expected)):
            # The high-precision oracle allows one output unit for float and profile rounding.
            assert max(abs(p - q) for p, q in zip(pixel, want)) <= 1, (name, i, pixel, want)
            if not want[3]:
                assert pixel == (0, 0, 0, 0)
        if kind in ("edge", "hidden"):
            assert min(raw) < -1 and max(raw) > m + 1
            assert all(p[3] == m for p, a in zip(actual, raw) if a > m)
            if kind == "edge":
                edges[tag, depth] = actual
            else:
                assert actual == edges[tag, depth]
        if kind == "low":
            assert all(p[3] == 3 for p in actual) and len({p[0] for p in actual}) == width


def chart_check(binary, root):
    # The published prototype also uses this chart. Stripe centers isolate horizontal sampling;
    # transposition exercises the other axis in the real separable implementation.
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "benchmarks"))
    from lanczos64 import chart
    pattern = chart()
    pattern.save(root / "chart.png")
    pattern.transpose(Image.Transpose.TRANSPOSE).save(root / "chart-y.png")
    settings = root / "chart.json"
    write_json(settings, job(*[(src + ".png", [target(src + "-out.png", "width", width=64, resampling="lanczos3")])
                               for src in ("chart", "chart-y")]))
    invoke(binary, "run", "--job", settings)
    for src, transposed in (("chart", False), ("chart-y", True)):
        with Image.open(root / (src + "-out.png")) as img:
            result = img.transpose(Image.Transpose.TRANSPOSE) if transposed else img
            for y in (16, 31):
                row = [pattern.getpixel((x, y * 8 + 4)) for x in range(pattern.width)]
                oracle, _ = reference(row, 64, 255, (None,) * 3)
                levels = [result.getpixel((x, y))[0] for x in range(16, 48)]
                assert max(abs(v - p[0]) for v, p in zip(levels, oracle[16:48])) <= 1
                if y == 16:
                    assert min(levels) < 80 and max(levels) > 176
                else:
                    assert max(levels) - min(levels) > 80


def two_dimensional_edges(binary, root):
    # Negative lobes can fall outside the legal sample range after one axis and back
    # inside it after the other. Sum the full 2D kernel before any clamp or rounding.
    sw, sh, dw, dh = 37, 33, 14, 17
    kernels_x = [weights(sw, dw, x) for x in range(dw)]
    kernels_y = [weights(sh, dh, y) for y in range(dh)]
    for label in ("diagonal", "diamond"):
        source = Image.new("RGBA", (sw, sh))
        foreground = []
        for y in range(sh):
            for x in range(sw):
                if label == "diagonal":
                    inside = x * 3 > 4 * y
                    level = 255 if inside else 0
                    p = (level, level, level, 255)
                else:
                    inside = abs(x - 18) + abs(y - 15) < 10
                    p = (181, 63, 218, 255) if inside else (7, 241, 0, 0)
                if inside:
                    foreground.append((x, y))
                source.putpixel((x, y), p)
        name, dest = root / (label + ".png"), root / (label + "-out.png")
        source.save(name)
        settings = root / "2d.json"
        write_json(settings, job((name.name, [
            target(dest.name, "box", width=dw, height=dh, fit="stretch", resampling="lanczos3")])))
        invoke(binary, "run", "--job", settings)
        with Image.open(dest) as result:
            assert result.size == (dw, dh)
            for y, wy in enumerate(kernels_y):
                for x, wx in enumerate(kernels_x):
                    # Constant channel values within each region allow a direct sum over its coverage.
                    coverage = sum(wx[i] * wy[j] for i, j in foreground)
                    if label == "diagonal":
                        gray = round(255 * code(coverage, None))
                        expected = (gray, gray, gray, 255)
                    else:
                        alpha = round(255 * min(1., max(0., coverage)))
                        expected = (181, 63, 218, alpha) if alpha else (0, 0, 0, 0)
                    actual = result.getpixel((x, y))
                    assert max(abs(p - q) for p, q in zip(actual, expected)) <= 1, (label, x, y, actual, expected)


def input_only_icc(binary, root):
    profile, _ = make_profile(lut=True, input_only=True)
    pixels = [(100, 21, 33, 255), (45, 70, 99, 0), (12, 34, 56, 167)]
    src = root / "input-only.png"
    png_source(src, pixels, 8, profile)
    settings = root / "input-only.json"
    write_json(settings, job((src.name, [target("blocked/out.png", "width", width=1, resampling="lanczos3")])))
    assert "Rücktransformation" in invoke(binary, "plan", "--job", settings, code=1)["message"]
    assert not (root / "blocked").exists()
    write_json(settings, job((src.name, [target("identity.png", "width", width=len(pixels), resampling="lanczos3")])))
    invoke(binary, "run", "--job", settings)
    assert decode(root / "identity.png", 8) == pixels
    with Image.open(root / "identity.png") as identity:
        assert identity.info["icc_profile"] == profile


def lut_curve(binary, root):
    profile, _ = make_profile(lut=True)
    # This profile's LUT is linear in its interior, with deliberately different matrix TRCs.
    # A non-symmetric, translucent signal distinguishes Lanczos3 from a two-sample mean.
    pixels = [(30 + (i * 3) % 70, 90 - i * 2, 45 + (i * 7) % 48, 80 + (i * 31) % 170) for i in range(29)]
    source, dest = root / "lut.png", root / "lut-out.png"
    png_source(source, pixels, 8, profile)
    settings = root / "lut.json"
    write_json(settings, job((source.name, [target(dest.name, "width", width=11, resampling="lanczos3")])))
    invoke(binary, "run", "--job", settings)
    expected, _ = reference(pixels, 11, 255, (1.,) * 3)
    actual = decode(dest, 8)
    assert len(actual) == len(expected)
    for i, (p, q) in enumerate(zip(actual, expected)):
        assert max(abs(a - b) for a, b in zip(p, q)) <= 1, (i, p, q)
    with Image.open(dest) as image:
        assert image.info["icc_profile"] == profile


def float_working_limits(binary, root):
    settings = root / "limit.json"
    for source_size, destination_size, error in [
        ((3, 3), (4097, 4097), "Lanczos3-Arbeitspuffer"),
        ((1, 4097), (4097, 1), "Zwischenpuffer"),
    ]:
        source = root / "limit.png"
        Image.new("RGBA", source_size).save(source)
        w, h = destination_size
        out = target("too-large/out.png", "box", width=w, height=h, fit="stretch",
                     allow_upscale=True, resampling="lanczos3")
        write_json(settings, job((source.name, [out])))
        assert error in invoke(binary, "plan", "--job", settings, code=1)["message"]
        assert not (root / "too-large").exists()


if __name__ == "__main__":
    cli = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        check_samples(cli, root)
        chart_check(cli, root)
        two_dimensional_edges(cli, root)
        lut_curve(cli, root)
        input_only_icc(cli, root)
        float_working_limits(cli, root)
    print("Lanczos3 verified against windowed sinc for sRGB, gamma, ICC, RGBA8/16, alpha edges and contrast.")
