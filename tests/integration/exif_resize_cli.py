"""Generate six labeled tiles and check the displayed TIFF orientation independently."""

import struct
import sys
import tempfile
import zlib
from pathlib import Path

import png
from PIL import Image, ImageChops

from icc_resize_cli import make_profile
from png_cli import chunk
from resize_cli import invoke, job, target, write_json


# The encoded image is ABC / DEF. Each tuple gives the displayed rows.
LAYOUT = {
    1: ("ABC", "DEF"), 2: ("CBA", "FED"), 3: ("FED", "CBA"), 4: ("DEF", "ABC"),
    5: ("AD", "BE", "CF"), 6: ("DA", "EB", "FC"), 7: ("FC", "EB", "DA"), 8: ("CF", "BE", "AD"),
}
RGB = dict(zip("ABCDEF", [(190, 32, 50), (25, 175, 40), (34, 40, 198),
                          (244, 219, 28), (208, 52, 190), (16, 183, 212)], strict=True))


def reference(rows, tile_size):
    image = Image.new("RGB", (len(rows[0]) * tile_size, len(rows) * tile_size))
    for y, row in enumerate(rows):
        for x, name in enumerate(row):
            image.paste(RGB[name], (x * tile_size, y * tile_size,
                                    (x + 1) * tile_size, (y + 1) * tile_size))
    return image


def exif_tiff(values, endian=">", field_type=3, count=1):
    """Use a non-default first IFD offset and a separate thumbnail orientation."""
    def pack(fmt, *args):
        return struct.pack(endian + fmt, *args)

    def entry(value):
        return pack("HHIH", 274, field_type, count, value) + bytes(2)

    entries = [pack("HHI", 271, 2, 3) + b"FX\0\0", *(entry(v) for v in values)]
    thumbnail = 16 + 2 + len(entries) * 12 + 4
    return ((b"II" if endian == "<" else b"MM") + pack("HI", 42, 16) + bytes(8)
            + pack("H", len(entries)) + b"".join(entries) + pack("I", thumbnail)
            + pack("H", 1) + entry(8) + bytes(4))


def check_containers(binary, root):
    image = reference(LAYOUT[1], 16)
    profile, _ = make_profile()
    for orientation, rows in LAYOUT.items():
        inputs = []
        sources = {}
        expected = reference(rows, 8)
        for ext in ("png", "jpg", "webp"):
            source = root / f"source-{orientation}.{ext}"
            tiff = exif_tiff([orientation], "<" if orientation % 2 else ">")
            settings = {"jpg": {"quality": 100, "subsampling": 0}, "webp": {"lossless": True}}
            image.save(source, exif=b"Exif\0\0" + tiff, icc_profile=profile, **settings.get(ext, {}))
            sources[source] = source.read_bytes()
            outputs = [target(f"out/{source.name}.{dest}", "width", width=expected.width,
                              resampling="nearest", quality=100 if dest == "jpg" else None)
                       for dest in ("png", "jpg", "webp")]
            inputs.append((source.name, outputs))
        recipe, saved = root / "job.json", root / "plan.json"
        write_json(recipe, job(*inputs))
        plan = invoke(binary, "plan", "--job", recipe)
        for input_plan in plan["inputs"]:
            for output in input_plan["outputs"]:
                resize = output["resize"]
                assert (output["width"], output["height"]) == (expected.width * 2, expected.height * 2)
                assert resize["exif_orientation"] == orientation and resize["icc_action"] == "preserve"
                assert (resize["output_width"], resize["output_height"]) == expected.size
        write_json(saved, plan)
        report = invoke(binary, "run", "--plan", saved)
        assert report["status"] == "completed" and len(report["outputs"]) == 9
        for output in report["outputs"]:
            path = Path(output["plan"]["destination"])
            result = output["resize_result"]
            assert output["verified"] and (result["output_width"], result["output_height"]) == expected.size
            with Image.open(path) as image_out:
                assert image_out.size == expected.size and "exif" not in image_out.info
                assert image_out.info["icc_profile"] == profile
                error = ImageChops.difference(image_out.convert("RGB"), expected)
                tolerance = 4 if ".jpg" in path.suffixes else 0
                assert max(high for _, high in error.getextrema()) <= tolerance, (path, error.getextrema())
        assert all(path.read_bytes() == before for path, before in sources.items())


def check_rgba16(binary, root):
    # Low bits distinguish all tiles, including RGB underneath zero alpha.
    samples = {name: (0x1200+i, 65535-i, 0x8300+7*i, a)
               for i, (name, a) in enumerate(zip("ABCDEF", [0, 1, 255, 256, 513, 65535], strict=True))}
    profile, _ = make_profile()
    source, recipe = root / "rgba16.png", root / "rgba16.json"
    for orientation, rows in LAYOUT.items():
        with source.open("wb") as out:
            png.Writer(3, 2, greyscale=False, alpha=True, bitdepth=16).write(
                out, [[v for name in row for v in samples[name]] for row in LAYOUT[1]])
        raw = source.read_bytes()
        source.write_bytes(raw[:33] + chunk(b"eXIf", exif_tiff([orientation]))
                           + chunk(b"iCCP", b"RGB\0\0" + zlib.compress(profile)) + raw[33:])
        dest = root / f"double-{orientation}.png"
        write_json(recipe, job((source.name, [target(dest.name, "percent", percent=200,
                               allow_upscale=True, resampling="nearest")])))
        report = invoke(binary, "run", "--job", recipe)["outputs"][0]
        assert report["verified"] and report["resize_result"]["output_bit_depth"] == 16
        w, h, decoded, info = png.Reader(bytes=dest.read_bytes()).read()
        assert (w, h, info["bitdepth"], info["alpha"]) == (len(rows[0])*2, len(rows)*2, 16, True)
        assert [list(row) for row in decoded] == [
            [v for name in row for _ in range(2) for v in samples[name]] for row in rows for _ in range(2)]
        with Image.open(dest) as result:
            assert "exif" not in result.info and result.info["icc_profile"] == profile


def check_geometry(binary, root):
    tagged, upright = root / "mirrored.png", root / "upright.png"
    reference(LAYOUT[1], 16).save(tagged, exif=b"Exif\0\0" + exif_tiff([7]))
    reference(LAYOUT[7], 16).save(upright)
    inputs = []
    for source in (tagged, upright):
        outputs = [target(f"{source.stem}-{fit}.png", "box", fit=fit, width=21, height=17)
                   for fit in ("pad", "crop", "contain", "stretch")]
        inputs.append((source.name, outputs))
    recipe = root / "boxes.json"
    write_json(recipe, job(*inputs))
    assert invoke(binary, "run", "--job", recipe)["status"] == "completed"
    for fit in ("pad", "crop", "contain", "stretch"):
        with Image.open(root / f"mirrored-{fit}.png") as a, Image.open(root / f"upright-{fit}.png") as b:
            assert a.size == b.size and a.mode == b.mode and a.tobytes() == b.tobytes()


def check_exif_directory(binary, root):
    image = reference(LAYOUT[1], 4)
    source, dest, recipe = root / "ifd.png", root / "normalized.png", root / "ifd.json"
    # Only the thumbnail has an orientation. The main image is already upright.
    image.save(source, exif=b"Exif\0\0" + exif_tiff([]))
    write_json(recipe, job((source.name, [target(dest.name, "percent", percent=100)])))
    report = invoke(binary, "run", "--job", recipe)["outputs"][0]
    assert report["plan"]["resize"]["exif_orientation"] == 1
    with Image.open(dest) as result:
        assert result.size == image.size and result.tobytes() == image.tobytes() and not result.getexif()
    image.save(source)
    plain = source.read_bytes()
    invalid = [exif_tiff([0]), exif_tiff([9]), exif_tiff([2, 2]), exif_tiff([2, 6]),
               exif_tiff([6], field_type=4), exif_tiff([6], count=2),
               b"II\x2a\0\xff\xff\xff\xff", exif_tiff([3])[:30], b"no TIFF"]
    blocks = [chunk(b"eXIf", tiff) for tiff in invalid]
    blocks.append(chunk(b"eXIf", exif_tiff([1])) + chunk(b"eXIf", exif_tiff([4])))
    write_json(recipe, job((source.name, [target("invalid/out.png", "width", width=4)])))
    for block in blocks:
        source.write_bytes(plain[:33] + block + plain[33:])
        assert "EXIF" in invoke(binary, "run", "--job", recipe, code=1)["message"]
        assert not (root / "invalid").exists()


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_containers(binary, root)
        check_rgba16(binary, root)
        check_geometry(binary, root)
        check_exif_directory(binary, root)
    print("EXIF: all 8 orientations across 9 format pairs, RGBA16, ICC and display geometry verified")
