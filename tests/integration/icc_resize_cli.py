"""Generate ICC profiles and independently check filtered samples in their native encoding."""

import io
import itertools
import struct
import sys
import tempfile
import zlib
from pathlib import Path

import png
from PIL import Image, ImageCms

from png_cli import chunk
from resize_cli import invoke, job, target, write_json
from resize16_cli import solid_rgba16


def fixed(values):
    return b"".join(struct.pack(">i", round(n * 65536)) for n in values)


def make_profile(gray=False, lut=False, input_only=False, *, private_tag=None):
    # Self-contained D50 matrix/shaper reference with channel-specific transfer
    # functions and primaries wider than sRGB. Fixed creation date and tag order.
    white = (0.9642, 1.0, 0.8249)
    header = bytearray(128)
    header[8:12] = bytes.fromhex("02400000" if lut else "04300000")
    header[12:24] = b"mntr" + (b"GRAY" if gray else b"RGB ") + b"XYZ "
    header[24:36] = struct.pack(">6H", 2026, 1, 1, 0, 0, 0)
    header[36:40] = b"acsp"
    header[68:80] = fixed(white)
    text = "Compression Tool reference".encode("utf-16-be")
    desc = b"mluc" + bytes(4) + struct.pack(">II4sII", 1, 12, b"enUS", len(text), 28) + text
    tags = {b"desc": desc, b"cprt": desc, b"wtpt": b"XYZ " + bytes(4) + fixed(white)}
    gammas = (2.0,) if gray else (1.0, 1.75, 2.25)
    for name, gamma in zip((b"kTRC",) if gray else (b"rTRC", b"gTRC", b"bTRC"), gammas):
        tags[name] = b"curv" + bytes(4) + struct.pack(">IH", 1, int(256 * gamma))
    if not gray:
        for name, xyz in zip((b"rXYZ", b"gXYZ", b"bXYZ"),
                             ((0.6, 0.28, 0.0), (0.22, 0.65, 0.04), (0.1442, 0.07, 0.7849))):
            tags[name] = b"XYZ " + bytes(4) + fixed(xyz)
    if not gray or private_tag is not None:
        # The default RGB reference spans two JPEG APP2 segments.
        tags[b"tst0"] = b"data" + (bytes(70000) if private_tag is None else private_tag)
    if lut:
        # v2 fallback tables have priority over the deliberately different TRCs.
        label = b"Linear XYZ reference\0"
        tags[b"desc"] = b"desc" + bytes(4) + struct.pack(">I", len(label)) + label + bytes(78)
        tags[b"cprt"] = b"text" + bytes(4) + label
        for sig in (b"A2B0", b"B2A0"):
            grid = 9
            tables = b"mft2" + bytes(4) + bytes((3, 3, grid, 0)) + fixed((1, 0, 0, 0, 1, 0, 0, 0, 1))
            endpoints = struct.pack(">HH", 0, 65535) * 3
            tables += struct.pack(">HH", 2, 2) + endpoints
            values = bytearray()
            for point in itertools.product(range(grid), repeat=3):
                for step, white_value in zip(point, white):
                    factor = white_value * 32768 / 65535
                    scaled = step / (grid - 1) * (factor if sig == b"A2B0" else 1 / factor)
                    values.extend(struct.pack(">H", round(min(scaled, 1) * 65535)))
            tags[sig] = tables + values + endpoints
        if input_only:
            header[12:16] = b"scnr"
            for sig in (b"B2A0", b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC"):
                del tags[sig]
    table = bytearray(struct.pack(">I", len(tags)))
    body = bytearray()
    start = 132 + 12 * len(tags)
    for signature, payload in tags.items():
        table.extend(struct.pack(">4sII", signature, start + len(body), len(payload)))
        body.extend(payload + bytes(-len(payload) % 4))
    header[:4] = struct.pack(">I", start + len(body))
    return bytes(header + table + body), gammas


def png_source(path, pixels, depth, profile, gray=False, alpha=True):
    samples = [v for pixel in pixels for v in pixel]
    raw = bytes(samples) if depth == 8 else struct.pack(f">{len(samples)}H", *samples)
    color = (0 if gray else 2) + (4 if alpha else 0)
    header = struct.pack(">IIBBBBB", len(pixels), 1, depth, color, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
                     + chunk(b"iCCP", b"Reference\0\0" + zlib.compress(profile))
                     + chunk(b"IDAT", zlib.compress(b"\0" + raw)) + chunk(b"IEND", b""))


def check_png(binary, root, gray, depth):
    profile, gammas = make_profile(gray)
    source = root / "source.png"
    maximum = (1 << depth) - 1
    for n, (a, b) in enumerate(((maximum, maximum), (33, 157), (0, 2), (0, 0))):
        left = (maximum, 1, maximum // 8)[:len(gammas)] + (a,)
        color = (maximum, 1, 1) if n == 2 else (maximum // 5 + 3, maximum - 39, maximum // 2 + 13)
        right = color[:len(gammas)] + (b,)
        png_source(source, [left, right], depth, profile, gray)
        before = source.read_bytes()
        prefix = f"{gray}-{depth}-{n}"
        mean, double = root / f"{prefix}-mean.png", root / f"{prefix}-double.png"
        recipe, saved = root / "job.json", root / "plan.json"
        write_json(recipe, job((source.name, [target(mean.name, "width", width=1),
            target(double.name, "width", width=4, allow_upscale=True, resampling="nearest")])))
        plan = invoke(binary, "plan", "--job", recipe)
        assert all(p["resize"]["icc_action"] == "preserve" for p in plan["inputs"][0]["outputs"])
        write_json(saved, plan)
        result = invoke(binary, "run", "--plan", saved)
        assert source.read_bytes() == before
        for entry, path in zip(result["outputs"], (mean, double), strict=True):
            assert entry["verified"] and entry["resize_result"]["output_bit_depth"] == depth
            with Image.open(path) as image:
                assert image.info["icc_profile"] == profile and "srgb" not in image.info
            width, height, rows, info = png.Reader(bytes=path.read_bytes()).read()
            assert (info["bitdepth"], info["greyscale"], info["alpha"]) == (depth, gray, True)
            pixels = [list(row) for row in rows]
            if path == double:
                assert (width, height) == (4, 2) and pixels == [list(left * 2 + right * 2)] * 2
            else:
                assert (width, height) == (1, 1)
                pixel = pixels[0]
                assert pixel[-1] == (a + b + 1) // 2
                if (a, b) == (0, 2):
                    assert tuple(pixel[:-1]) == right[:-1]
                for c, gamma in enumerate(gammas):
                    # The linear primary matrix cancels on returning to the same
                    # profile. This oracle needs only its known transfer curves.
                    light = ((left[c] / maximum) ** gamma * a + (right[c] / maximum) ** gamma * b) / (a + b) if a + b else 0
                    expected = round(maximum * light ** (1 / gamma))
                    assert abs(pixel[c] - expected) <= 1, (prefix, c, pixel, expected)


def check_lut(binary, root):
    profile, _ = make_profile(lut=True)
    source, dest, recipe = root / "lut.png", root / "lut-out.png", root / "lut.json"
    png_source(source, [(20, 30, 10, 255), (84, 140, 122, 255)], 8, profile)
    write_json(recipe, job((source.name, [target(dest.name, "width", width=1)])))
    invoke(binary, "run", "--job", recipe)
    with Image.open(dest) as result:
        assert result.info["icc_profile"] == profile
        pixel = result.getpixel((0, 0))
        assert pixel[3] == 255 and max(abs(x-y) for x,y in zip(pixel[:3], (52,85,66))) <= 1, pixel
    input_only, _ = make_profile(lut=True, input_only=True)
    png_source(source, [(20, 30, 10, 255), (84, 140, 122, 255)], 8, input_only)
    assert "Rücktransformation" in invoke(binary, "plan", "--job", recipe, code=1)["message"]
    dest = root / "input-only-nearest.png"
    write_json(recipe, job((source.name, [target(dest.name, "width", width=1, resampling="nearest")])))
    invoke(binary, "run", "--job", recipe)
    with Image.open(dest) as result:
        assert result.info["icc_profile"] == input_only and result.getpixel((0, 0)) == (84, 140, 122, 255)


def check_large_export(binary, root):
    profile, _ = make_profile()
    source, dest, recipe = root / "large.png", root / "preview.png", root / "large.json"
    sample = (60003, 51, 31, 3)
    solid_rgba16(source, 4000, 4000, sample, chunk(b"iCCP", b"Wide gamut\0\0" + zlib.compress(profile)))
    write_json(recipe, job((source.name, [target(dest.name, "width", width=125)])))
    report = invoke(binary, "run", "--job", recipe)["outputs"][0]
    assert report["verified"] and report["resize_result"]["output_bit_depth"] == 16
    w, h, rows, info = png.Reader(bytes=dest.read_bytes()).read()
    assert (w, h, info["bitdepth"], info["alpha"]) == (125, 125, 16, True)
    assert all(tuple(row) == sample * w for row in rows)
    with Image.open(dest) as image:
        assert image.info["icc_profile"] == profile


def check_srgb_profile(binary, root):
    data = bytearray(ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes())
    data[24:36] = struct.pack(">6H", 2026, 1, 1, 0, 0, 0)
    data[84:100] = bytes(16)  # optional profile ID
    profile = bytes(data)
    source, dest, recipe = root / "srgb.png", root / "srgb-out.png", root / "srgb.json"
    png_source(source, [(0, 0, 0, 255), (255, 255, 255, 255)], 8, profile)
    original = source.read_bytes()
    source.write_bytes(original[:33] + chunk(b"gAMA", struct.pack(">I", 45455)) + original[33:])
    write_json(recipe, job((source.name, [target(dest.name, "width", width=1)])))
    invoke(binary, "run", "--job", recipe)
    with Image.open(dest) as image:
        assert image.info["icc_profile"] == profile and image.getpixel((0, 0)) == (188, 188, 188, 255)


def check_png_density_and_gamma(binary, root):
    recipe = root / "pixeldichte.json"
    for depth in (8, 16):
        source, dest = root / f"dichte-{depth}.png", root / f"dichte-{depth}-klein.png"
        maximum = (1 << depth) - 1
        alpha = maximum // 3
        # Two grayscale RGB samples with different coverage, mixed in linear light.
        scanline = struct.pack(">8" + ("B" if depth == 8 else "H"),
                               0, 0, 0, maximum, maximum, maximum, maximum, alpha)
        density = struct.pack(">IIB", 3779, 3780, int(depth == 8))
        header = chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 1, depth, 6, 0, 0, 0))
        gamma = chunk(b"gAMA", struct.pack(">I", 45455))
        data = chunk(b"IDAT", zlib.compress(b"\0" + scanline)) + chunk(b"IEND", b"")
        source.write_bytes(b"\x89PNG\r\n\x1a\n" + header + gamma + chunk(b"pHYs", density) + data)
        write_json(recipe, job((source.name, [target(dest.name, "width", width=1)])))
        invoke(binary, "run", "--job", recipe)
        with Image.open(dest) as out:
            assert out.info["gamma"] == 0.45455 and "srgb" not in out.info
        chunks = dict(png.Reader(filename=str(dest)).chunks())
        assert chunks[b"pHYs"] == density
        w, h, rows, info = png.Reader(filename=str(dest)).read()
        assert (w, h, info["bitdepth"], info["alpha"]) == (1, 1, depth, True)
        r, g, b, coverage = next(iter(rows))
        expected = maximum * (alpha / (maximum + alpha)) ** 0.45455
        assert r == g == b and abs(r - round(expected)) <= 1
        assert abs(coverage - (maximum + alpha) / 2) <= 1
    exif = Image.Exif()
    exif[274] = 6
    tagged = Image.new("RGB", (4, 2))
    tagged.save(source, exif=exif, dpi=(100, 200))
    before = dict(png.Reader(filename=str(source)).chunks())[b"pHYs"]
    dest = root / "gedreht.png"
    write_json(recipe, job((source.name, [target(dest.name, "width", width=2)])))
    invoke(binary, "run", "--job", recipe)
    after = dict(png.Reader(filename=str(dest)).chunks())[b"pHYs"]
    assert after == before[4:8] + before[:4] + before[8:]


def check_containers(binary, root):
    rgb, _ = make_profile()
    gray, _ = make_profile(True)
    recipe = root / "container.json"
    for source_format, mode, value, profile in [
        ("jpg", "RGB", (120, 165, 50), rgb), ("webp", "RGB", (120, 165, 50), rgb),
        ("jpg", "L", 129, gray),
    ]:
        source = root / f"input-{mode}.{source_format}"
        image = Image.new(mode, (6, 4), value)
        image.save(source, icc_profile=profile, **({"lossless": True} if source_format == "webp" else {}))
        paths = [root / f"{source_format}-{mode}-out.{ext}" for ext in ("jpg", "webp", "png")]
        outputs = [target(path.name, "width", width=3, quality=100 if path.suffix == ".jpg" else None) for path in paths]
        write_json(recipe, job((source.name, outputs)))
        result = invoke(binary, "run", "--job", recipe)
        with Image.open(source) as original:
            expected = original.convert(mode).getpixel((0, 0))
        for path, report in zip(paths, result["outputs"], strict=True):
            with Image.open(path) as image:
                if mode == "L" and path.suffix == ".webp":
                    assert report["plan"]["resize"]["icc_action"] == "gray_to_srgb"
                    mapped = ImageCms.profileToProfile(Image.new("L", (1, 1), expected),
                        io.BytesIO(profile), ImageCms.createProfile("sRGB"), renderingIntent=1, outputMode="RGB")
                    assert image.getpixel((0, 0)) == mapped.getpixel((0, 0)) and "icc_profile" not in image.info
                else:
                    assert image.mode == mode and image.info["icc_profile"] == profile
                    p = image.getpixel((0, 0))
                    if mode == "L":
                        assert abs(p - expected) <= 1
                    else:
                        assert max(abs(x - y) for x, y in zip(p, expected)) <= 2
                assert report["verified"] and image.size == (3, 2)


def check_errors(binary, root):
    rgb, _ = make_profile()
    gray, _ = make_profile(True)
    source, recipe = root / "bad.png", root / "invalid.json"
    write_json(recipe, job((source.name, [target("bad/output.png", "width", width=1)])))
    for profile in (rgb[:-4], gray):
        png_source(source, [(1, 2, 3, 4)] * 2, 16, profile)
        error = invoke(binary, "run", "--job", recipe, code=1)
        assert "ICC" in error["message"] and not (root / "bad").exists()
    png_source(source, [(1, 2, 3, 4)] * 2, 16, rgb)
    data = source.read_bytes()
    source.write_bytes(data[:33] + chunk(b"sRGB", b"\0") + data[33:])
    assert "iCCP" in invoke(binary, "plan", "--job", recipe, code=1)["message"]
    jpeg = root / "bad.jpg"
    original = (root / "input-RGB.jpg").read_bytes()
    second = original.index(b"ICC_PROFILE\0\x02\x02")
    write_json(recipe, job((jpeg.name, [target("bad/output.png", "width", width=2)])))
    for index in (1, 3):
        data = bytearray(original)
        data[second + 12] = index
        jpeg.write_bytes(data)
        assert "ICC" in invoke(binary, "run", "--job", recipe, code=1)["message"]
        assert not (root / "bad").exists()
    start = second - 4
    end = start + 2 + int.from_bytes(original[start + 2:second], "big")
    jpeg.write_bytes(original[:start] + original[end:])
    assert "Unvollständige JPEG-ICC" in invoke(binary, "plan", "--job", recipe, code=1)["message"]


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        for gray in (False, True):
            for depth in (8, 16):
                check_png(binary, root, gray, depth)
        check_containers(binary, root)
        check_lut(binary, root)
        check_srgb_profile(binary, root)
        check_png_density_and_gamma(binary, root)
        check_large_export(binary, root)
        check_errors(binary, root)
    print("ICC resize: native RGB/gray color, 8/16-bit alpha and PNG/JPEG/WebP profiles verified")
