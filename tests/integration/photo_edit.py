"""Verify native rotation/crop order against independent image operations and MCP."""
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageOps, ImageSequence

from mcp_client import McpClient
from resize_cli import invoke, write_json

RECT = {"x": 1, "y": 2, "width": 4, "height": 3}
BOX = (1, 2, 5, 5)


def motif():
    image = Image.new("RGBA", (9, 6))
    image.putdata([(x * 19, y * 31, x + y, (0, 3, 255)[(x+y) % 3])
                   for y in range(6) for x in range(9)])
    return image


def output(folder, degrees, crop=None, order="rotate_then_crop", size=None):
    edit = {"rotation": degrees, "order": order}
    if crop is not None:
        edit["crop"] = crop
    return {"folder": folder, "resize": {"photo_edit": edit, "size": size or {"mode": "original"},
                                         "resampling": "nearest"}}


def run(cli, server, root):
    # The standalone Windows window test imports only the Pillow fixture above.
    import png
    from mcp_jobs import finished

    album = root / "Album"
    album.mkdir()
    original = motif()
    exif = Image.Exif()
    exif[274] = 6
    original.save(album / "Motiv.png", exif=exif)
    visible = ImageOps.exif_transpose(Image.open(album / "Motiv.png"))
    rect = visible.crop(BOX)
    clockwise = visible.transpose(Image.Transpose.ROTATE_270)
    expected = {
        "Drehen-Zuschnitt": clockwise.crop(BOX),
        "Zuschnitt-Drehen": rect.transpose(Image.Transpose.ROTATE_270),
        "Halbe-Drehung": visible.transpose(Image.Transpose.ROTATE_180),
        "Links": visible.transpose(Image.Transpose.ROTATE_90),
        "Ausschnitt": rect,
        "Skaliert": clockwise.crop(BOX).resize((2, 2), Image.Resampling.NEAREST),
    }
    recipe = {"schema_version": 1, "outputs": [
        output("Drehen-Zuschnitt", 90, RECT),
        output("Zuschnitt-Drehen", 90, RECT, "crop_then_rotate"),
        output("Halbe-Drehung", 180), output("Links", 270), output("Ausschnitt", 0, RECT),
        output("Skaliert", 90, RECT, size={"mode": "box", "width": 2, "height": 2, "fit": "stretch"}),
    ]}
    settings = root / "recipe.json"
    write_json(settings, recipe)
    target = root / "CLI"
    plan = invoke(cli, "plan", "--recipe", settings, "--input", album, "--output", target)
    saved = root / "plan.json"
    write_json(saved, plan)
    assert not target.exists()
    assert invoke(cli, "run", "--plan", saved)["status"] == "completed"
    mcp = root / "MCP"
    mcp.mkdir()
    with McpClient([server, "--source-root", album.parent, "--output-root", mcp]) as client:
        checked = client.call("plan_job", {"recipe": recipe, "input": album.name, "output": "Fotos"})
        started = client.call("run_job", {"plan_id": checked["plan_id"]})
        assert finished(client, started["job_id"])["status"] == "completed"
    for row in plan["inputs"][0]["outputs"]:
        path = Path(row["destination"])
        ref = expected[path.parent.name]
        assert (row["resize"]["output_width"], row["resize"]["output_height"]) == ref.size
        with Image.open(path) as image:
            assert image.convert("RGBA").tobytes() == ref.tobytes(), path
        assert path.read_bytes() == (mcp / "Fotos" / path.relative_to(target)).read_bytes()
    for change in ({"rotation": 45}, {"crop": dict(RECT, width=0)}, {"crop": dict(RECT, x=4294967295)}):
        write_json(settings, {"schema_version": 1, "outputs": [{"resize": {
            "size": {"mode": "original"}, "photo_edit": change}}]})
        bad = root / "Invalid"
        assert invoke(cli, "plan", "--recipe", settings, "--input", album, "--output", bad, code=1)["status"] == "error"
        assert not bad.exists()

    # Compare all 16 bits, including the hidden colors of fully transparent pixels.
    deep = root / "RGBA16.png"
    pixels = [[(x*1003+y, 65535-y*411, x+y*701, (0, 1, 65535)[(x+y)%3])
               for x in range(9)] for y in range(6)]
    with deep.open("wb") as stream:
        png.Writer(9, 6, greyscale=False, alpha=True, bitdepth=16).write(
            stream, ([sample for pixel in row for sample in pixel] for row in pixels))
    write_json(settings, {"schema_version": 1, "outputs": [output("16Bit", 90, RECT)]})
    assert invoke(cli, "run", "--recipe", settings, "--file", deep, "--output", target)["status"] == "completed"
    rotated = list(zip(*reversed(pixels)))
    expected_deep = [tuple(sample for px in row[1:5] for sample in px) for row in rotated[2:5]]
    w, h, rows, info = png.Reader(bytes=(target / "16Bit" / deep.name).read_bytes()).asRGBA()
    assert (w, h) == (4, 3) and info["bitdepth"] == 16 and list(map(tuple, rows)) == expected_deep

    # Equal-sized animated frames must still rotate, including on the GIF repack fast path.
    frames = [Image.new("RGB", (6, 6), color) for color in ("red", "blue")]
    for frame in frames:
        frame.putpixel((1, 2), (0, 255, 0))
    animation = root / "Anim.gif"
    frames[0].save(animation, save_all=True, append_images=frames[1:], duration=[100, 200], loop=2)
    write_json(settings, {"schema_version": 1, "outputs": [output("GIF", 180)]})
    assert invoke(cli, "run", "--recipe", settings, "--file", animation, "--output", target)["status"] == "completed"
    with Image.open(target / "GIF" / animation.name) as gif:
        assert gif.n_frames == 2 and gif.info["loop"] == 2
        for index, frame in enumerate(ImageSequence.Iterator(gif)):
            assert frame.info["duration"] == [100, 200][index]
            assert frame.convert("RGB").tobytes() == frames[index].transpose(Image.Transpose.ROTATE_180).tobytes()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), Path(tmp))
    print("Photo edits: both orders, orientation, native samples, bounds, scaling, GIF frames and CLI/MCP parity passed.")
