"""Recreate the two camera photos and fixed ZIP timestamps for the naming test."""
import io
import struct
import sys
import zipfile
from pathlib import Path

from PIL import Image


def write_album(path):
    with Image.open(Path(__file__).resolve().parents[1] / "avif-astronaut.png") as image, zipfile.ZipFile(path, "w") as album:
        for folder, x, orientation, title, capture in [
            ("See", 16, 1, "", "2024:03:01 00:04:05"),
            ("Küste", 0, 6, "Steg am See", "2024:02:29 23:58:07"),
        ]:
            exif = Image.Exif()
            exif.endian = ">"
            exif[274] = orientation
            exif[34665] = {36867: capture}
            if title:
                exif[40091] = (title + chr(0)).encode("utf-16-le")
            jpeg = io.BytesIO()
            image.crop((x, 0, x + 96, 80)).save(jpeg, "JPEG", quality=85, subsampling=0, exif=exif)
            entry = zipfile.ZipInfo(f"Sommerreise/{folder}/DSC_4822.jpg", (2015, 4, 5, 12, 0, 0))
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            entry.extra = struct.pack("<HHBiii", 0x5455, 13, 7, 1262304000, 951782400, 946684801)
            album.writestr(entry, jpeg.getvalue())
            entry.extra = struct.pack("<HHBi", 0x5455, 5, 7, 1262304000)


if __name__ == "__main__":
    write_album(Path(sys.argv[1]))
