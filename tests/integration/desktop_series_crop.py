"""Check shared series framing in the recipe editor and exported PNGs."""
import json
import zipfile

from PIL import Image, ImageDraw
from playwright.sync_api import expect

from resize_cli import invoke


def exercise(page, app, cli, root, editor_dialog, preview):
    masters = root / "Master"
    masters.mkdir(parents=True)
    for name in ("Links", "Versetzt", "Leer"):
        image = Image.new("RGBA", (16, 16))
        if name == "Links":
            ImageDraw.Draw(image).rectangle((3, 4, 6, 6), fill=(20, 40, 60, 255))
            image.putpixel((0, 4), (90, 110, 130, 180))
        if name == "Versetzt":
            image.putpixel((7, 2), (25, 45, 70, 255))
            image.putpixel((10, 9), (33, 55, 77, 1))
        image.save(masters / (name + ".png"))
    originals = {p.name: p.read_bytes() for p in masters.iterdir()}
    archive = root / "Master.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as bundle:
        for name, data in originals.items():
            bundle.writestr(name, data)

    page.reload()
    enabled = page.locator("#editor-series-crop")
    padding = page.locator("#editor-series-padding")
    frame = page.locator("#series-crop-preview")
    page.locator("#editor-new").click()
    expect(enabled).not_to_be_checked()
    expect(padding).to_be_hidden()
    advanced = page.locator("#editor-advanced")
    if advanced.get_attribute("open") is None:
        advanced.locator("summary").click()
    enabled.check()
    expect(padding).to_have_value("0")
    padding.fill("-1")
    expect(page.locator("#editor-save")).to_be_disabled()
    padding.fill("2")
    saved = root / "Serienrezept.json"
    editor_dialog(page, app, "editor-save", saved)
    assert json.loads(saved.read_bytes())["series_crop"] == {"padding": 2}
    page.locator("#editor-new").click()
    expect(enabled).not_to_be_checked()
    editor_dialog(page, app, "editor-open", saved)
    expect(enabled).to_be_checked()
    expect(padding).to_have_value("2")

    for label, source in [("Ordner", masters), ("ZIP", archive)]:
        output = root / label
        page.locator("#source").fill(str(source))
        page.locator("#output").fill(str(output))
        preview(page)
        expect(frame).to_contain_text("Motivrahmen 11 × 8 px ab x=0, y=2")
        expect(frame).to_contain_text("2 px Rand je Seite · 15 × 12 px")
        empty = page.locator(".series-crop-empty")
        expect(empty).to_have_count(1)
        expect(empty.locator("..")).to_contain_text("Leer.png")
        expect(page.locator("#rows tr td:nth-child(2)")).to_have_text(["15 × 12"] * 3)
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("3 geschrieben", timeout=60000)
        reference = root / ("CLI-" + label)
        report = invoke(cli, "run", "--recipe", saved, "--input", source, "--output", reference)
        assert report["status"] == "completed" and len(report["outputs"]) == 3
        paths = {p.name:p for p in output.rglob("*.png")}
        assert paths.keys() == originals.keys()
        for name, path in paths.items():
            with Image.open(masters / name) as original, Image.open(path) as result:
                expected = original.crop((-2, 0, 13, 12))
                assert result.size == expected.size and result.convert("RGBA").tobytes() == expected.tobytes(), name
            assert path.read_bytes() == (reference / path.relative_to(output)).read_bytes()
        assert {p.name:p.read_bytes() for p in masters.iterdir()} == originals
    if advanced.get_attribute("open") is None:
        advanced.locator("summary").click()
    enabled.uncheck()
    expect(frame).to_be_hidden()
    plain = root / "Ohne-Zuschnitt.json"
    editor_dialog(page, app, "editor-save", plain)
    assert "series_crop" not in json.loads(plain.read_bytes())
    page.reload()
    print("Windows: Serienrahmen und Rand für Ordner und ZIP, schwacher Schatten, versetzte Details und leere Quelle geprüft.")
