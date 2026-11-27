"""Check the production AVIF export with Pillow's separately built AVIF decoder."""

import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image

from icc_resize_cli import make_profile
from metadata_resize_cli import camera, packet, save_source
from resize16_cli import write_png
from resize_cli import invoke, job, target, write_json


def check_samples(binary, root):
    y, x = np.indices((16, 16))
    rgb = np.dstack([(17*x + 7*y) % 256, (43*x + 3*y) % 256, (11*x + 51*y) % 256]).astype("uint8")
    alpha = np.array([0, 1, 127, 255], dtype="uint8")[(x+y) % 4]
    for mode, pixels in (("RGB", rgb), ("RGBA", np.dstack((rgb, alpha))),
                         ("opaque", np.dstack((rgb, np.full_like(alpha, 255)))),
                         ("L", rgb[:, :, 0]), ("LA", np.dstack((rgb[:, :, 0], alpha)))):
        source = root / f"{mode}.png"
        original = Image.fromarray(pixels)
        profile, _ = make_profile(mode in ("L", "LA"))
        save_source(source, original, icc=profile)
        output = source.with_suffix(".avif")
        saved = root / "single-plan.json"
        write_json(saved, invoke(binary, "plan", source, output))
        assert not output.exists()
        report = invoke(binary, "run", "--plan", saved)
        assert report["verified"] and report["compression"]["mode"] == "lossless"
        with Image.open(output) as img:
            assert img.format == "AVIF" and img.n_frames == 1
            assert ("A" in img.getbands()) == ("A" in original.getbands())
            assert img.convert("RGBA").tobytes() == original.convert("RGBA").tobytes(), mode
            assert img.info["icc_profile"] == profile
        assert invoke(binary, "run", source, output)["status"] == "skipped"
        if mode == "RGBA":
            for q in (0, 75, 100):
                dest = root / f"alpha-{q}.avif"
                report = invoke(binary, "run", source, dest, "--avif-lossy", str(q))
                assert report["verified"] and report["compression"]["mode"] == "lossy"
                with Image.open(dest) as img:
                    assert np.array_equal(np.array(img.getchannel("A")), alpha)
                    assert img.info["icc_profile"] == profile


def check_batch(binary, root):
    img = Image.fromarray(np.arange(6*9*3, dtype="uint8").reshape(6, 9, 3))
    expected = img.transpose(Image.Transpose.ROTATE_270).resize((12, 18), Image.Resampling.NEAREST)
    photo = root / "camera.png"
    save_source(photo, img, camera(6), packet(6, 9, 6))
    before = photo.read_bytes()
    spec = target("view.AVIF", "percent", percent=200, allow_upscale=True, resampling="nearest")
    spec["resize"]["metadata"] = {"exif": True, "xmp": True}
    recipe, saved = root / "job.json", root / "plan.json"
    write_json(recipe, job((photo.name, [spec, {"destination": "plain.avif"}])))
    write_json(saved, invoke(binary, "plan", "--job", recipe))
    assert invoke(binary, "run", "--plan", saved)["status"] == "completed"
    with Image.open(root / "view.AVIF") as resized:
        assert resized.size == expected.size and resized.convert("RGB").tobytes() == expected.tobytes()
        assert resized.getexif()[274] == 1 and resized.getexif()[271] == "Reference Camera"
        assert b"Flo" in resized.info["xmp"]
    with Image.open(root / "plain.avif") as plain:
        assert not plain.getexif() and "xmp" not in plain.info
    assert photo.read_bytes() == before
    assert "AVIF-Eingabe" in invoke(binary, "plan", root / "plain.avif", root / "back.png", code=1)["message"]
    for ext in ("jpg", "webp", "tif"):
        source = root / f"source.{ext}"
        dest = root / f"from-{ext}.avif"
        if ext == "tif":
            img.save(source)
        else:
            save_source(source, img)
        spec = target(dest.name, "width", width=img.width)
        preview = target(f"from-{ext}.png", "width", width=img.width)
        write_json(recipe, job((source.name, [spec, preview])))
        assert invoke(binary, "run", "--job", recipe)["status"] == "completed"
        with Image.open(dest) as encoded, Image.open(root / preview["destination"]) as reference:
            assert encoded.convert("RGB").tobytes() == reference.convert("RGB").tobytes()

    deep = root / "deep.png"
    write_png(deep, [[(1, 511, 65535, 0)]])
    dest = root / "forbidden.avif"
    assert "16-Bit" in invoke(binary, "run", deep, dest, code=1)["message"]
    assert not dest.exists()


def check_photo(binary, root):
    source = Path(__file__).resolve().parents[1] / "fixtures" / "avif-astronaut.png"
    with Image.open(source) as original:
        pixels = np.array(original, dtype=np.int16)
    results = []
    for label, options in (("lossless", []), ("quality85", ["--avif-lossy", "85"]),
                           ("quality35", ["--avif-lossy", "35"])):
        dest = root / f"{label}.avif"
        report = invoke(binary, "run", source, dest, *options)
        with Image.open(dest) as img:
            diff = np.abs(np.array(img.convert("RGB"), dtype=np.int16) - pixels)
        results.append((report["output_bytes"], diff.mean()))
        print(f"{label}: {dest.stat().st_size} bytes, mean absolute RGB error {diff.mean():.3f}/255")
    assert results[0][1] == 0
    assert 0 < results[2][0] < results[1][0] < results[0][0]
    assert 0 < results[1][1] < results[2][1]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        binary, root = Path(sys.argv[1]).resolve(), Path(temp)
        check_samples(binary, root)
        check_batch(binary, root)
        check_photo(binary, root)
