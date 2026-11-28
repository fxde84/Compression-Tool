"""Check native JXL samples and reversible JPEG archives through the public CLI."""

import struct
import sys
import tempfile
from pathlib import Path

import imagecodecs
import numpy as np
from PIL import Image

from icc_resize_cli import make_profile
from metadata_resize_cli import DATE, camera, packet, save_source
from resize_cli import invoke, job, target, write_json
from tiff_cli import reference


def profile_for_jxl(gray=False):
    profile, _ = make_profile(gray)
    if gray:
        return profile
    # A reproducible private ICC tag spanning two JPEG APP2 segments.
    rng = np.random.default_rng(42)
    return profile.replace(b"data" + bytes(70000), b"data" + bytes(4) + rng.bytes(69996))


def boxes(data):
    while data:
        size, kind = struct.unpack_from(">I4s", data)
        assert 8 <= size <= len(data)
        yield kind, data[8:size]
        data = data[size:]


def check_pixels(binary, root):
    for depth in (8, 16):
        for gray in (False, True):
            for alpha in (False, True):
                profile = profile_for_jxl(gray)
                source, expected, _ = reference(root, depth, gray, alpha, profile)
                dest = source.with_suffix(".JXL")
                report = invoke(binary, "run", source, dest)
                assert report["verified"] and report["compression"]["mode"] == "lossless"
                actual = imagecodecs.jpegxl_decode(dest.read_bytes())
                assert actual.dtype == expected.dtype and np.array_equal(actual, expected)
                assert imagecodecs.jpegxl_decode(dest.read_bytes(), _info=True)["iccprofile"] == profile

    example = Path(__file__).resolve().parents[1] / "fixtures" / "avif-astronaut.png"
    with Image.open(example) as photo:
        photo = photo.convert("RGB")
    source = root / "camera.png"
    save_source(source, photo, camera(6), packet(6, *photo.size, padding=69000), profile_for_jxl())
    output = target("scaled.jxl", "width", width=photo.height // 2, resampling="nearest")
    output["resize"]["metadata"] = {"exif": True, "xmp": True}
    recipe, saved = root / "recipe.json", root / "plan.json"
    write_json(recipe, job((source.name, [output, {"destination": "full.jxl"}])))
    write_json(saved, invoke(binary, "plan", "--job", recipe))
    report = invoke(binary, "run", "--plan", saved)
    assert all(row["verified"] for row in report["outputs"])
    oriented = photo.transpose(Image.Transpose.ROTATE_270)
    data = (root / "scaled.jxl").read_bytes()
    actual = imagecodecs.jpegxl_decode(data)
    expected = oriented.resize((oriented.width // 2, oriented.height // 2), Image.Resampling.NEAREST)
    assert np.array_equal(actual, np.array(expected))
    metadata = dict(boxes(data))
    exif = Image.Exif()
    exif.load(metadata[b"Exif"][4:])
    assert exif.get(274, 1) == 1 and exif.get_ifd(34665)[36867] == DATE
    assert b"Flo" in metadata[b"xml "] and len(metadata[b"xml "]) > 65535
    full = (root / "full.jxl").read_bytes()
    assert np.array_equal(imagecodecs.jpegxl_decode(full), np.array(oriented))
    assert {b"Exif", b"xml "}.isdisjoint(dict(boxes(full)))
    assert invoke(binary, "run", "--plan", saved)["outputs"][0]["status"] == "skipped"
    blocked = root / "blocked" / "photo.jpg"
    assert "JPEG" in invoke(binary, "run", root / "full.jxl", blocked, code=1)["message"]
    assert not blocked.exists()
    # The reference decoder rejects ICC streams expanding by more than 256:1.
    src, _, _ = reference(root, 8, False, False)
    bad = root / "blocked" / "icc.jxl"
    assert "ICC" in invoke(binary, "run", src, bad, code=1)["message"]
    assert not bad.exists()


def check_archive(binary, root):
    photo = Image.fromarray(np.arange(31 * 43 * 3, dtype="uint8").reshape(31, 43, 3))
    for progressive in (False, True):
        src = root / f"original-{progressive}.jpg"
        src_photo = photo if progressive else photo.convert("L")
        src_photo.save(src, quality=87, progressive=progressive, exif=camera(6),
                       xmp=packet(6, *photo.size), icc_profile=profile_for_jxl(not progressive),
                       comment=b"Archivtest mit Originalkommentar")
        original = src.read_bytes()
        archive = src.with_suffix(".jxl")
        plan = invoke(binary, "plan", src, archive, "--preset", "thorough")
        assert plan["operation"] == "archive_jpeg_to_jxl" and not archive.exists()
        saved = root / "archive-plan.json"
        write_json(saved, plan)
        report = invoke(binary, "run", "--plan", saved)
        assert report["verified"] and report["reason"] == "jpeg_reconstruction_verified"
        assert imagecodecs.jpegxl_decode_jpeg(archive.read_bytes()) == original
        explicit = root / f"pixel-{progressive}.jxl"
        recipe = root / "jpeg-input.json"
        plain = root / f"plain-{progressive}.jpg"
        src_photo.save(plain, progressive=progressive, exif=camera(6))
        write_json(recipe, job((plain.name, [
            {"destination": plain.with_suffix(".jxl").name},
            target(explicit.name, "percent", percent=100, resampling="nearest"),
        ])))
        reports = invoke(binary, "run", "--job", recipe)["outputs"]
        assert reports[0]["reason"] == "jpeg_reconstruction_verified" and reports[1]["verified"]
        assert reports[1]["plan"]["operation"] == "resize_to_jxl_lossless"
        assert imagecodecs.jpegxl_decode(explicit.read_bytes()).shape[:2] == (photo.width, photo.height)
        invoke(binary, "run", explicit, root / "pixel-original.jpg", code=1)
        assert not (root / "pixel-original.jpg").exists()
        for name, data in (("own", archive.read_bytes()), ("external", imagecodecs.jpegxl_encode_jpeg(original))):
            other = root / f"{name}-{progressive}.jxl"
            other.write_bytes(data)
            recovered = other.with_suffix(".jpeg")
            assert invoke(binary, "run", other, recovered)["reason"] == "jpeg_reconstructed"
            assert recovered.read_bytes() == original
        assert src.read_bytes() == original
        damaged = root / "truncated.jxl"
        damaged.write_bytes(archive.read_bytes()[:len(archive.read_bytes()) // 2])
        output = root / "damaged.jpg"
        invoke(binary, "run", damaged, output, code=1)
        assert not output.exists()


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        check_pixels(binary, root)
        check_archive(binary, root)
    print("JPEG XL: eight sample layouts, oriented photo, metadata and byte-exact JPEG archives verified")
