"""Führt die gebaute CLI auf deterministischen, lokal erzeugten PNGs aus."""

import hashlib
import json
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

from PIL import Image, ImageCms, ImageDraw, PngImagePlugin


def invoke(binary, *args, success=True):
    result = subprocess.run([binary, *args], capture_output=True, check=False)
    data = json.loads(result.stdout)
    assert (result.returncode == 0) == success, (args, data, result.stderr)
    assert data["schema_version"] == 1
    return data


def chunk(kind, data):
    return (struct.pack(">I", len(data)) + kind + data
            + struct.pack(">I", zlib.crc32(kind + data)))


def write_savings_example(path, optimized_bytes):
    """Write the same RGB pixel in a 1,000-byte PNG that optimizes to 750 or 600 bytes."""
    header = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
    end = chunk(b"IEND", b"")
    pixel = zlib.compress(bytes((0, 72, 48, 90)), level=0)
    # Each empty stored DEFLATE block adds five bytes and decodes to zero pixels.
    # The optimizer removes these blocks while preserving the original text chunk.
    blocks, remainder = divmod(1000 - optimized_bytes, 5)
    assert optimized_bytes in (750, 600) and remainder == 0
    data = chunk(b"IDAT", pixel[:2] + b"\x00\x00\x00\xff\xff" * blocks + pixel[2:])
    comment = b"Kommentar\x00"
    padding = 1000 - len(header + chunk(b"tEXt", comment) + data + end)
    path.write_bytes(header + chunk(b"tEXt", comment + b"x" * padding) + data + end)


def check_transparent_icon(binary, root):
    icon = Image.new("P", (256, 256), 0)
    # Identical edge colors with distinct alpha, plus hidden magenta outside the icon.
    icon.putpalette([255, 0, 255] + [24, 100, 200] * 4)
    icon.info["transparency"] = bytes([0, 1, 80, 90, 255])
    draw = ImageDraw.Draw(icon)
    for index in range(1, 5):
        inset = 24 + index
        draw.rounded_rectangle((inset, inset, 255 - inset, 255 - inset), radius=32, fill=index)

    rgba = icon.convert("RGBA")
    expected = rgba.tobytes()
    for original in (icon, rgba):
        source = root / f"icon-{original.mode}.png"
        original.save(source, compress_level=0)
        source_bytes = source.read_bytes()
        for preset in ("fast", "thorough"):
            current = source
            for pass_number in (1, 2):
                dest = root / f"icon-{original.mode}-{preset}-{pass_number}.png"
                before = current.read_bytes()
                report = invoke(binary, "run", current, dest, "--preset", preset)
                after = dest.read_bytes()
                assert report["verified"] and report["output_bytes"] == len(after), report
                assert report["saved_bytes"] == len(before) - len(after), report
                if pass_number == 1:
                    assert len(after) < len(before), "Uncompressed fixture should yield savings"
                assert len(after) < len(before) or after == before
                with Image.open(dest) as output:
                    assert output.mode == original.mode and output.size == icon.size
                    assert output.convert("RGBA").tobytes() == expected
                current = dest
        assert source.read_bytes() == source_bytes


def check(binary, root):
    source = root / "Referenz 4000.png"
    dest = root / "Ausgaben" / "Originalgröße.png"
    plan_file = root / "auftrag.json"
    stripe = bytes([237, 19, 67, 0, 54, 176, 91, 127, 18, 49, 255, 255, 87, 29, 19, 64])
    row = stripe * 1000
    pixels = row * 4000
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    tags = PngImagePlugin.PngInfo()
    tags.add_text("Kommentar", "Referenz mit unsichtbarem RGB")
    orientation = Image.Exif()
    orientation[274] = 6
    Image.frombytes("RGBA", (4000, 4000), pixels).save(
        source, compress_level=0, icc_profile=profile, exif=orientation, pnginfo=tags
    )
    with source.open("rb") as original:
        original_hash = hashlib.file_digest(original, "sha256").hexdigest()
    plan = invoke(binary, "plan", source, dest)
    assert not dest.parent.exists() and not plan["destination_exists"]
    assert plan["source_sha256"] == original_hash
    plan_file.write_text(json.dumps(plan), encoding="utf-8")
    report = invoke(binary, "run", "--plan", plan_file)
    assert report["status"] == "optimized" and report["verified"], report
    assert report["saved_bytes"] == source.stat().st_size - dest.stat().st_size > 0
    assert report["output_bytes"] == dest.stat().st_size
    with Image.open(dest) as output:
        assert output.mode == "RGBA" and output.size == (4000, 4000)
        assert output.tobytes() == pixels
        assert output.info["icc_profile"] == profile and output.getexif()[274] == 6
        assert output.info["Kommentar"] == "Referenz mit unsichtbarem RGB"
    with source.open("rb") as original:
        assert hashlib.file_digest(original, "sha256").hexdigest() == original_hash
    print(f"RGBA 4000x4000: {source.stat().st_size} -> {dest.stat().st_size} bytes; "
          f"saved {report['saved_bytes']}; exact pixels/alpha, ICC, EXIF, text and source verified")
    sentinel = b"existing destination"
    dest.write_bytes(sentinel)
    assert invoke(binary, "run", "--plan", plan_file)["status"] == "skipped"
    assert dest.read_bytes() == sentinel
    invoke(binary, "run", source, source, success=False)
    Image.new("RGBA", (1, 1)).save(source)
    invoke(binary, "run", "--plan", plan_file, success=False)

    narrow = root / "16bit.png"
    rgba16 = struct.pack(">8H", 65535, 256, 32768, 0, 1, 256, 457, 65534)
    hdr = struct.pack(">IIBBBBB", 2, 1, 16, 6, 0, 0, 0)
    narrow.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", hdr)
                       + chunk(b"IDAT", zlib.compress(b"\0" + rgba16)) + chunk(b"IEND", b""))
    small = root / "16bit-result.png"
    small_report = invoke(binary, "run", narrow, small, "--preset", "thorough")
    assert small_report["verified"] and small_report["plan"]["bit_depth"] == 16
    assert small.read_bytes()[24:26] == bytes([16, 6])
    # A second run on the tiny optimized file should return an identical file.
    copied = root / "16bit-copy.png"
    again = invoke(binary, "run", small, copied, "--preset", "thorough")
    assert again["status"] == "original_copied" and copied.read_bytes() == small.read_bytes()

    # A private chunk marked unsafe to copy could point at byte offsets.
    custom = root / "private-chunk.png"
    custom_out = root / "private-result.png"
    Image.frombytes("RGBA", (4000, 1), row).save(custom, compress_level=0)
    data = custom.read_bytes()
    custom.write_bytes(data[:33] + chunk(b"prIV", b"private data") + data[33:])
    preserved = invoke(binary, "run", custom, custom_out)
    assert preserved["status"] == "original_copied"
    assert custom.read_bytes() == custom_out.read_bytes()

    bad_output = root / "invalid-result.png"
    narrow.write_bytes(narrow.read_bytes()[:-2])
    invoke(binary, "run", narrow, bad_output, success=False)
    assert not bad_output.exists()
    anim = root / "anim.png"
    Image.new("RGBA", (2, 2), "red").save(
        anim, save_all=True, append_images=[Image.new("RGBA", (2, 2), "blue")]
    )
    invoke(binary, "run", anim, bad_output, success=False)
    assert not bad_output.exists()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check(Path(sys.argv[1]).resolve(), Path(folder))
        check_transparent_icon(Path(sys.argv[1]).resolve(), Path(folder))
