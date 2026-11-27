"""Führt die gebaute CLI auf deterministischen, lokal erzeugten PNGs aus."""

import hashlib
import json
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

from PIL import Image, ImageCms, PngImagePlugin


def invoke(binary, *args, success=True):
    result = subprocess.run([binary, *args], capture_output=True, check=False)
    data = json.loads(result.stdout)
    assert (result.returncode == 0) == success, (args, data, result.stderr)
    assert data["schema_version"] == 1
    return data


def chunk(kind, data):
    return (struct.pack(">I", len(data)) + kind + data
            + struct.pack(">I", zlib.crc32(kind + data)))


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
