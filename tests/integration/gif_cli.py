"""Rebuild small GIF89a references and verify public CLI output with Pillow."""

import struct
import sys
import tempfile
from io import BytesIO
from pathlib import Path
from xml.etree import ElementTree

from PIL import Image

from icc_resize_cli import make_profile
from metadata_resize_cli import packet, save_source
from resize_cli import invoke, job, target, write_json


CLEAR = (0, 0, 0, 0)
RED = (217, 34, 61, 255)
BLUE = (21, 80, 231, 255)
GREEN = (60, 199, 85, 255)
SIZE = (6, 4)
DELAYS = [0, 7, 13, 250, 1]


def palette(*colors):
    return bytes(channel for color in colors for channel in color[:3])


def patch(box, indices, delay, disposal, local=None, transparent=True):
    # Fixed three-bit LZW codes. Reset before each literal, so the fixture
    # needs no encoder, dictionary growth or heuristic frame optimization.
    codes = [v for index in indices for v in (4, index)] + [5]
    packed = sum(code << (3 * i) for i, code in enumerate(codes))
    data = packed.to_bytes((3 * len(codes) + 7) // 8, "little")
    x, y, w, h = box
    assert len(indices) == w * h and len(data) < 256
    control = b"\x21\xf9\x04" + struct.pack("<BHB", disposal * 4 + transparent, delay, 0) + b"\0"
    desc = b"," + struct.pack("<4HB", x, y, w, h, 0x81 if local else 0)
    return control + desc + (local or b"") + bytes([2, len(data)]) + data + b"\0"


def animation(repeat):
    header = b"GIF89a" + struct.pack("<HHBBB", *SIZE, 0x81, 0, 0)
    data = header + palette(CLEAR, RED, GREEN, BLUE)
    if repeat is not None:
        data += b"\x21\xff\x0bNETSCAPE2.0\x03\x01" + struct.pack("<H", repeat) + b"\0"
    # Keep the red patch. Blue briefly covers it and restores the previous
    # canvas. Green clears its entire rectangle after display, including red.
    data += patch((0, 0, 6, 4), [0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0] * 2, DELAYS[0], 1)
    data += patch((1, 1, 2, 1), [1, 0], DELAYS[1], 3, palette(CLEAR, BLUE, GREEN, RED))
    data += patch((2, 1, 2, 1), [0, 2], DELAYS[2], 2)
    data += patch((4, 2, 1, 1), [3], DELAYS[3], 1)
    data += patch((0, 0, 1, 1), [0], DELAYS[4], 1)
    return data + b";"


def expected_frames():
    base = Image.new("RGBA", SIZE)
    for y in (1, 3):
        base.paste(RED, (1, y, 3, y + 1))
    blue = base.copy()
    blue.putpixel((1, 1), BLUE)
    green = base.copy()
    green.putpixel((3, 1), GREEN)
    end = base.copy()
    end.paste(CLEAR, (2, 1, 4, 2))
    end.putpixel((4, 2), BLUE)
    return [base, blue, green, end, end]


def verify_animation(path, expected, repeat, delays=DELAYS):
    with Image.open(path) as gif:
        assert gif.n_frames == len(expected) and gif.info.get("loop") == repeat
        for i, frame in enumerate(expected):
            gif.seek(i)
            actual = gif.convert("RGBA")
            assert actual.size == frame.size and actual.tobytes() == frame.tobytes(), (path.name, i)
            assert gif.info.get("duration", 0) == delays[i] * 10, (path.name, i, gif.info)


def test_stills(binary, root):
    profile = make_profile()[0]
    ref = Image.new("RGBA", (3, 2))
    ref.putdata([(17, 29, 51, 0), (17, 29, 51, 255), RED, GREEN, BLUE, (17, 29, 51, 0)])
    src, dest = root / "still.png", root / "still.GIF"
    ref.save(src, icc_profile=profile)
    assert invoke(binary, "run", src, dest)["verified"]
    with Image.open(dest) as gif:
        assert gif.n_frames == 1 and gif.convert("RGBA").tobytes() == ref.tobytes()
        assert "loop" not in gif.info
    restored = root / "restored.png"
    invoke(binary, "run", dest, restored)
    with Image.open(restored) as png:
        assert png.convert("RGBA").tobytes() == ref.tobytes() and png.info["icc_profile"] == profile

    xml = packet(1, *ref.size, padding=1500)
    save_source(src, ref, xmp=xml, icc=profile)
    output = target("with-xmp.gif", "percent", percent=100, resampling="nearest")
    output["resize"]["metadata"] = {"xmp": True}
    recipe = root / "xmp.json"
    write_json(recipe, job((src.name, [output])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    data = (root / "with-xmp.gif").read_bytes()
    raw_xml = data.split(b"\x21\xff\x0bXMP DataXMP", 1)[1].split(b"\x01" + bytes(reversed(range(256))) + b"\0", 1)[0]
    assert "© Flo & Co." in "".join(ElementTree.fromstring(raw_xml).itertext())
    clean = root / "clean.gif"
    invoke(binary, "run", root / "with-xmp.gif", clean)
    assert b"XMP DataXMP" not in clean.read_bytes()
    icc_blocks = clean.read_bytes().split(b"\x21\xff\x0bICCRGBG1012", 1)[1]
    extracted = bytearray()
    pos = 0
    while icc_blocks[pos]:
        size = icc_blocks[pos]
        extracted.extend(icc_blocks[pos + 1:pos + 1 + size])
        pos += size + 1
    assert extracted == profile

    solid = Image.new("RGB", (256, 2))
    solid.putdata([(i, i ^ 17, 127) for i in range(256)] * 2)
    solid.save(src)
    full = root / "256.gif"
    assert "100" in invoke(binary, "plan", src, full, "--gif-lossy", "101", code=1)["message"]
    invoke(binary, "run", src, full)
    with Image.open(full) as gif:
        assert gif.convert("RGB").tobytes() == solid.tobytes()
    many = solid.convert("RGBA")
    many.putpixel((0, 0), CLEAR)
    many.save(src)
    refused = root / "refused.gif"
    assert "256" in invoke(binary, "plan", src, refused, code=1)["message"]
    reduced = root / "reduced.gif"
    invoke(binary, "run", src, reduced, "--gif-lossy", "90")
    with Image.open(reduced) as gif:
        actual = gif.convert("RGBA")
        assert actual.getchannel("A").tobytes() == many.getchannel("A").tobytes()
        assert len(actual.getcolors(256)) <= 256
    many.putpixel((0, 0), (1, 2, 3, 128))
    many.save(src)
    assert "transparent" in invoke(binary, "run", src, refused, "--gif-lossy", "85", code=1)["message"]
    deep = root / "deep.png"
    Image.new("I;16", (3, 1), 4097).save(deep)
    assert "16-Bit" in invoke(binary, "plan", deep, refused, code=1)["message"]
    assert not refused.exists()


def test_animations(binary, root):
    frames = expected_frames()
    for repeat in (None, 0, 3):
        src = root / f"source-{repeat}.gif"
        original = animation(repeat)
        src.write_bytes(original)
        verify_animation(src, frames, repeat)
        dest = root / f"export-{repeat}.gif"
        report = invoke(binary, "run", src, dest)
        assert report["verified"] and report["plan"]["resize"]["gif_timing"] == {
            "delays_cs": DELAYS, "repeat": repeat,
        }
        verify_animation(dest, frames, repeat)
        small = root / f"small-{repeat}.gif"
        recipe = root / "small.json"
        write_json(recipe, job((src.name, [target(small.name, "width", width=3, resampling="nearest")])))
        assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
        verify_animation(small, [im.resize((3, 2), Image.Resampling.NEAREST) for im in frames], repeat)
        assert src.read_bytes() == original

    recipe, plan = root / "sizes.json", root / "saved.json"
    names = ["large.gif", "padded.gif"]
    outputs = [target(names[0], "percent", percent=200, allow_upscale=True, resampling="nearest"),
               target(names[1], "box", width=6, height=8, fit="pad", resampling="nearest")]
    write_json(recipe, job((src.name, outputs)))
    write_json(plan, invoke(binary, "plan", "--job", recipe))
    results = invoke(binary, "run", "--plan", plan)["outputs"]
    assert len(results) == 2 and all(row["verified"] for row in results)
    verify_animation(root / names[0], [im.resize((12, 8), Image.Resampling.NEAREST) for im in frames], 3)
    padded = []
    for frame in frames:
        image = Image.new("RGBA", (6, 8))
        image.paste(frame, (0, 2))
        padded.append(image)
    verify_animation(root / names[1], padded, 3)
    assert all(row["status"] == "skipped" for row in invoke(binary, "run", "--plan", plan)["outputs"])
    assert src.read_bytes() == original
    flat = root / "flattened.png"
    assert "Animierte GIFs" in invoke(binary, "run", src, flat, code=1)["message"]
    broken = root / "broken.gif"
    broken.write_bytes(original[:-3])
    bad = root / "bad.gif"
    invoke(binary, "run", broken, bad, code=1)
    invalid = bytearray(original)
    # Last patch starts outside the canvas but has complete LZW data.
    offset = invalid.rindex(b"\x21\xf9\x04") + 9
    invalid[offset:offset + 2] = struct.pack("<H", SIZE[0])
    broken.write_bytes(invalid)
    invoke(binary, "plan", broken, bad, code=1)
    assert not flat.exists() and not bad.exists()


def test_local_palettes(binary, root):
    # An interlaced, 256-color first frame still contributes all of its
    # colors after a one-pixel patch adds a 257th visible color.
    base = Image.new("P", (32, 16))
    base.putpalette([v for i in range(256) for v in (i, i ^ 137, 211)])
    base.putdata(list(range(256)) * 2)
    buf = BytesIO()
    base.save(buf, format="GIF", optimize=False, interlace=True)
    still = buf.getvalue()
    assert still[781] == 0x2c and still[790] & 64
    raw = b"GIF89a" + still[6:-1] + patch((0, 0, 1, 1), [1], 99, 1, palette(CLEAR, RED, GREEN, BLUE), transparent=False) + b";"
    first = base.convert("RGBA")
    last = first.copy()
    last.putpixel((0, 0), RED)
    assert len(last.getcolors(257)) == 257
    src, dest = root / "local-palettes.gif", root / "many-visible.gif"
    src.write_bytes(raw)
    verify_animation(src, [first, last], None, [0, 99])
    assert invoke(binary, "run", src, dest)["verified"]
    verify_animation(dest, [first, last], None, [0, 99])


def test_opaque_background(binary, root):
    # Disposing an opaque patch restores the logical screen's background index.
    data = b"GIF89a" + struct.pack("<HHBBB", *SIZE, 0x81, 2, 0) + palette(CLEAR, RED, GREEN, BLUE)
    data += patch((0, 0, *SIZE), [1] * 24, 5, 1, transparent=False)
    data += patch((1, 2, 2, 1), [3, 3], 4, 2, transparent=False)
    data += patch((0, 2, 1, 1), [3], 3, 1, transparent=False) + b";"
    src, dest, recipe = root / "background.gif", root / "background-large.gif", root / "bg.json"
    src.write_bytes(data)
    base = Image.new("RGBA", SIZE, RED)
    middle = base.copy()
    middle.paste(BLUE, (1, 2, 3, 3))
    end = base.copy()
    end.paste(GREEN, (1, 2, 3, 3))
    end.putpixel((0, 2), BLUE)
    frames = [base, middle, end]
    verify_animation(src, frames, None, [5, 4, 3])
    write_json(recipe, job((src.name, [target(dest.name, "percent", percent=200, allow_upscale=True, resampling="nearest")])))
    assert invoke(binary, "run", "--job", recipe)["outputs"][0]["verified"]
    verify_animation(dest, [im.resize((12, 8), Image.Resampling.NEAREST) for im in frames], None, [5, 4, 3])


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        test_stills(binary, root)
        test_animations(binary, root)
        test_local_palettes(binary, root)
        test_opaque_background(binary, root)
    print("GIF references passed with Pillow: static RGBA, palette limits, frame composition, timing and loops.")
