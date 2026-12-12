"""Exercises WebP modes through the CLI and reads the results with Pillow."""

import json
import struct
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageCms, PngImagePlugin

from png_cli import invoke


MAX = "webp_max_lossless"
SETTINGS = [{"method": 6, "effort": 75}, {"method": 1, "effort": 100}]


def check_selection(report, path):
    selection = report["webp_selection"]
    assert report["verified"] and report["output_bytes"] == path.stat().st_size
    assert selection["attempts"] == len(selection["candidates"]) == 2
    sizes = [c["output_bytes"] for c in selection["candidates"]]
    for request, actual in zip(SETTINGS, selection["candidates"], strict=True):
        assert request.items() <= actual.items()
    if selection["selected"] is None:
        assert selection["reason"] == "no_savings" and path.stat().st_size <= min(sizes)
    else:
        assert selection["selected"] == SETTINGS[sizes.index(min(sizes))]
        assert path.stat().st_size == min(sizes)
        assert selection["reason"] == ("tie_prefer_thorough" if sizes[0] == sizes[1] else "smallest_verified")
    baseline = sizes[0]
    if report["plan"]["operation"] == "optimize_webp_lossless":
        baseline = min(baseline, report["plan"]["input_bytes"])
    assert selection["saved_vs_thorough_bytes"] == baseline - path.stat().st_size
    return sizes


def check(binary, folder):
    caps = invoke(binary, "capabilities")
    assert caps["webp"]["lossless_exact"] and "convert_png_to_webp_lossless" in caps["operations"]
    assert MAX in caps["presets"] and caps["webp"][MAX]["candidates"] == SETTINGS
    size = (97, 61)
    raster = bytes(v for y in range(size[1]) for x in range(size[0]) for v in
                   ((x * 17 + y) % 256, (x + 3 * y) % 256, (x ^ y) % 256, (0, 1, 162, 255)[x % 4]))
    image = Image.frombytes("RGBA", size, raster)
    icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    exif = Image.Exif()
    exif[274] = 6
    xmp = b'<x:xmpmeta xmlns:x="adobe:ns:meta/">test</x:xmpmeta>'
    tags = PngImagePlugin.PngInfo()
    tags.add_itxt("XML:com.adobe.xmp", xmp.decode("utf-8"))
    source = folder / "master.png"
    image.save(source, icc_profile=icc, exif=exif, pnginfo=tags)
    original = source.read_bytes()
    with Image.open(source) as png:
        # PNG stores the TIFF payload without the optional JPEG EXIF prefix.
        expected_exif = png.info["exif"].removeprefix(b"Exif\x00\x00")

    def verify(dest, lossless):
        with Image.open(dest) as result:
            assert result.format == "WEBP" and result.size == size and result.mode == "RGBA"
            assert result.info["icc_profile"] == icc and result.info["xmp"] == xmp
            assert result.getexif()[274] == 6
            assert result.info["exif"].removeprefix(b"Exif\x00\x00") == expected_exif
            assert result.getchannel("A").tobytes() == raster[3::4]
            assert (result.tobytes() == raster) == lossless

    for name, options, lossless in [
        ("exact", ["--preset", "thorough"], True),
        ("maximum", ["--preset", MAX], True),
        ("quality", ["--webp-lossy", "54", "--preset", "fast"], False),
    ]:
        dest = folder / "export" / f"{name}.webp"
        file = folder / f"{name}.json"
        plan = invoke(binary, "plan", source, dest, *options)
        assert plan["operation"] == ("convert_png_to_webp_lossless" if lossless else "convert_png_to_webp_lossy")
        assert plan.get("quality") == (None if lossless else 54) and not dest.exists()
        file.write_text(json.dumps(plan), encoding="utf-8")
        report = invoke(binary, "run", "--plan", file)
        assert report["status"] == "converted" and report["verified"] and report["saved_bytes"] is None
        assert report["output_bytes"] == dest.stat().st_size
        verify(dest, lossless)
        if name == "maximum":
            sizes = check_selection(report, dest)
            assert sizes[0] == (dest.parent / "exact.webp").stat().st_size
        else:
            assert "webp_selection" not in report
        before = dest.read_bytes()
        assert invoke(binary, "run", "--plan", file)["status"] == "skipped" and dest.read_bytes() == before
        print(f"{name}: {len(original)} -> {len(before)} bytes; alpha, ICC, EXIF and XMP verified")
    assert source.read_bytes() == original

    # Deliberately inefficient VP8L source, independent of our muxer and codec settings.
    existing = folder / "source.webp"
    image.save(existing, lossless=True, exact=True, method=0, icc_profile=icc, exif=exif, xmp=xmp)
    dest = folder / "optimized.webp"
    report = invoke(binary, "run", existing, dest, "--preset", "thorough")
    assert report["status"] in {"optimized", "original_copied"} and report["verified"]
    assert report["saved_bytes"] == existing.stat().st_size - dest.stat().st_size >= 0
    verify(dest, True)
    lossy = folder / "export" / "quality.webp"
    copied = folder / "copy.webp"
    report = invoke(binary, "run", lossy, copied)
    assert report["reason"] == "existing_lossy_bitstream" and copied.read_bytes() == lossy.read_bytes()
    for src in (lossy, existing, folder / "export/maximum.webp"):
        dest = folder / ("checked-" + src.name)
        report = invoke(binary, "run", src, dest, "--preset", MAX)
        if src == lossy:
            assert report["webp_selection"] == {
                "attempts": 0, "candidates": [], "selected": None, "reason": "existing_lossy_bitstream",
                "saved_vs_thorough_bytes": 0}
        else:
            verify(dest, True)
            check_selection(report, dest)
        if src != existing:
            assert report["status"] == "original_copied" and dest.read_bytes() == src.read_bytes()

    new = folder / "lossy.webp"
    report = invoke(binary, "run", existing, new, "--webp-lossy", "0")
    assert report["status"] == "reencoded" and report["plan"]["quality"] == 0
    verify(new, False)

    # VP8L permits a false alpha hint even when alpha samples are present.
    plain = folder / "plain.webp"
    image.save(plain, lossless=True, exact=True)
    raw = bytearray(plain.read_bytes())
    assert raw[12:16] == b"VP8L" and raw[24] & 16
    raw[24] &= ~16
    plain.write_bytes(raw)
    plan = invoke(binary, "plan", plain, folder / "with-alpha.webp", "--webp-lossy", "75")
    assert plan["color_type"] == "Rgba"
    invoke(binary, "run", plain, folder / "with-alpha.webp", "--webp-lossy", "75")
    with Image.open(folder / "with-alpha.webp") as result:
        assert result.getchannel("A").tobytes() == raster[3::4]

    # A requested conversion must produce WebP even when the file grows.
    tiny = folder / "tiny.png"
    Image.frombytes("RGB", (4, 4), bytes(v for y in range(4) for x in range(4) for v in
                    (x * 71 + y * 3, x * 3 + y * 11, x * 13 + y * 59))).save(tiny)
    big = folder / "tiny-lossy.webp"
    report = invoke(binary, "run", tiny, big, "--webp-lossy", "100")
    assert report["output_bytes"] > report["plan"]["input_bytes"] and report["saved_bytes"] is None
    with Image.open(big) as result:
        assert result.format == "WEBP"
    # The comparison must also count metadata added after resizing.
    spec = folder / "recipe.json"
    variant = {"format": "webp", "preset": MAX, "resize": {"size": {"mode": "width", "width": 3}}}
    recipe = {"schema_version": 1, "outputs": [variant], "copyright": {"value": "WebP test"}}
    spec.write_text(json.dumps(recipe), encoding="utf-8")
    target = folder / "resized"
    report, = invoke(binary, "run", "--recipe", spec, "--file", tiny, "--output", target)["outputs"]
    out = target / "tiny.webp"
    check_selection(report, out)
    assert out.stat().st_size > tiny.stat().st_size
    with Image.open(out) as result:
        assert result.format == "WEBP" and result.width == 3 and result.getexif()[33432] == "WebP test"

    variant["skip_if_larger"] = True
    spec.write_text(json.dumps(recipe), encoding="utf-8")
    skipped = folder / "skipped"
    row, = invoke(binary, "run", "--recipe", spec, "--file", tiny, "--output", skipped)["outputs"]
    assert row["reason"] == "larger_than_original" and not (skipped / out.name).exists()
    assert row["webp_selection"] == report["webp_selection"]

    opaque = folder / "opaque.png"
    Image.new("RGBA", (4, 3), (3, 4, 5, 255)).save(opaque)
    out = folder / "opaque.webp"
    invoke(binary, "run", opaque, out)
    with Image.open(out) as check_image:
        assert check_image.convert("RGBA").tobytes() == bytes((3, 4, 5, 255)) * 12

    # Unsupported properties must fail at planning time and leave no output.
    png16 = folder / "16-bit.png"
    Image.new("I;16", (2, 2), 32123).save(png16)
    apng = folder / "animated.png"
    image.save(apng, save_all=True, append_images=[Image.new("RGBA", size)], duration=100)
    animation = folder / "animated.webp"
    image.save(animation, save_all=True, append_images=[Image.new("RGBA", size)], duration=100)
    text_png = folder / "text.png"
    tags.add_text("Author", "Preserve this")
    image.save(text_png, pnginfo=tags)
    bad = folder / "unknown.webp"
    raw = existing.read_bytes() + b"priv\x02\x00\x00\x00ab"
    bad.write_bytes(raw[:4] + struct.pack("<I", len(raw) - 8) + raw[8:])
    target = folder / "never-created" / "out.webp"
    for src, dst, args in [(source, target, ["--webp-lossy", "100"]),
                           (opaque, target.with_suffix(".png"), []),
                           (existing, target.with_suffix(".jpg"), [])]:
        invoke(binary, "plan", src, dst, "--preset", MAX, *args, success=False)
    for src in (png16, apng, animation, text_png, bad):
        assert invoke(binary, "plan", src, target, success=False)["status"] == "error"
    for opts in (["--webp-lossy", "101"], ["--webp-lossy", "-1"], ["--webp-lossy", "75", "--webp-lossy", "50"]):
        invoke(binary, "run", source, target, *opts, success=False)
    invoke(binary, "plan", source, folder / "out.png", "--webp-lossy", "20", success=False)
    saved = folder / "stale.json"
    saved.write_text(json.dumps(invoke(binary, "plan", source, target)), encoding="utf-8")
    Image.new("RGB", size).save(source)
    invoke(binary, "run", "--plan", saved, success=False)
    assert not target.parent.exists()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
