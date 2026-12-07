"""Probe synthetic 8-bit RGB PSD composites with FFmpeg (on PATH) and Pillow."""

import io
from pathlib import Path
import struct
import subprocess
import tempfile

from PIL import Image


# White at partial alpha leaves white-matte interpretation out of this fixture.
# Check coloured translucent edges separately against an actual Photoshop export.
PIXELS = [(30, 180, 90, 255), (255, 255, 255, 128),
          (255, 255, 255, 0), (12, 73, 240, 255)]
PLANES = [bytes(channel) for channel in zip(*PIXELS)]


def section(data):
    return struct.pack(">I", len(data)) + data


def make_psd(layer_count, real_composite):
    # Adobe PSD v1: RGB, 2x2, 8 bits per channel, raw planar samples.
    pack = struct.pack
    header = pack(">4sH6xHIIHH", b"8BPS", 1, 4, 2, 2, 8, 3)
    # Resource 1057 holds version, hasRealMergedData, writer, reader, file version.
    version = pack(">IBIII", 1, real_composite, 0, 0, 1)
    resources = b"8BIM" + pack(">H", 1057) + b"\0\0" + section(version) + b"\0"

    channels = [0, 1, 2, -1] if layer_count < 0 else [0, 1, 2]
    record = pack(">iiiiH", 0, 0, 2, 2, len(channels))
    for channel in channels:
        record += pack(">hI", channel, 6)  # 2-byte compression tag + 4 pixels
    record += b"8BIMnorm" + bytes((255, 0, 0, 0))
    record += section(bytes(8) + b"\x01L\0\0")  # empty mask and blend ranges, layer name
    pixels = b"".join(b"\0\0" + plane for plane in PLANES[:len(channels)])
    layer_info = pack(">h", layer_count) + record + pixels
    layer_mask = section(layer_info) + section(b"")
    composite = b"\0\0" + b"".join(PLANES)
    return header + section(b"") + section(resources) + section(layer_mask) + composite


def decode(path):
    return subprocess.run([
        "ffmpeg", "-v", "error", "-nostdin", "-xerror", "-i", str(path),
        "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1",
    ], capture_output=True, timeout=15)


def main():
    with tempfile.TemporaryDirectory(prefix="psd-composite-") as directory:
        path = Path(directory) / "fixture.psd"
        for count, label in [(-1, "merged transparency"), (1, "extra channel")]:
            path.write_bytes(make_psd(count, True))
            decoded = decode(path)
            decoded.check_returncode()
            expected = bytes(value for pixel in PIXELS for value in
                             (*pixel[:3], pixel[3] if count < 0 else 255))
            if decoded.stdout != expected:
                raise ValueError(f"{label}: expected {expected.hex()}, got {decoded.stdout.hex()}")
            print(f"{label}: decoded 2x2 raster matches all 16 RGBA bytes")
            if count < 0:
                output = io.BytesIO()
                Image.frombytes("RGBA", (2, 2), decoded.stdout).save(
                    output, format="WEBP", lossless=True, exact=True)
                output.seek(0)
                with Image.open(output) as restored:
                    if restored.convert("RGBA").tobytes() != expected:
                        raise ValueError("lossless WebP changed the PSD reference pixels")
                print("lossless WebP: all 16 RGBA bytes preserved")

        # A writer can set the flag false and still supply a decodable placeholder.
        path.write_bytes(make_psd(-1, False))
        with Image.open(path) as psd:
            version, = [data for resource, _, data in psd.resources if resource == 1057]
        if version[4] != 0:
            raise ValueError("missing hasRealMergedData=false reference")
        placeholder = decode(path)
        placeholder.check_returncode()
        if len(placeholder.stdout) != 16:
            raise ValueError("expected placeholder to decode as a full raster")
        print("hasRealMergedData=false: decodable placeholder must be rejected by importer")

        path.write_bytes(make_psd(-1, True)[:-18])  # remove the entire raw composite
        if decode(path).returncode == 0:
            raise ValueError("decoder accepted a missing composite")
        print("missing composite: decoder returned an error")


if __name__ == "__main__":
    main()
