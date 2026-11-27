"""Vergleicht zwei libwebp-Einstellungen am selben synthetischen PNG."""

import unittest
from io import BytesIO

import PIL
from PIL import Image, ImageCms, features


class WebPExactTest(unittest.TestCase):
    def test_lossless_rgba(self):
        # Je zwei vollständig transparente, halbtransparente und deckende Pixel.
        pixels = [
            (241, 23, 179, 0), (17, 211, 83, 0), (11, 79, 151, 64),
            (239, 97, 31, 192), (255, 253, 251, 255), (19, 23, 29, 255),
        ]
        source = Image.new("RGBA", (3, 2))
        source.putdata(pixels)
        profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
        exif = Image.Exif()
        exif[274] = 6  # Orientation
        png = BytesIO()
        source.save(png, "PNG", icc_profile=profile, exif=exif)
        png.seek(0)

        with Image.open(png) as reference:
            self.assertEqual(list(reference.get_flattened_data()), pixels)
            for exact in (False, True):
                with self.subTest(exact=exact):
                    webp = BytesIO()
                    reference.save(
                        webp, "WEBP", lossless=True, exact=exact, method=4,
                        icc_profile=reference.info["icc_profile"],
                        exif=reference.info["exif"],
                    )
                    webp.seek(0)
                    with Image.open(webp) as result:
                        self.assertEqual(result.size, reference.size)
                        self.assertEqual(result.mode, "RGBA")
                        self.assertEqual(result.info["icc_profile"], profile)
                        self.assertEqual(result.getexif()[274], 6)
                        decoded = list(result.get_flattened_data())

                    changed = sum(a != b for a, b in zip(pixels, decoded))
                    print(f"Pillow {PIL.__version__}, libwebp {features.version('webp')}, "
                          f"exact={exact}: {changed}/{len(pixels)} RGBA pixels changed")
                    for before, after in zip(pixels, decoded):
                        self.assertEqual(before[3], after[3])
                        if before[3] or exact:
                            self.assertEqual(before, after)


if __name__ == "__main__":
    unittest.main()
