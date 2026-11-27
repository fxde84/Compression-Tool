"""Compare HEIC exports with libheif, including the samples under transparent pixels."""

import sys
import tempfile
from pathlib import Path

import numpy as np
import pillow_heif
from PIL import Image

from icc_resize_cli import make_profile
from metadata_resize_cli import DATE, camera, packet, save_source
from resize16_cli import write_png
from resize_cli import invoke, job, target, write_json


def pattern(width, height):
    y, x = np.indices((height, width))
    return np.stack(((17*x + 7*y) % 256, (43*x + 3*y) % 256, (11*x + 51*y) % 256,
                     np.array([0, 1, 127, 255])[(x+y) % 4]), axis=-1).astype("uint8")


def check_samples(binary, root):
    rgba = pattern(19, 17)
    cases = (
        ("rgb", rgba[:, :, :3], False), ("profiled-rgb", rgba[:, :, :3], True),
        ("alpha", rgba, True), ("opaque", np.dstack((rgba[:, :, :3], np.full((17, 19), 255, dtype="uint8"))), False),
        ("gray", rgba[:, :, 0], True), ("gray-alpha", rgba[:, :, [0, 3]], True),
        ("single", rgba[:1, :1], False), ("grid", pattern(517, 515), True),
    )
    for name, pixels, profiled in cases:
        source, dest, back = (root / (name + ext) for ext in (".png", ".HEIF", "-back.png"))
        img = Image.fromarray(pixels)
        profile = make_profile(img.mode in ("L", "LA"))[0] if profiled else None
        save_source(source, img, icc=profile)
        original = source.read_bytes()
        preset = "thorough" if name == "gray-alpha" else "fast"
        plan = invoke(binary, "plan", source, dest, "--preset", preset)
        assert plan["operation"] == "resize_to_heic_lossless" and not dest.exists()
        saved = root / "plan.json"
        write_json(saved, plan)
        report = invoke(binary, "run", "--plan", saved)
        assert report["verified"] and report["compression"]["mode"] == "lossless"
        assert report["resize_result"]["output_format"] == "heic"
        with Image.open(dest) as independent:
            assert independent.format == "HEIF" and independent.n_frames == 1
            assert independent.size == img.size and independent.info["bit_depth"] == 8
            assert independent.info.get("icc_profile") == profile
            assert ("A" in independent.getbands()) == ("A" in img.getbands())
            assert independent.convert("RGBA").tobytes() == img.convert("RGBA").tobytes(), name
        invoke(binary, "run", dest, back)
        with Image.open(back) as decoded:
            assert decoded.convert("RGBA").tobytes() == img.convert("RGBA").tobytes(), name
            assert decoded.info.get("icc_profile") == profile
        assert invoke(binary, "run", source, dest)["status"] == "skipped"
        assert source.read_bytes() == original


def check_recipe(binary, root):
    pixels = pattern(17, 13)
    source = root / "camera.png"
    image = Image.fromarray(pixels)
    profile = make_profile()[0]
    rights = b"Flo" + b"-rights" * 10000
    save_source(source, image, camera(6), packet(6, 17, 13).replace(b"Flo", rights), profile)
    expected = image.transpose(Image.Transpose.ROTATE_270).resize((26, 34), Image.Resampling.NEAREST)
    options = target("with.heic", "percent", percent=200, allow_upscale=True, resampling="nearest")
    options["resize"]["metadata"] = {"exif": True, "xmp": True}
    recipe = root / "job.json"
    write_json(recipe, job((source.name, [options, {"destination": "without.heic", "quality": 60}])))
    plan = invoke(binary, "plan", "--job", recipe)
    saved = root / "batch-plan.json"
    write_json(saved, plan)
    report = invoke(binary, "run", "--plan", saved)
    assert report["status"] == "completed" and all(row["verified"] for row in report["outputs"])
    with Image.open(root / "with.heic") as converted:
        assert converted.size == expected.size
        assert converted.convert("RGBA").tobytes() == expected.tobytes()
        assert converted.info["icc_profile"] == profile
        assert converted.getexif().get_ifd(34665)[36867] == DATE
        assert converted.getexif().get(274, 1) == 1 and rights in converted.info["xmp"]
    with Image.open(root / "without.heic") as converted:
        assert not converted.getexif() and not converted.info.get("xmp")
        assert converted.info["icc_profile"] == profile
        assert converted.getchannel("A").tobytes() == image.transpose(Image.Transpose.ROTATE_270).getchannel("A").tobytes()
    deep, dest = root / "deep.png", root / "blocked" / "deep.heic"
    write_png(deep, [[(1, 511, 65535, 0)]])
    assert "16-Bit" in invoke(binary, "run", deep, dest, code=1)["message"] and not dest.parent.exists()
    for flag, value in (("--heic-lossy", "101"), ("--webp-lossy", "75"), ("--avif-lossy", "75")):
        invoke(binary, "plan", source, dest, flag, value, code=1)
        assert not dest.parent.exists()


def check_quality(binary, root):
    photo = Path(__file__).resolve().parents[1] / "fixtures" / "avif-astronaut.png"
    with Image.open(photo) as original:
        rgb = np.array(original.convert("RGB"), dtype=np.int16)
    alpha = pattern(rgb.shape[1], rgb.shape[0])[:, :, 3]
    source = root / "photo.png"
    Image.fromarray(np.dstack((rgb, alpha)).astype("uint8")).save(source)
    results = {}
    for q in (None, 0, 35, 85, 100):
        dest = root / f"photo-{q}.heic"
        args = ["--heic-lossy", str(q)] if q is not None else []
        report = invoke(binary, "run", source, dest, *args)
        assert report["compression"]["mode"] == ("lossless" if q is None else "lossy")
        with Image.open(dest) as img:
            assert np.array_equal(np.array(img.getchannel("A")), alpha)
            diff = np.abs(np.array(img.convert("RGB"), dtype=np.int16) - rgb)
        results[q] = (dest.stat().st_size, diff.mean())
        print(f"HEIC quality={q}: {results[q][0]} bytes, mean RGB error {diff.mean():.3f}/255")
    assert results[None][1] == 0
    assert results[35][0] < results[85][0] < results[None][0]
    assert 0 < results[85][1] < results[35][1]


if __name__ == "__main__":
    pillow_heif.register_heif_opener()
    with tempfile.TemporaryDirectory() as temp:
        binary, root = Path(sys.argv[1]).resolve(), Path(temp)
        caps = invoke(binary, "capabilities")
        assert "heic" in caps["resize"]["output_formats"]
        assert caps["resize"]["heic"]["alpha_lossless"] and caps["resize"]["heic"]["lossless_default"]
        check_samples(binary, root)
        check_recipe(binary, root)
        check_quality(binary, root)
