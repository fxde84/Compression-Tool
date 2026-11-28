"""TIFF round trips through the public CLI, checked independently at native precision."""

import sys
import tempfile
from pathlib import Path

import numpy as np
import png
import tifffile
from PIL import Image

from icc_resize_cli import make_profile
from resize_cli import invoke, job, target, write_json


def reference(root, depth, gray, alpha, profile=None):
    channels = (1 if gray else 3) + int(alpha)
    maximum = (1 << depth) - 1
    values = np.arange(12 * channels, dtype=np.uint32).reshape(3, 4, channels)
    pixels = ((values * 4097 + 17) & maximum).astype(f"uint{depth}")
    if alpha:
        pixels[:, :, -1] = [0, 1, maximum - 1, maximum]
    if channels == 1:
        pixels = pixels[:, :, 0]
    if profile is None:
        profile, _ = make_profile(gray)
    # Orientation 6 on a non-square raster. Preserve even hidden RGB at alpha zero.
    source = root / f"source-{depth}-{gray}-{alpha}.tif"
    tifffile.imwrite(source, pixels, photometric="minisblack" if gray else "rgb",
                     extrasamples=["unassalpha"] if alpha else None, byteorder=">",
                     rowsperstrip=1, compression="deflate", metadata=None,
                     extratags=[(274, "H", 1, 6, False), (34675, "B", len(profile), profile, False)])
    return source, np.rot90(pixels, k=3), profile


def check_images(binary, root):
    for depth in (8, 16):
        for gray in (False, True):
            for alpha in (False, True):
                source, expected, profile = reference(root, depth, gray, alpha)
                before = source.read_bytes()
                exported = source.with_suffix(".png")
                result = invoke(binary, "run", source, exported)
                assert result["verified"] and result["resize_result"]["input_format"] == "tiff"
                width, height, rows, info = png.Reader(filename=str(exported)).read()
                actual = np.array([list(row) for row in rows]).reshape(expected.shape)
                assert (height, width) == expected.shape[:2] and info["bitdepth"] == depth
                assert np.array_equal(actual, expected)
                with Image.open(exported) as img:
                    assert img.info["icc_profile"] == profile

                for_scaled = source.with_name(source.stem + "-double.TIFF")
                recipe, saved = root / "job.json", root / "plan.json"
                spec = target(str(for_scaled), "percent", percent=200, allow_upscale=True, resampling="nearest")
                write_json(recipe, job((exported.name, [spec])))
                plan = invoke(binary, "plan", "--job", recipe)
                write_json(saved, plan)
                assert not for_scaled.exists()
                report = invoke(binary, "run", "--plan", saved)["outputs"][0]
                assert report["verified"] and report["compression"]["mode"] == "lossless"
                with tifffile.TiffFile(for_scaled) as tif:
                    page, = tif.pages
                    assert int(page.compression) in (8, 32946) and page.bitspersample == depth
                    assert page.tags[34675].value == profile and int(page.tags[34675].dtype) == 7
                    assert tuple(map(int, page.extrasamples)) == ((2,) if alpha else ())
                    assert np.array_equal(page.asarray(), expected.repeat(2, axis=0).repeat(2, axis=1))
                assert invoke(binary, "run", "--plan", saved)["outputs"][0]["status"] == "skipped"
                assert source.read_bytes() == before


def check_special_cases(binary, root):
    data = np.arange(12, dtype=np.uint8).reshape(3, 4)
    multi = root / "scan.tif"
    with tifffile.TiffWriter(multi) as tif:
        tif.write(data)
        tif.write(255 - data)
    destination = root / "blocked" / "scan.png"
    assert "Mehrseitig" in invoke(binary, "run", multi, destination, code=1)["message"]
    assert not destination.parent.exists()
    assoc = root / "premultiplied.tif"
    tifffile.imwrite(assoc, np.dstack([data] * 4), photometric="rgb", extrasamples=["assocalpha"])
    assert "Alpha" in invoke(binary, "plan", assoc, destination, code=1)["message"]

    source = root / "lzw.tiff"
    Image.fromarray(data).save(source, compression="tiff_lzw")
    saved, output = root / "single.json", root / "checked.tif"
    write_json(saved, invoke(binary, "plan", source, output, "--preset", "thorough"))
    assert invoke(binary, "run", "--plan", saved)["verified"]
    assert np.array_equal(tifffile.imread(output), data)

    color = np.tile(np.uint8([27, 95, 181]), (4, 6, 1))
    photo = root / "foto.tiff"
    tifffile.imwrite(photo, color, photometric="rgb")
    gallery, proof = root / "galerie.webp", root / "abzug.jpg"
    recipe = root / "ausgaben.json"
    write_json(recipe, job((photo.name, [{"destination": gallery.name},
                                        target(proof.name, "width", width=3, quality=95)])))
    report = invoke(binary, "run", "--job", recipe)
    assert all(entry["verified"] for entry in report["outputs"])
    with Image.open(gallery) as img:
        assert img.format == "WEBP" and np.array_equal(np.array(img.convert("RGB")), color)
    with Image.open(proof) as img:
        assert img.format == "JPEG" and img.size == (3, 2)
        assert np.max(np.abs(np.array(img, dtype=np.int16) - color[0, 0])) <= 2

    xmp = b'<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" dc:title="Scan"/></rdf:RDF>'
    tifffile.imwrite(source, data, extratags=[(700, "B", len(xmp), xmp, False)])
    recipe, retained = root / "meta.json", root / "meta.tiff"
    spec = target(retained.name, "width", width=4)
    spec["resize"]["metadata"] = {"xmp": True}
    write_json(recipe, job((source.name, [spec])))
    invoke(binary, "run", "--job", recipe)
    with tifffile.TiffFile(retained) as tif:
        assert b'Scan' in tif.pages[0].tags[700].value
    spec["resize"]["metadata"]["exif"] = True
    write_json(recipe, job((source.name, [spec])))
    assert "EXIF" in invoke(binary, "plan", "--job", recipe, code=1)["message"]


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_images(binary, root)
        check_special_cases(binary, root)
    print("Single-page TIFF: 8/16-bit gray and RGB, alpha, ICC, orientation, XMP, LZW and multipage preflight verified")
