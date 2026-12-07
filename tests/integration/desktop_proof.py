"""Verify the paged Windows proof sheet against actual folder and ZIP exports."""
import io
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw
from playwright.sync_api import expect

from desktop_comparison import byte_label, canvas_matches, change_label
from psd_cli import verify_webp
from psd_fixture import write_fixture
from resize_cli import invoke, write_json


def fixture(root):
    folder = root / "Album"
    files = []
    for i, width in enumerate((80, 48, 96, 48, 64, 48, 88)):
        group = folder / ("Nord" if i < 4 else "Süd")
        group.mkdir(parents=True, exist_ok=True)
        path = group / (f"Motiv-{i}.jpg" if i == 6 else f"Motiv-{i}.png")
        image = Image.new("RGBA", (width, 48), (0, 0, 0, 0))
        paint = ImageDraw.Draw(image)
        paint.rectangle((6, 8, width - 7, 40), fill=(20 + 20 * i, 75, 110, 255))
        paint.rectangle((12, 14, width - 13, 30), fill=(48, 160, 15 + i, 128))
        if path.suffix == ".jpg":
            image = image.convert("RGB")
        image.save(path)
        files.append(path)
    archive = root / "Album.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        for path in reversed(files):
            package.write(path, path.relative_to(folder).as_posix())
    small = {"label": "Klein", "folder": "Klein", "format": "png", "preset": "fast",
             "resize": {"size": {"mode": "width", "width": 32}, "resampling": "nearest"}}
    large = {"label": "Groß", "folder": "Gross", "copy_original": True, "when": {"min_width": 64}}
    recipe = root / "Prüfbogen.json"
    write_json(recipe, {"schema_version": 1, "preserve_folders": True, "outputs": [small, large]})
    return folder, archive, recipe


def ready(page):
    expect(page.locator("#proof-grid")).to_have_attribute("aria-busy", "false", timeout=30000)


def relative_path(card, dest):
    path = Path(card.get_attribute("data-destination"))
    return path.relative_to(dest) if path.is_absolute() else path


def check_rendered_image(image, expected):
    width, height, physical_width, physical_height = image.evaluate("""img => {
        const box = img.getBoundingClientRect();
        return [img.naturalWidth, img.naturalHeight, box.width * devicePixelRatio,
                box.height * devicePixelRatio];
    }""")
    assert (width, height) == expected.size, (width, height, expected.size)
    assert abs(physical_width - width) < .1 and abs(physical_height - height) < .1
    canvas = image.evaluate_handle("""img => {
        const canvas = document.createElement('canvas');
        canvas.width = img.naturalWidth;
        canvas.height = img.naturalHeight;
        canvas.getContext('2d').drawImage(img, 0, 0);
        return canvas;
    }""")
    try:
        canvas_matches(canvas, expected)
    finally:
        canvas.dispose()


def check_page(page, dest, reference, omissions):
    seen = []
    for card in page.locator("#proof-grid .proof-card").all():
        status = card.get_attribute("data-status")
        image = card.locator("img.proof-image")
        if status == "omitted":
            text = card.inner_text()
            name, = (name for name in omissions if name in text)
            assert "Groß" in text and all(why in text for why in omissions[name]), text
            expect(image).to_have_count(0)
            seen.append(("omitted", name))
            continue
        assert status == "present", (status, card.inner_text())
        path = relative_path(card, dest)
        assert (dest / path).read_bytes() == (reference / path).read_bytes(), path
        with Image.open(reference / path) as stored:
            expected = stored.convert("RGBA")
        check_rendered_image(image, expected)
        seen.append(("present", path.as_posix()))
    return seen


def check_background(page, image):
    for value in ("dark", "light"):
        page.locator("#proof-background").select_option(value)
        expect(page.locator("#proof-grid")).to_have_attribute("data-background", value)
        with Image.open(io.BytesIO(image.screenshot(scale="device"))) as screenshot:
            # The transparent top-left margin exposes the real WebView backdrop.
            sample = screenshot.convert("RGB")
            colors = [sample.getpixel((x, y)) for x in (1, 2) for y in (1, 2)]
        if value == "dark":
            assert all(max(color) < 80 for color in colors), colors
        else:
            assert all(min(color) > 180 for color in colors), colors


def check_formats(page, root, choose):
    # Compare one lossless source with what the user sees, independent of which
    # output decoders are installed for Pillow on the machine running the test.
    formats = ("tiff", "jxl", "webp", "gif", "avif", "heic")
    source = root / "Farbfelder"
    source.mkdir()
    image = Image.new("RGB", (48, 32), "white")
    pen = ImageDraw.Draw(image)
    pen.rectangle((3, 5, 15, 25), fill="red")
    pen.rectangle((18, 8, 41, 22), fill="black")
    image.save(source / "Muster.png")
    recipe = root / "Sechs Formate.json"
    write_json(recipe, {"schema_version": 1, "outputs": [
        {"label": fmt.upper(), "folder": fmt, "format": fmt} for fmt in formats]})
    dest = root / "Formatsichtung"
    page.locator("#source").fill(str(source))
    choose(page, recipe, dest)
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("6 geschrieben", timeout=30000)
    page.locator("#proof-open").click()
    ready(page)
    cards = page.locator("#proof-grid .proof-card")
    expect(cards).to_have_count(len(formats))
    expected = image.convert("RGBA")
    for card, fmt in zip(cards.all(), formats):
        expect(card).to_have_attribute("data-status", "present")
        expect(card.locator(".proof-variant")).to_have_text(fmt.upper())
        path = relative_path(card, dest)
        assert path.parts[0] == fmt and (dest / path).is_file()
        check_rendered_image(card.locator("img.proof-image"), expected)
    page.locator("#proof-close").click()
    page.locator("#reset").click()


def check_psd_archive(page, root, choose):
    source = root / "Ebenen.PSD"
    expected = write_fixture(source)
    original = source.read_bytes()
    archive = root / "Photoshop.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        package.write(source, "Album/" + source.name)
    recipe = root / "Photoshop.json"
    write_json(recipe, {"schema_version": 1, "preserve_folders": True, "outputs": [
        {"label": "Web", "folder": "Web", "when": {"source_formats": ["psd"]}},
        {"label": "Master", "folder": "Master", "copy_original": True}]})
    dest = root / "Photoshop-Export"
    page.locator("#source").fill(str(archive))
    choose(page, recipe, dest)

    def check_comparison(button, size):
        button.click()
        expect(page.locator("#compare-images")).to_be_visible(timeout=30000)
        expect(page.locator("#compare-before-name")).to_have_text(source.name)
        expect(page.locator("#compare-before-bytes")).to_have_text(byte_label(len(original)))
        expect(page.locator("#compare-after-bytes")).to_have_text(byte_label(size))
        difference = "Gleiche Dateigröße" if size == len(original) else change_label(len(original), size)
        expect(page.locator("#compare-difference")).to_have_text(difference)
        for side in ("before", "after"):
            canvas_matches(page.locator("#compare-" + side), expected)
        page.locator("#compare-close").click()

    master_row = page.locator("#rows tr").filter(has=page.locator(".original-copy"))
    check_comparison(master_row.locator(".trial-open"), len(original))
    assert not dest.exists()
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("2 geschrieben", timeout=30000)
    page.locator("#proof-open").click()
    ready(page)
    cards = page.locator("#proof-grid .proof-card")
    expect(cards).to_have_count(2)
    for label, ext in (("Master", ".psd"), ("Web", ".webp")):
        card = cards.filter(has=page.get_by_role("heading", name=label, exact=True))
        expect(card).to_have_attribute("data-status", "present")
        path = relative_path(card, dest)
        assert path.as_posix().lower() == f"{label.lower()}/album/ebenen{ext}"
        exported = dest / path
        if label == "Master":
            assert exported.read_bytes() == original
        else:
            verify_webp(exported, expected)
        check_rendered_image(card.locator("img.proof-image"), expected)
        check_comparison(card.locator(".proof-compare"), exported.stat().st_size)
    page.locator("#proof-close").click()
    page.locator("#reset").click()
    print("ZIP mit PSD geprüft: Vorschau, Prüfbogen und Einzelvergleich zeigen das "
          "Gesamtbild und die Dateigrößen von PSD-Masterkopie und WebP.", flush=True)


def exercise(page, cli, root, *, choose, configure, screenshot=None):
    folder, archive, recipe = fixture(root)
    baseline = None
    for source in (folder, archive):
        label = "ZIP" if source == archive else "Ordner"
        dest, ref = root / ("Fenster-" + label), root / ("CLI-" + label)
        report = invoke(cli, "run", "--recipe", recipe, "--input", source, "--output", ref, "--threads", "1")
        omissions = {Path(row.get("archive_member", row["source"])).name: row["reasons"]
                     for row in report["omitted_variants"]}
        assert len(omissions) == 3 and len(report["outputs"]) == 11
        page.locator("#source").fill(str(source))
        choose(page, recipe, dest)
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("11 geschrieben", timeout=30000)
        page.locator("#proof-open").click()
        sheet = page.locator("#proof-sheet")
        expect(sheet).to_be_visible()
        ready(page)
        cards = sheet.locator(".proof-card")
        expect(cards).to_have_count(12)
        expect(page.locator("#proof-prev")).to_be_disabled()
        seen = check_page(page, dest, ref, omissions)
        path = Path("Klein/Nord/Motiv-0.png")
        card, = (c for c in cards.all() if c.get_attribute("data-status") == "present"
                 and relative_path(c, dest) == path)
        baseline_index = card.get_attribute("data-index")
        card = sheet.locator(f'.proof-card[data-index="{baseline_index}"]')
        image = card.locator("img.proof-image")
        check_background(page, image)
        if screenshot and source == folder:
            sheet.screenshot(path=screenshot)
        card.locator(".proof-compare").click()
        expect(page.locator("#compare-images")).to_be_visible(timeout=30000)
        with Image.open(folder / "Nord/Motiv-0.png") as original, Image.open(ref / path) as exported:
            canvas_matches(page.locator("#compare-before"), original.convert("RGBA"))
            canvas_matches(page.locator("#compare-after"), exported.convert("RGBA"))
        page.locator("#compare-close").click()
        expect(sheet).to_be_visible()
        page.locator("#proof-next").click()
        expect(cards).to_have_count(2)
        ready(page)
        expect(page.locator("#proof-next")).to_be_disabled()
        seen.extend(check_page(page, dest, ref, omissions))
        expected = ([("present", Path(row["plan"]["destination"]).relative_to(ref).as_posix())
                     for row in report["outputs"]] + [("omitted", name) for name in omissions])
        assert sorted(seen) == sorted(expected), (seen, expected)
        if baseline is None:
            baseline = seen
        else:
            assert seen == baseline, (seen, baseline)
        page.locator("#proof-prev").click()
        expect(cards).to_have_count(12)
        ready(page)

        # A completed export was deleted between inspections. Its place is reserved
        # and an omitted variant with a rule explanation remains a separate case.
        (dest / path).unlink()
        page.locator("#proof-refresh").click()
        expect(card).to_have_attribute("data-status", "missing", timeout=30000)
        ready(page)
        expect(card).to_contain_text("fehlt")
        expect(image).to_have_count(0)
        assert not (dest / path).exists()
        assert sheet.locator('.proof-card[data-status="omitted"]').count() >= 1
        original_bytes = (ref / path).read_bytes()
        # A same-length replacement defeats size-only checks and cached thumbnails.
        altered = bytearray(original_bytes)
        altered[-1] ^= 1
        (dest / path).write_bytes(altered)
        page.locator("#proof-refresh").click()
        expect(card).to_have_attribute("data-status", "changed", timeout=30000)
        ready(page)
        expect(image).to_have_count(0)
        (dest / path).write_bytes(original_bytes)
        page.locator("#proof-refresh").click()
        expect(card).to_have_attribute("data-status", "present", timeout=30000)
        ready(page)
        expect(image).to_be_visible()

        # Delete an export originally on page two while page one is still open.
        # Status and variant filters operate together on the entire batch.
        distant = Path("Klein/Süd/Motiv-6.png")
        assert ("present", distant.as_posix()) in seen[12:]
        (dest / distant).unlink()
        status_filter = page.locator("#proof-filter")
        variant_filter = page.locator("#proof-variant")
        status_filter.select_option("missing")
        expect(cards).to_have_count(1)
        ready(page)
        assert relative_path(cards.first, dest) == distant
        expect(cards.first).to_have_attribute("data-status", "missing")
        expect(page.locator("#proof-next")).to_be_disabled()
        variant_filter.select_option("1")
        expect(cards).to_have_count(0)
        ready(page)
        status_filter.select_option("omitted")
        expect(cards).to_have_count(3)
        ready(page)
        for item in cards.all():
            expect(item).to_have_attribute("data-status", "omitted")
            expect(item).to_contain_text("Groß")
        variant_filter.select_option("0")
        expect(cards).to_have_count(0)
        ready(page)
        (dest / distant).write_bytes((ref / distant).read_bytes())
        page.locator("#proof-close").click()

        # The second run encounters existing destinations, including a foreign
        # file. The sheet must retain the skip reason and never display its bytes.
        (dest / path).write_bytes(b"already occupied")
        page.locator("#preview").click()
        expect(page.locator("#run")).to_be_enabled()
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("11 übersprungen", timeout=30000)
        page.locator("#proof-open").click()
        ready(page)
        expect(card).to_have_attribute("data-status", "skipped")
        expect(card).to_contain_text("belegt")
        expect(image).to_have_count(0)
        assert (dest / path).read_bytes() == b"already occupied"
        page.locator("#proof-close").click()
        page.locator("#reset").click()

        # An entirely omitted batch has no export run or result files.
        empty_recipe = root / "Keine Treffer.json"
        write_json(empty_recipe, {"schema_version": 1, "outputs": [
            {"label": "Poster", "folder": "Poster", "copy_original": True, "when": {"min_width": 4000}}]})
        empty_dest = root / ("Keine Treffer-" + label)
        page.locator("#source").fill(str(source))
        configure(page, empty_recipe, empty_dest)
        page.locator("#preview").click()
        expect(page.locator("#run")).to_be_disabled()
        page.locator("#proof-open").click()
        ready(page)
        expect(sheet.locator('.proof-card[data-status="omitted"]')).to_have_count(7)
        expect(sheet.locator("img.proof-image")).to_have_count(0)
        expect(sheet.locator(".proof-card").first).to_contain_text("4000")
        assert not empty_dest.exists()
        page.locator("#proof-close").click()
        page.locator("#reset").click()
    check_formats(page, root, choose)
    check_psd_archive(page, root, choose)
    print("Prüfbogen mit Ordner und ZIP geprüft. Je 11 Exportbilder und drei Auslassungen auf "
          "zwei Seiten, 1:1 auf Hell und Dunkel, Einzelvergleich sowie fehlende, "
          "ausgetauschte, wiederhergestellte und bereits belegte Ziele sowie die Darstellung "
          "von TIFF, JPEG XL, WebP, GIF, AVIF und HEIC geprüft.", flush=True)
