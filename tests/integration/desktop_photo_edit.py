"""Exercise both operation orders in the Windows recipe editor and image preview."""
import json
from pathlib import Path

from PIL import Image
from playwright.sync_api import expect

from desktop_comparison import check_trial
from photo_edit import BOX, motif
from resize_cli import invoke


def exercise(page, app, cli, root, editor_dialog, preview):
    album = root / "Fotos"
    album.mkdir(parents=True)
    master = motif()
    master.save(album / "Foto.png")
    page.reload()
    page.locator("#editor-new").click()
    options = page.locator(".variant-options").first
    options.locator("summary").first.click()
    options.locator(".variant-rotation").select_option("90")
    options.locator(".variant-crop-enabled").check()
    expect(page.locator("#editor-save")).to_be_disabled()
    for name, value in (("x", 1), ("y", 2), ("width", 4), ("height", 3)):
        options.locator(".variant-crop-" + name).fill(str(value))
    for order, expected in (
        ("rotate_then_crop", master.transpose(Image.Transpose.ROTATE_270).crop(BOX)),
        ("crop_then_rotate", master.crop(BOX).transpose(Image.Transpose.ROTATE_270)),
    ):
        options.locator(".variant-edit-order").select_option(order)
        saved = root / (order + ".json")
        editor_dialog(page, app, "editor-save", saved)
        edit = json.loads(saved.read_bytes())["outputs"][0]["resize"]["photo_edit"]
        assert edit["order"] == order and edit["rotation"] == 90
        page.locator("#editor-new").click()
        editor_dialog(page, app, "editor-open", saved)
        if options.get_attribute("open") is None:
            options.locator("summary").first.click()
        expect(options.locator(".variant-edit-order")).to_have_value(order)
        target = root / order
        page.locator("#source").fill(str(album))
        page.locator("#output").fill(str(target))
        preview(page)
        text = page.locator(".photo-edit-plan")
        expect(text).to_contain_text(" → ")
        assert text.inner_text().startswith("Drehung" if order == "rotate_then_crop" else "Ausschnitt")
        reference = root / ("CLI-" + order)
        report = invoke(cli, "run", "--recipe", saved, "--input", album, "--output", reference)
        row, = report["outputs"]
        check_trial(page, page.locator(".trial-open"), row)
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("1 geschrieben")
        ref_path = Path(row["plan"]["destination"])
        actual = target / ref_path.relative_to(reference)
        assert actual.read_bytes() == ref_path.read_bytes()
        with Image.open(actual) as image:
            assert image.size == expected.size and image.convert("RGBA").tobytes() == expected.tobytes()
    page.reload()
