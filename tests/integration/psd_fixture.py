"""Build a small layered RGB8 PSD and its independently drawn reference raster."""
import struct

from PIL import Image, ImageCms, ImageDraw


def section(data):
    return struct.pack(">I", len(data)) + data


def resource(identifier, data):
    return b"8BIM" + struct.pack(">H", identifier) + b"\0\0" + section(data) + bytes(len(data) % 2)


def layer(name, image, hidden=False):
    width, height = image.size
    channels = [b"\0\0" + band.tobytes() for band in image.split()]
    record = struct.pack(">4iH", 0, 0, height, width, len(channels))
    for channel_id, channel in zip((0, 1, 2, -1), channels):
        record += struct.pack(">hI", channel_id, len(channel))
    title = bytes([len(name)]) + name
    extra = section(b"") + section(b"") + title + bytes(-len(title) % 4)
    record += b"8BIMnorm" + bytes((255, 0, 2 if hidden else 0, 0)) + section(extra)
    return record, b"".join(channels)


def encode_rows(bands, size):
    width, height = size
    rows = []
    for band in bands:
        for y in range(height):
            row = band[y * width:(y + 1) * width]
            if len(set(row)) == 1:
                rows.append(bytes((257 - width, row[0])))
            else:
                rows.append(bytes((width - 1,)) + row)
    return b"".join(struct.pack(">H", len(row)) for row in rows) + b"".join(rows)


def write_fixture(path, *, compressed=True, transparent=True, real_composite=True):
    size = 40, 28
    background = (0, 0, 0, 0) if transparent else (240, 218, 180, 255)
    expected = Image.new("RGBA", size, background)
    draw = ImageDraw.Draw(expected)
    draw.ellipse((2, 1, 37, 26), fill=(0, 255, 255, 85 if transparent else 255))
    draw.ellipse((5, 3, 34, 24), fill=(0, 0, 255, 170 if transparent else 255))
    draw.rectangle((10, 7, 29, 20), fill=(93, 26, 169, 255))
    icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    expected.info["icc_profile"] = icc

    visible = layer(b"Motif", expected)
    hidden = layer(b"Hidden red", Image.new("RGBA", size, (255, 0, 0, 255)), hidden=True)
    records, pixels = zip(hidden, visible)
    count = -2 if transparent else 2
    info = struct.pack(">h", count) + b"".join(records) + b"".join(pixels)
    layers = section(info + bytes(len(info) % 2)) + section(b"")

    # Photoshop stores merged RGB on white. Layer pixels and the reference stay straight.
    white = Image.new("RGBA", size, "white")
    merged = Image.alpha_composite(white, expected).convert("RGB")
    bands = [band.tobytes() for band in merged.split()]
    if transparent:
        bands.append(expected.getchannel("A").tobytes())
    # A saved selection is independent of the transparency of the finished image.
    bands.append(bytes((x * 19 + y * 7) % 256 for y in range(size[1]) for x in range(size[0])))
    names = (b"\x0cTransparency" if transparent else b"") + b"\x09Selection"
    version = struct.pack(">IBIII", 1, real_composite, 0, 0, 1)
    resources = resource(1057, version) + resource(1039, icc) + resource(1006, names)
    header = struct.pack(">4sH6xHIIHH", b"8BPS", 1, len(bands), size[1], size[0], 8, 3)
    composite = (b"\0\1" + encode_rows(bands, size)) if compressed else (b"\0\0" + b"".join(bands))
    path.write_bytes(header + section(b"") + section(resources) + section(layers) + composite)
    return expected
