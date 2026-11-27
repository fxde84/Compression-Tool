"""Generate HEIC stills with libheif and compare the CLI with a separate HEVC decoder."""

import argparse
import hashlib
import shutil
import tempfile
from pathlib import Path

import numpy as np
import pillow_heif
from PIL import Image

from exif_resize_cli import LAYOUT, reference
from icc_resize_cli import make_profile
from metadata_resize_cli import DATE, camera, packet
from resize_cli import invoke, job, target, write_json


def check_orientations(binary, root):
    image = reference(LAYOUT[1], 16)
    profile, _ = make_profile()
    for orientation, layout in LAYOUT.items():
        source = root / f"camera-{orientation}.heic"
        image.save(source, format="HEIF", quality=-1, chroma=444,
                   icc_profile=profile, exif=camera(orientation).tobytes(),
                   xmp=packet(orientation, image.width, image.height) + (b"\0" if orientation == 6 else b""))
        before = source.read_bytes()
        with Image.open(source) as independent:
            expected = np.array(independent.convert("RGB"))
        assert expected.shape == np.array(reference(layout, 16)).shape
        # Known central colour patches also verify the reference decoder's display orientation.
        delta = np.abs(expected.astype(int) - np.array(reference(layout, 16)).astype(int))
        assert delta[8::16, 8::16].max() <= 3
        paths, specs = [], []
        for ext in ("png", "avif", "jpg", "heic"):
            dest = root / f"out-{orientation}.{ext}"
            spec = target(dest.name, "width", width=expected.shape[1],
                          quality=98 if ext == "jpg" else None)
            spec["resize"]["metadata"] = {"exif": True, "xmp": True}
            paths.append(dest)
            specs.append(spec)
        recipe, saved = root / "job.json", root / "plan.json"
        write_json(recipe, job((source.name, specs)))
        plan = invoke(binary, "plan", "--job", recipe)
        write_json(saved, plan)
        assert not any(p.exists() for p in paths)
        assert plan["inputs"][0]["outputs"][0]["resize"]["heic_container_orientation"]
        report = invoke(binary, "run", "--plan", saved)
        assert all(row["verified"] and row["resize_result"]["input_format"] == "heic"
                   for row in report["outputs"])
        for path in paths:
            with Image.open(path) as exported:
                actual = np.array(exported.convert("RGB"))
                delta = np.abs(expected.astype(int) - actual.astype(int))
                assert delta.max() <= (8 if path.suffix == ".jpg" else 2), (orientation, path, delta.max())
                assert exported.info["icc_profile"] == profile
                if path.suffix == ".heic":  # pillow-heif can remove the display orientation on open.
                    raw = Image.Exif()
                    raw.load(pillow_heif.open_heif(path).info["exif"])
                    assert raw[274] == 1
                else:
                    assert exported.getexif()[274] == 1
                assert exported.getexif().get_ifd(34665)[36867] == DATE
                xmp = exported.info.get("xmp") or exported.info.get("XML:com.adobe.xmp")
                assert xmp and "Flo" in str(xmp)
        assert source.read_bytes() == before


def check_exif_only(binary, root):
    source = root / "informational-exif.heic"
    image = reference(LAYOUT[1], 16)
    # Pass an Exif object to store the tag without asking libheif to rotate the item.
    image.save(source, format="HEIF", quality=-1, chroma=444, exif=camera(6),
               color_primaries=1, transfer_characteristics=13, save_nclx_profile=True)
    data = source.read_bytes()
    assert b"irot" not in data and b"imir" not in data
    dest = root / "half.png"
    spec = target(dest.name, "percent", percent=50, resampling="nearest")
    spec["resize"]["metadata"] = {"exif": True}
    recipe = root / "half.json"
    write_json(recipe, job((source.name, [spec])))
    plan = invoke(binary, "plan", "--job", recipe)
    assert plan["inputs"][0]["outputs"][0]["resize"]["exif_orientation"] == 6
    invoke(binary, "run", "--job", recipe)
    with Image.open(dest) as exported:
        assert exported.size == (24, 16) and exported.getexif()[274] == 1
        delta = np.abs(np.array(exported, dtype=int) - np.array(reference(LAYOUT[1], 8), dtype=int))
        assert delta[4::8, 4::8].max() <= 3


def check_color_and_grid(binary, root):
    source, dest = root / "grid.heic", root / "grid.png"
    with Image.open(Path(__file__).resolve().parents[1] / "fixtures" / "avif-astronaut.png") as photo:
        photo.convert("RGB").save(source, format="HEIF", tile_size=64, quality=90, chroma=444,
                                  color_primaries=1, transfer_characteristics=13,
                                  matrix_coefficients=1, save_nclx_profile=True)
    assert b"grid" in source.read_bytes()
    invoke(binary, "run", source, dest)
    with Image.open(source) as original, Image.open(dest) as exported:
        delta = np.abs(np.array(original.convert("RGB"), dtype=int) - np.array(exported, dtype=int))
        assert delta.max() <= 3, delta.max()

    source, dest = root / "p3.heic", root / "srgb.png"
    reference(LAYOUT[1], 16).save(source, format="HEIF", quality=-1, chroma=444,
                                  color_primaries=12, transfer_characteristics=13,
                                  matrix_coefficients=1, save_nclx_profile=True)
    with Image.open(source) as original:
        assert original.info["nclx_profile"]["color_primaries"] == 12
        coded = np.array(original.convert("RGB"), dtype=float)[8::16, 8::16] / 255
    # Display P3 and sRGB share the D65 white and transfer curve, with different primaries.
    linear_p3 = np.where(coded <= 0.04045, coded / 12.92, ((coded + 0.055) / 1.055) ** 2.4)
    matrix = np.array([[1.22494, -0.22494, 0], [-0.04206, 1.04206, 0],
                       [-0.01964, -0.07864, 1.09827]])
    linear = np.clip(linear_p3 @ matrix.T, 0, 1)
    expected = 255 * np.where(linear <= 0.0031308, linear * 12.92, 1.055 * linear ** (1 / 2.4) - 0.055)
    invoke(binary, "run", source, dest)
    with Image.open(dest) as exported:
        actual = np.array(exported, dtype=int)[8::16, 8::16]
        assert np.abs(actual - expected).max() <= 3, (actual, expected)


def check_stills(binary, root):
    source, dest = root / "camera.heif", root / "share.jpg"
    image = reference(LAYOUT[1], 16)
    image.save(source, format="HEIF", quality=95, chroma=444, save_nclx_profile=True,
               color_primaries=1, transfer_characteristics=13, matrix_coefficients=1)
    report = invoke(binary, "run", source, dest, "--jpeg-quality", "92")
    assert report["verified"] and report["resize_result"]["output_format"] == "jpeg"
    with Image.open(source) as original, Image.open(dest) as converted:
        diff = np.abs(np.array(original.convert("RGB"), dtype=int) - np.array(converted, dtype=int))
        assert diff[8::16, 8::16].max() <= 5

    alpha = np.zeros((32, 48), dtype="uint8")
    alpha[:, 16:32], alpha[:, 32:] = 77, 255
    image.putalpha(Image.fromarray(alpha))
    image.save(source, format="HEIF", quality=-1, chroma=444,
               color_primaries=1, transfer_characteristics=13, save_nclx_profile=True)
    png = root / "alpha.png"
    invoke(binary, "run", source, png)
    with Image.open(source) as original, Image.open(png) as exported:
        assert original.getchannel("A").tobytes() == exported.getchannel("A").tobytes()
    premultiplied = image.convert("RGBa")
    pillow_heif.from_bytes("RGBa", image.size, premultiplied.tobytes()).save(source)
    assert b"prem" in source.read_bytes()
    blocked = root / "blocked" / "out.png"
    err = invoke(binary, "run", source, blocked, code=1)
    assert "vormultipliziert" in err["message"] and not blocked.parent.exists()
    image.save(source, format="HEIF", save_all=True, append_images=[image.transpose(Image.Transpose.FLIP_LEFT_RIGHT)])
    err = invoke(binary, "run", source, blocked, code=1)
    assert "Sammlung" in err["message"] and not blocked.parent.exists()
    high = Image.fromarray(np.full((64, 64), 32768, dtype=np.uint16))
    high.save(source, format="HEIF", bit_depth=10)
    assert pillow_heif.open_heif(source).info["bit_depth"] == 10
    err = invoke(binary, "run", source, blocked, code=1)
    assert "8 Bit" in err["message"] and not blocked.parent.exists()
    image.convert("RGB").save(source, format="HEIF", save_nclx_profile=True,
                              color_primaries=9, transfer_characteristics=16, matrix_coefficients=9)
    err = invoke(binary, "plan", source, blocked, code=1)
    assert "HDR" in err["message"] and not blocked.parent.exists()
    assert "JPEG" in invoke(binary, "plan", source, dest, "--webp-lossy", "90", code=1)["message"]


def check_camera_samples(binary, root, photo, auxiliary):
    assert hashlib.sha256(photo.read_bytes()).hexdigest() == "d9b9ebe21c4127080414f2b86f6ecb900dc2ca902be82b39be93b61ccb622680"
    assert hashlib.sha256(auxiliary.read_bytes()).hexdigest() == "e760c80eed310e4f27c092d5487693ca8e104e7cc01d25ba4828deb28f679676"
    dest = root / "camera-original.png"
    spec = target(dest.name, "percent", percent=100)
    spec["resize"]["metadata"] = {"exif": True, "xmp": True}
    recipe = root / "photo.json"
    local_source = root / "iphone-11.heic"
    shutil.copyfile(photo, local_source)
    heic = root / "camera-copy.heic"
    write_json(recipe, job((local_source.name, [spec, {**spec, "destination": heic.name}])))
    report = invoke(binary, "run", "--job", recipe)
    assert all(row["verified"] for row in report["outputs"])
    with Image.open(photo) as original, Image.open(dest) as exported:
        assert original.size == exported.size == (2566, 3313)
        assert exported.info["icc_profile"] == original.info["icc_profile"]
        assert exported.getexif()[272] == original.getexif()[272] == "iPhone 11 Pro Max"
        assert exported.getexif().get_ifd(34665)[36867] == original.getexif().get_ifd(34665)[36867]
        assert exported.info["XML:com.adobe.xmp"]
        delta = np.abs(np.array(original.convert("RGB"), dtype=np.int16) - np.array(exported, dtype=np.int16))
        mean, p99 = delta.mean(), np.percentile(delta, 99)
        print(f"Camera original vs libheif: mean {mean:.3f}, 99th percentile {p99:.0f} / 255")
        assert mean <= 0.8 and p99 <= 4
        with Image.open(heic) as copy:
            assert copy.size == exported.size and copy.info["bit_depth"] == 8
            assert copy.convert("RGB").tobytes() == exported.convert("RGB").tobytes()
            assert copy.info["icc_profile"] == original.info["icc_profile"]
            assert copy.getexif().get_ifd(34665)[36867] == original.getexif().get_ifd(34665)[36867]
            assert copy.info["xmp"] == exported.info["XML:com.adobe.xmp"].encode("utf-8")
    blocked = root / "unsupported" / "camera.png"
    err = invoke(binary, "run", auxiliary, blocked, code=1)
    assert "zusätzliches Bild" in err["message"] and not blocked.parent.exists()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--camera-samples", nargs=2, type=Path, metavar=("SDR_HEIC", "AUX_HEIC"))
    args = parser.parse_args()
    pillow_heif.register_heif_opener()
    binary = args.binary.resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_orientations(binary, root)
        check_exif_only(binary, root)
        check_color_and_grid(binary, root)
        check_stills(binary, root)
        if args.camera_samples:
            check_camera_samples(binary, root, *args.camera_samples)
    print("HEIC input: orientations, EXIF/XMP, ICC/Display P3, grid, alpha, JPEG/PNG/AVIF/HEIC and input limits verified")
