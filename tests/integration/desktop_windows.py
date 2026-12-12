"""Compare the Windows WebView's native file inputs, preview and export with the CLI."""
import argparse
import ctypes
import hashlib
import json
import os
import random
import re
import socket
import struct
import subprocess
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw
from playwright.sync_api import TimeoutError as PlaywrightTimeoutError, expect, sync_playwright
import copyright_cli
import byte_limit
import variant_conditions
import desktop_completion as completion
import desktop_comparison as comparison
import desktop_proof as proof
import desktop_appearance as appearance
import desktop_preview_loading as preview_loading
import desktop_workspace as workspace
from desktop_comparison import byte_label, change_label
from output_options_cli import check_report_sizes
from resize_cli import invoke, write_json
from png_cli import chunk, write_savings_example


PROJECT = Path(__file__).resolve().parents[2]
PHOTO = PROJECT / "tests/fixtures/avif-astronaut.png"
SAMPLES = [("Hoch", (64, 96)), ("Quer", (96, 64))]


def photos(root):
    with Image.open(PHOTO) as original:
        for folder, (width, height) in SAMPLES:
            directory = root / folder
            directory.mkdir(parents=True)
            original.crop((13, 20, 13 + width, 20 + height)).save(directory / "DSC.png")


def connect_url(port, process):
    url = f"http://127.0.0.1:{port}"
    deadline = time.monotonic() + 45
    last_response = None
    # This endpoint always belongs to the disposable local WebView profile.
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"Desktop-Start fehlgeschlagen: {process.returncode}")
        try:
            with client.open(url + "/json/list", timeout=1) as response:
                last_response = [page["url"] for page in json.load(response)]
                if any("tauri.localhost" in address for address in last_response):
                    return url
        except OSError as error:
            last_response = str(error)
        time.sleep(.15)
    raise RuntimeError(f"WebView2 des Testfensters war nicht erreichbar: {last_response}")


def wait_for_app_page(browser):
    # CDP can already list the app while Playwright is still attaching the page
    # or sees about:blank. This browser uses the test process's own WebView profile.
    context = browser.contexts[0]
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        for page in context.pages:
            if re.match(r"^https?://tauri\.localhost(?:/|$)", page.url):
                return page
        try:
            context.wait_for_event("page", timeout=250)
        except PlaywrightTimeoutError:
            pass  # An existing page may also have navigated during this wait.
    raise RuntimeError(f"App-Seite in WebView2 fehlt. Sichtbare URLs: {[p.url for p in context.pages]}")


def check_workspace_columns(panel, *, sources=(), settings=(), results=()):
    boxes = []
    for role, content in (("sources", sources), ("settings", settings), ("results", results)):
        column = panel.locator(f'[data-column="{role}"]')
        expect(column).to_be_visible()
        box = column.bounding_box()
        assert box and box["width"] > 0 and box["height"] > 0, (role, box)
        boxes.append(box)
        for selector in content:
            expect(column.locator(selector)).to_have_count(1)
    for left, right in zip(boxes, boxes[1:]):
        assert abs(left["y"] - right["y"]) <= 1, boxes
        assert left["x"] + left["width"] <= right["x"], boxes
    assert panel.page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth")


def check_workspace_layout(page):
    tabs = page.get_by_role("tab")
    expect(tabs).to_have_text(["Bilder", "Video", "Audio", "Metadaten"])
    page.locator("#tab-images").focus()
    for key, kind in (("ArrowRight", "video"), ("End", "metadata"), ("ArrowLeft", "audio"), ("Home", "images")):
        page.keyboard.press(key)
        tab = page.locator("#tab-" + kind)
        expect(tab).to_be_focused()
        expect(tab).to_have_attribute("aria-selected", "true")
        expect(page.get_by_role("tabpanel")).to_have_count(1)
        panel = page.locator("#panel-" + kind)
        expect(panel).to_be_visible()
        add_files = {"images": "#add-files", "video": "#video-add-files", "audio": "#audio-add-files", "metadata": "#metadata-origin"}[kind]
        check_workspace_columns(panel, sources=[add_files])

    image_panel = page.locator("#panel-images")
    check_workspace_columns(image_panel, sources=["#source", "#folder"], settings=["#recipe", "#output"],
                            results=["#view-title", "#run"])
    expect(image_panel.locator(".drop-empty")).to_be_visible()
    expect(image_panel.locator("#recipe-editor .variant-mode")).to_be_visible()
    expect(image_panel.locator("#preview")).to_be_visible()
    expect(image_panel.locator("#run")).to_be_disabled()


def check_context_help(page):
    popup = page.locator(".help-popover:popover-open")
    for topic in ("source", "recipe", "output", "preview"):
        button = page.locator(f'button[data-help="{topic}"]')
        expect(button).to_be_visible()
        button.focus()
        button.press("Enter")
        expect(button).to_have_attribute("aria-expanded", "true")
        expect(popup).to_be_visible()
        assert len(popup.inner_text().strip()) > 20
        page.keyboard.press("Escape")
        expect(popup).to_have_count(0)
        expect(button).to_be_focused()
    expect(page.locator("#run")).to_be_disabled()


def native_files(script, *args):
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File",
         str(Path(__file__).with_name(script)), *map(str, args)],
        creationflags=subprocess.CREATE_NO_WINDOW, capture_output=True, timeout=35,
    )
    assert result.returncode == 0, result.stderr.decode(errors="replace")


def drop(page, process, source):
    native_files("windows_drop.ps1", process.pid, source)
    field = page.locator("#source")
    expect(field).to_have_value(re.compile(".+"))
    assert Path(field.input_value()).samefile(source)


def configure(page, recipe, output, app=None):
    page.locator("#recipe").select_option("custom")
    if app:
        page.locator("#browse-file").click()
        native_files("windows_choose_files.ps1", app.pid, recipe)
        field = page.locator("#file")
        expect(field).to_have_value(re.compile(".+"))
        assert Path(field.input_value()).samefile(recipe)
    else:
        page.locator("#file").fill(str(recipe))
    page.locator("#output").fill(str(output))


def preview(page):
    page.get_by_role("button", name="Vorschau erstellen").click()
    expect(page.locator("#run")).to_be_enabled()


def choose(page, recipe, output, app=None):
    configure(page, recipe, output, app)
    preview(page)


def source_rows(page, expected, archive=None):
    rows = page.locator("#dropzone #source-rows tr")
    expect(rows).to_have_count(len(expected))
    displayed = []
    if archive:
        with zipfile.ZipFile(archive) as source:
            sizes = {entry.filename: entry.file_size for entry in source.infolist()}
    for row in rows.all():
        name, location, size = row.locator("td").all()
        if archive is None:
            path = Path(location.inner_text())
            assert path.is_absolute(), path
            item, = (original for original in expected if path.samefile(original))
        else:
            path = Path(location.locator(".archive-path").inner_text())
            assert path.is_absolute() and path.samefile(archive), path
            item = location.locator(".archive-member").inner_text()
        expect(name).to_have_text(Path(item).name)
        input_bytes = sizes[item] if archive else item.stat().st_size
        expect(size).to_have_attribute("title", byte_label(input_bytes))
        displayed.append(item)
    assert set(displayed) == set(expected), displayed
    return displayed


def sort_sources(page, column, direction):
    button = page.locator(f"#sort-{column}")
    header = button.locator("xpath=ancestor::th")
    active = header.get_attribute("aria-sort")
    if active != direction:
        button.click()
        if active not in ("ascending", "descending") and direction == "descending":
            button.click()
    expect(header).to_have_attribute("aria-sort", direction)


def check_preview(page, plan, base):
    rows = [row for group in plan["inputs"] for row in group["outputs"]]
    rendered = page.locator("#rows tr")
    expect(rendered).to_have_count(len(rows))
    for i, row in enumerate(rows):
        path = Path(row["destination"])
        cells = rendered.nth(i).locator("td")
        source = cells.nth(0).get_attribute("title").splitlines()[0]
        assert Path(source).samefile(row["source"])
        expect(cells.nth(0).locator(".dest")).to_have_text(str(path.relative_to(base)))
        resize = row.get("resize")
        dims = (resize["output_width"], resize["output_height"]) if resize else (row["width"], row["height"])
        expect(cells.nth(1).locator(".output-dimensions")).to_have_text(f"{dims[0]} × {dims[1]}")
        assert not path.exists()
    return rows


def check_images(actual, reference):
    assert actual.read_bytes() == reference.read_bytes(), actual
    with Image.open(actual) as a, Image.open(reference) as b:
        assert a.size == b.size and a.convert("RGBA").tobytes() == b.convert("RGBA").tobytes()


def check_explorer_copyright(paths, value):
    # Query the same Windows Property System used by Explorer's Details tab.
    script = """
        $ErrorActionPreference = 'Stop'
        [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
        $shell = New-Object -ComObject Shell.Application
        foreach ($path in (ConvertFrom-Json $env:COPYRIGHT_TEST_FILES)) {
            $file = Get-Item -LiteralPath $path
            $item = $shell.NameSpace($file.DirectoryName).ParseName($file.Name)
            ConvertTo-Json -Compress -InputObject ($item.ExtendedProperty('System.Copyright'))
        }
    """
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-Command", script],
        capture_output=True, encoding="utf-8", errors="replace", timeout=30, check=True,
        creationflags=subprocess.CREATE_NO_WINDOW,
        env={**os.environ, "COPYRIGHT_TEST_FILES": json.dumps([str(p) for p in paths])})
    actual = [json.loads(line) for line in result.stdout.splitlines()]
    assert paths and actual == [value] * len(paths), (paths, actual)


def copyright_editor(page, app, cli, root, test_clipboard=False):
    album = root / "Kamerafotos"
    originals = copyright_cli.make_photos(album, 4)
    archive = root / "Kamerafotos.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for name in originals:
            z.write(album / name, f"Kamerafotos/{name.as_posix()}")

    def check_labels(rows, dest, mode, stage):
        labels = ({"added": "ergänzt", "replaced": "ersetzt", "unchanged": "beibehalten"} if stage == "written"
                  else {"added": "ergänzen", "replaced": "ersetzen", "unchanged": "beibehalten"})
        for index, row in enumerate(rows):
            change = copyright_cli.expected_change(originals[Path(row["destination"]).relative_to(dest)], mode)
            copyright_cli.check_change(row, change)
            block = page.locator("#rows tr").nth(index).locator(".copyright-change")
            expect(block).to_have_attribute("data-stage", stage)
            expect(block.locator(".copyright-action")).to_have_text("Copyright " + labels[change["action"]])
            expect(block.locator(".copyright-before")).to_have_text(change["before"] or "Leer")
            expect(block.locator(".copyright-after")).to_have_text(change["after"])
            if stage == "unwritten":
                expect(block).to_contain_text("Nur geplant")

    for mode, source in [("fill_missing", album), ("replace", archive)]:
        dest, ref = root / ("Fenster-" + mode), root / ("CLI-" + mode)
        settings = root / (mode + ".json")
        page.locator("#source").fill(str(source))
        page.locator("#output").fill(str(dest))
        page.locator("#recipe").select_option("original")
        advanced = page.locator("#editor-advanced")
        if advanced.get_attribute("open") is None:
            advanced.locator("summary").click()
        enabled = page.locator("#editor-copyright-enabled")
        expect(enabled).not_to_be_checked()
        enabled.check()
        expect(page.locator("#recipe")).to_have_value("editor")
        expect(page.locator("#preview")).to_be_disabled()
        page.locator("#editor-copyright-value").fill(copyright_cli.VALUE)
        page.locator("#editor-copyright-mode").select_option(mode)
        editor_dialog(page, app, "editor-save", settings)
        assert json.loads(settings.read_bytes())["copyright"]["mode"] == mode
        args = ["--recipe", settings, "--input", source, "--output"]
        preview(page)
        rows = check_preview(page, invoke(cli, "plan", *args, dest), dest)
        check_labels(rows, dest, mode, "preview")
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
        check_labels(rows, dest, mode, "written")
        report = invoke(cli, "run", *args, ref)
        changed = []
        for row, result in zip(rows, report["outputs"], strict=True):
            path = Path(row["destination"])
            relative = path.relative_to(dest)
            change = copyright_cli.expected_change(originals[relative], mode)
            copyright_cli.check_change(result["plan"], change)
            copyright_cli.check_photo(album / relative, path, change)
            check_images(path, ref / relative)
            if change["action"] != "unchanged":
                changed.append(path)
        check_explorer_copyright(changed, copyright_cli.VALUE)
        preview(page)
        page.locator("#run").click()
        expect(page.get_by_text("Übersprungen", exact=True)).to_have_count(len(originals))
        check_labels(rows, dest, mode, "unwritten")
        page.locator("#reset").click()

    multiline = "© Studio Müller\nFotoagentur Nord"
    original = root / "Mehrzeiliger Vermerk.json"
    write_json(original, copyright_cli.recipe("fill_missing", multiline))
    page.locator("#recipe").select_option("editor")
    editor_dialog(page, app, "editor-open", original)
    field = page.locator("#editor-copyright-value")
    expect(field).to_have_value(multiline)
    addition = "Archivaufnahme"
    if test_clipboard:
        native_files("windows_test_clipboard.ps1", "-TestText", addition)
        try:
            field.press("Control+End")
            field.press("Enter")
            page.keyboard.press("Control+v")
            expect(field).to_have_value(multiline + "\n" + addition)
        finally:
            native_files("windows_test_clipboard.ps1", "-Clear", "-TestText", addition)
    else:
        field.fill(multiline + "\n" + addition)
    saved = root / "Erweiterter Vermerk.json"
    editor_dialog(page, app, "editor-save", saved)
    assert json.loads(saved.read_bytes())["copyright"]["value"] == multiline + "\n" + addition
    page.locator("#reset").click()


def expand_recipe_fields(page):
    for toggle in page.locator("#editor-variants .variant-toggle").all():
        if toggle.get_attribute("aria-expanded") == "false":
            toggle.click()
    for details in page.locator("#editor-advanced, #editor-variants .variant-options").all():
        if details.get_attribute("open") is None:
            details.locator("summary").click()


def new_recipe(page):
    page.locator("#editor-new").click()
    expand_recipe_fields(page)


def add_variant(page):
    page.locator("#editor-add").click()
    expand_recipe_fields(page)


def editor_dialog(page, app, button_id, path=None, *, expand=True):
    button = page.locator("#" + button_id)
    button.click()
    options = ["-Save"] if button_id == "editor-save" else []
    native_files("windows_choose_files.ps1", app.pid, *options, path if path is not None else "-Cancel")
    expect(button).to_be_enabled(timeout=15000)
    if path is not None:
        expect(page.locator("#editor-file-status")).to_contain_text(path.name, timeout=15000)
        if button_id == "editor-open" and expand:
            expand_recipe_fields(page)


def conditional_variants(page, app, cli, root):
    folder, archive, recipe, empty = variant_conditions.fixture(root)
    path = root / "Gemischter Auftrag.json"
    saved = root / "Im Fenster gespeichert.json"
    write_json(path, recipe)
    page.locator("#recipe").select_option("editor")
    editor_dialog(page, app, "editor-open", path)
    expect(page.locator(".editor-variant")).to_have_count(len(recipe["outputs"]))
    variant = page.locator(".editor-variant").nth(1)
    section = variant.locator(".variant-conditions")
    if section.get_attribute("open") is None:
        section.locator("summary").click()
    # Select multiple formats, including PSD, through the real editor.
    variant.locator('.variant-source-format[value="webp"]').check()
    variant.locator('.variant-source-format[value="psd"]').check()
    variant.locator(".variant-transparency").select_option("opaque")
    variant.locator(".variant-min-width").fill("65")
    variant.locator(".variant-min-height").fill("49")
    editor_dialog(page, app, "editor-save", saved)
    changed = json.loads(saved.read_bytes())["outputs"][1]["when"]
    assert set(changed["source_formats"]) == {"png", "webp", "psd"}
    assert (changed["transparency"], changed["min_width"], changed["min_height"]) == ("opaque", 65, 49)
    editor_dialog(page, app, "editor-open", path)
    variant = page.locator(".editor-variant").nth(1)
    expect(variant.locator(".variant-transparency")).to_have_value("transparent")
    expect(variant.locator(".variant-min-width")).to_have_value("64")
    expect(variant.locator('.variant-source-format[value="webp"]')).not_to_be_checked()

    def check_reasons(omissions):
        items = page.locator("#omitted-rows > li")
        expect(items).to_have_count(len(omissions))
        displayed = [(item.locator(".omitted-source").inner_text().replace("\\", "/"),
                      item.locator(".omitted-variant").inner_text(), item.locator(".omitted-reasons").inner_text())
                     for item in items.all()]
        for key, label, reasons in omissions:
            assert any(key in source and label in variant and all(text in explanation for text in reasons)
                       for source, variant, explanation in displayed), (key, label, reasons, displayed)

    for source in (folder, archive):
        label = "ZIP" if source == archive else "Ordner"
        dest, ref = root / label, root / ("CLI-" + label)
        page.locator("#source").fill(str(source))
        page.locator("#output").fill(str(dest))
        preview(page)
        args = ["--recipe", path, "--input", source, "--output"]
        plan = invoke(cli, "plan", *args, dest)
        reasons = variant_conditions.check_plan(plan, recipe, source, dest, variant_conditions.MATCHES)
        expected = [(key, recipe["outputs"][i]["label"], why) for (key, i), why in reasons.items()]
        check_reasons(expected)
        expect(page.locator("#source-rows tr")).to_have_count(5)
        expect(page.locator("#rows .trial-open")).to_have_count(6)
        assert not dest.exists()
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("6 geschrieben", timeout=30000)
        check_reasons(expected)
        outputs = variant_conditions.delivery(invoke(cli, "run", *args, ref), ref)
        assert outputs == {p.relative_to(dest): hashlib.sha256(p.read_bytes()).digest()
                           for p in dest.rglob("*") if p.is_file()}
    no_matches = root / "Keine Treffer.json"
    write_json(no_matches, empty)
    editor_dialog(page, app, "editor-open", no_matches)
    for source in (folder, archive):
        dest = root / "Leerer Auftrag"
        page.locator("#source").fill(str(source))
        page.locator("#output").fill(str(dest))
        page.locator("#preview").click()
        expect(page.locator("#omitted-rows > li")).to_have_count(5)
        expect(page.locator("#run")).to_be_disabled()
        expect(page.locator("#source-rows tr")).to_have_count(5)
        assert not dest.exists()
    page.locator("#reset").click()
    print("Bedingungen im Rezepteditor gespeichert. Vorschaugründe, Ordner und ZIP gegen CLI geprüft.", flush=True)


def byte_limited_export(page, app, cli, root):
    folder, archive = byte_limit.sources(root)
    page.locator("#recipe").select_option("editor")
    new_recipe(page)
    variants = page.locator(".editor-variant")
    settings = [("jpg", 6000), ("webp", 5500), ("jpg", 1)]
    for i, (fmt, limit) in enumerate(settings):
        if i:
            add_variant(page)
        row = variants.nth(i)
        row.locator(".variant-format").select_option(fmt)
        row.locator(".variant-folder").fill(f"Ausgabe-{i}")
        row.locator(".variant-mode").select_option("width")
        row.locator(".variant-width").fill("120")
        row.locator(".variant-max-bytes").fill(str(limit))
        row.locator(".variant-min-quality").fill("20")
        row.locator(".variant-quality").fill("95")
    path = root / "Upload.json"
    editor_dialog(page, app, "editor-save", path)
    saved = json.loads(path.read_bytes())
    assert [v["max_bytes"] for v in saved["outputs"]] == [6000, 5500, 1]
    new_recipe(page)
    editor_dialog(page, app, "editor-open", path)
    for i, (_, limit) in enumerate(settings):
        expect(variants.nth(i).locator(".variant-max-bytes")).to_have_value(str(limit))
        expect(variants.nth(i).locator(".variant-min-quality")).to_have_value("20")
    for source, label in ((folder, "Ordner"), (archive, "ZIP")):
        dest, reference = root / label, root / ("CLI-" + label)
        page.locator("#source").fill(str(source))
        page.locator("#output").fill(str(dest))
        preview(page)
        expect(page.locator("#rows .byte-limit-plan")).to_have_count(3)
        assert not dest.exists()
        args = ["--recipe", path, "--input", source, "--output", reference]
        rows = invoke(cli, "run", *args)["outputs"]
        for i, row in enumerate(rows):
            trial = page.locator("#rows tr").nth(i).locator(".trial-open")
            if row["verified"]:
                comparison.check_trial(page, trial, row)
            else:
                trial.click()
                expect(page.locator("#compare-status")).to_have_attribute("data-state", "skipped")
                smallest = byte_label(row["byte_limit"]["smallest_bytes"])
                expect(page.locator("#compare-limit")).to_contain_text(smallest)
                expect(page.locator("#compare-images")).to_be_hidden()
                page.locator("#compare-close").click()
            assert not dest.exists()
        if label == "Ordner":
            width = variants.nth(0).locator(".variant-width")
            width.fill("119")
            expect(page.locator("#rows .trial-open")).to_have_count(0)
            expect(page.locator("#run")).to_be_disabled()
            width.fill("120")
            preview(page)
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("2 geschrieben", timeout=60000)
        expect(page.locator("#summary")).to_contain_text("1 übersprungen")
        details = page.locator("#rows .byte-limit-result")
        expect(details).to_have_count(3)
        for i, row in enumerate(rows):
            expected = Path(row["plan"]["destination"])
            actual = dest / expected.relative_to(reference)
            if row["verified"]:
                assert actual.read_bytes() == expected.read_bytes()
                assert actual.stat().st_size <= settings[i][1]
                expect(details.nth(i)).to_contain_text(str(row["byte_limit"]["selected_quality"]))
            else:
                assert row["reason"] == "byte_limit_unmet" and not actual.exists()
                assert str(row["byte_limit"]["smallest_bytes"]) in re.sub(r"\D", "", details.nth(i).inner_text())
    page.locator("#reset").click()
    print("Dateigrößenlimit im Windows-Rezepteditor für Ordner und ZIP gegen die CLI geprüft.", flush=True)


def editor_export(page, cli, recipe, source, dest, folders):
    args = ["--recipe", recipe, "--input", source, "--output"]
    reference = dest.with_name("CLI-" + dest.name)
    preview(page)
    rows = check_preview(page, invoke(cli, "plan", *args, dest), dest)
    targets = []
    for row, folder, (w, h) in zip(rows, folders, [(256, 192), (128, 96)], strict=True):
        relative = Path(folder) / f"motiv_512x384_{w}x{h}.png"
        assert Path(row["destination"]).relative_to(dest) == relative
        targets.append((relative, (w, h)))
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    report = invoke(cli, "run", *args, reference)
    assert report["status"] == "completed" and all(row["verified"] for row in report["outputs"])
    for path, size in targets:
        with Image.open(dest / path) as image:
            assert image.size == size and image.format == "PNG"
        check_images(dest / path, reference / path)


def recipe_editor(page, app, cli, root):
    album = root / "Referenzen"
    photo = album / "Studio" / "motiv.png"
    photo.parent.mkdir(parents=True)
    with Image.open(PHOTO) as im:
        im.convert("RGB").crop((0, 24, 192, 168)).resize((512, 384)).save(photo)
    archive = root / "Referenzen.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        z.write(photo, "Referenzen/Studio/motiv.png")
    dest = root / "Ordnerexport"
    page.locator("#source").fill(str(album))
    page.locator("#output").fill(str(dest))
    selector = page.locator("#recipe")
    personal = root / "Meine Rezepte" / "Vier Breiten.json"
    personal.parent.mkdir()
    original_recipe = (PROJECT / "examples/mehrgroessen.json").read_bytes()
    personal.write_bytes(original_recipe)
    editor_dialog(page, app, "editor-open", personal, expand=False)
    expect(selector).to_have_value("editor")
    expect(page.locator("#recipe-editor")).to_be_visible()
    variants = page.locator(".editor-variant")
    expect(variants).to_have_count(4)
    expect(variants.first.locator(".variant-toggle")).to_have_attribute("aria-expanded", "true")
    for i, width in enumerate((128, 64, 32), start=1):
        expect(variants.nth(i).locator(".variant-toggle")).to_have_attribute("aria-expanded", "false")
        expect(variants.nth(i).locator(".variant-title")).to_have_text(f"Variante {i + 1}")
        expect(variants.nth(i).locator(".variant-summary")).to_contain_text(f"{width} px")
    assert [v.locator(".variant-width").input_value() for v in variants.all()] == ["256", "128", "64", "32"]
    # Switching between an imported recipe and an edited preset keeps both drafts.
    variants.first.locator(".variant-width").fill("384")
    selector.select_option("webp")
    webp_title = selector.locator("option:checked").inner_text()
    description = page.locator("#recipe-description")
    expect(description).to_contain_text("Breite und Höhe")
    webp_description = description.inner_text()
    variants.first.locator(".variant-mode").select_option("width")
    expect(selector).to_have_value("editor")
    assert not description.is_visible() or description.inner_text() != webp_description
    variants.first.locator(".variant-width").fill("200")
    retained = selector.locator('option[value^="draft-"]')
    widths_draft = retained.filter(has_text=personal.name)
    selector.select_option(widths_draft.get_attribute("value"))
    expect(variants.first.locator(".variant-width")).to_have_value("384")
    personal_copy = personal.with_name("Vier Breiten bearbeitet.json")
    editor_dialog(page, app, "editor-save", personal_copy)
    assert [v["resize"]["size"]["width"] for v in json.loads(personal_copy.read_bytes())["outputs"]] == [384, 128, 64, 32]
    assert personal.read_bytes() == original_recipe
    webp_draft = retained.filter(has_text=webp_title)
    selector.select_option(webp_draft.get_attribute("value"))
    expect(variants.first.locator(".variant-width")).to_have_value("200")
    editor_dialog(page, app, "editor-open", personal_copy)
    expect(variants.first.locator(".variant-width")).to_have_value("384")
    editor_dialog(page, app, "editor-open", personal)
    expect(variants.first.locator(".variant-width")).to_have_value("256")
    # Compose two outputs from the personal recipe.
    for _ in range(2):
        variants.last.locator(".variant-remove").click()
    expect(page.locator("#recipe")).to_have_value("editor")
    expand_recipe_fields(page)
    page.locator("#editor-preserve").uncheck()
    template = "{name}_{original_width}x{original_height}_{width}x{height}"
    name = page.locator("#editor-name")
    name.fill(template.removesuffix("{height}"))
    name.press("End")
    page.locator("#name-token").select_option("{height}")
    expect(name).to_have_value(template)

    folders = ["Web groß", "Mini"]
    for i, (folder, mode, size) in enumerate(zip(folders, ["width", "height"], ["256", "96"])):
        variant = variants.nth(i)
        variant.locator(".variant-folder").fill(folder)
        variant.locator(".variant-format").select_option("png")
        variant.locator(".variant-mode").select_option(mode)
        variant.locator(".variant-" + mode).fill(size)

    add_variant(page)
    expect(variants).to_have_count(3)
    variants.last.locator(".variant-remove").click()
    expect(variants).to_have_count(2)

    # Preview the unsaved draft, then invalidate it with an unusable height.
    preview(page)
    expect(page.locator("#rows .dest")).to_have_text([
        str(Path("Web groß/motiv_512x384_256x192.png")), str(Path("Mini/motiv_512x384_128x96.png"))])
    height = variants.nth(1).locator(".variant-height")
    height.fill("0")
    for control in ("run", "preview", "editor-save"):
        expect(page.locator("#" + control)).to_be_disabled()
    expect(page.locator("#rows tr")).to_have_count(0)
    height.fill("96")
    editor_dialog(page, app, "editor-save")  # Cancel the native Save As dialog.
    expect(height).to_have_value("96")
    assert not list(root.glob("*.json"))

    saved = root / "Eigene Größen.json"
    editor_dialog(page, app, "editor-save", saved)
    first_bytes = saved.read_bytes()
    settings = json.loads(first_bytes)
    assert settings["schema_version"] == 1 and settings["name"] == template
    assert settings["preserve_folders"] is False
    assert [v["folder"] for v in settings["outputs"]] == folders
    assert [v["resize"]["size"] for v in settings["outputs"]] == [
        {"mode": "width", "width": 256}, {"mode": "height", "height": 96}]
    editor_export(page, cli, saved, album, dest, folders)

    # Generate a second recipe only after returning to an empty editor and
    # reopening the previously saved file through the native file chooser.
    selector.select_option("webp")
    new_recipe(page)
    expect(selector).to_have_value("editor")
    assert not description.is_visible() or description.inner_text() != webp_description
    expect(variants).to_have_count(1)
    editor_dialog(page, app, "editor-open", saved)
    expect(name).to_have_value(template)
    expect(height).to_have_value("96")
    expect(variants.nth(0).locator(".variant-width")).to_have_value("256")
    expect(page.locator("#editor-preserve")).not_to_be_checked()
    dest = root / "Archivexport"
    page.locator("#source").fill(str(archive))
    page.locator("#output").fill(str(dest))
    preview(page)
    expect(page.locator("#source-rows .archive-member")).to_have_text("Referenzen/Studio/motiv.png")
    folders[1] = "Vorschaubilder"
    variants.nth(1).locator(".variant-folder").fill(folders[1])
    expect(page.locator("#run")).to_be_disabled()
    edited = root / "Alternative Ordner.json"
    editor_dialog(page, app, "editor-save", edited)
    assert saved.read_bytes() == first_bytes
    editor_export(page, cli, edited, archive, dest, folders)

    # Editing one visible field must also preserve the other supported settings
    # of an imported CLI recipe, including nested metadata and per-variant rules.
    rich = {"schema_version": 1, "batch_title": "Herbst", "name": "{batch_title}_{title}",
            "missing_title": {"use": "index", "digits": 4}, "use_input_folder": True,
            "skip_if_larger": True, "preserve_folders": False, "outputs": [{
                "folder": "Alt", "name": "{index}_{name}", "format": "webp", "quality": 73,
                "skip_if_larger": False, "preset": "thorough", "resize": {
                    "size": {"mode": "box", "width": 100, "height": 80, "fit": "pad"},
                    "allow_upscale": True, "resampling": "nearest",
                    "metadata": {"exif": True, "xmp": True, "xmp_conflict": "prefer_native"}}}]}
    external, copy = root / "CLI-Rezept.json", root / "Bearbeitet.json"
    write_json(external, rich)
    editor_dialog(page, app, "editor-open", external)
    variant = variants.first
    expect(variant.locator(".variant-folder")).to_have_value("Alt")
    variant.locator(".variant-folder").fill("Neu")
    editor_dialog(page, app, "editor-save", copy)
    actual = json.loads(copy.read_bytes())
    assert all(actual[key] == value for key, value in rich.items() if key != "outputs")
    result, = actual["outputs"]
    assert all(result[key] == value for key, value in {**rich["outputs"][0], "folder": "Neu"}.items())
    assert json.loads(external.read_bytes()) == rich
    jpeg_editor(page, app, cli, root)
    page.locator("#reset").click()


def jpeg_editor(page, app, cli, root):
    album, dest, reference = (root / p for p in ("Kamerafotos", "JPEG-Fenster", "JPEG-CLI"))
    album.mkdir()
    photo = album / "Foto.jpg"
    with Image.open(PHOTO) as im:
        im.convert("RGB").crop((8, 12, 105, 73)).save(photo, quality=94, subsampling=0)
    original = photo.read_bytes()
    page.locator("#source").fill(str(album))
    page.locator("#output").fill(str(dest))
    new_recipe(page)
    variant = page.locator(".editor-variant").first
    fmt, mode, quality = [variant.locator(".variant-" + suffix) for suffix in ("format", "mode", "quality")]
    fmt.select_option("jpg")
    expect(mode).to_have_value("original")
    quality.fill("64")
    expect(mode).to_have_value("percent")
    expect(variant.locator(".variant-percent")).to_have_value("100")

    saved = root / "JPEG-Originalmaße.json"
    editor_dialog(page, app, "editor-save", saved)
    settings, = json.loads(saved.read_bytes())["outputs"]
    assert settings["quality"] == 64 and settings["resize"]["size"] == {"mode": "percent", "percent": 100}
    args = ["--recipe", saved, "--input", album, "--output"]
    preview(page)
    row, = check_preview(page, invoke(cli, "plan", *args, dest), dest)
    assert row["operation"] == "resize_to_jpeg_lossy" and row["quality"] == 64
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    report = invoke(cli, "run", *args, reference)
    assert report["status"] == "completed" and report["outputs"][0]["verified"]
    target = Path(row["destination"])
    check_images(target, reference / target.relative_to(dest))
    with Image.open(target) as im:
        assert im.format == "JPEG" and im.size == (97, 61)
    assert photo.read_bytes() == original and target.read_bytes() != original

    # Keep an unsaved change across jobs, including its association with the
    # last saved file. Only "Neu" inside the editor creates a fresh recipe.
    quality.fill("51")
    draft_output = root / "JPEG-Entwurf"
    page.locator("#output").fill(str(draft_output))
    preview(page)
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    assert (draft_output / target.relative_to(dest)).read_bytes() != target.read_bytes()
    page.locator("#reset").click()
    page.locator("#recipe").select_option("editor")
    expect(fmt).to_have_value("jpg")
    expect(quality).to_have_value("51")
    expect(page.locator("#editor-file-status")).to_contain_text("Ungespeicherte Änderungen")
    assert json.loads(saved.read_bytes())["outputs"][0]["quality"] == 64
    new_recipe(page)
    expect(fmt).to_have_value("png")
    expect(mode).to_have_value("original")


def pixel_exact_png(page, app, cli, root):
    album = root / "PNG-Originale"
    album.mkdir(parents=True)
    colors = [bytes(c) for c in [(224, 56, 23, 0), (3, 25, 197, 0), (32, 63, 227, 117), (240, 218, 51, 255)]]
    pixels = b"".join(random.Random(42).choices(colors, k=96 * 64))
    source = album / "Vier Farben.png"
    raster = Image.frombytes("RGBA", (96, 64), pixels)
    raster.save(source, compress_level=0, dpi=(96, 96))
    original = source.read_bytes()
    exact, rgba, fast = "smallest_pixel_exact", "smallest_pixel_exact_rgba", "fast_rgba"
    labels = {exact: "Kleinste Dateigröße · pixelgenau", rgba: "Kleinste Dateigröße · pixelgenau, RGBA beibehalten",
              fast: "Schnell · RGBA beibehalten", "adaptive": "Adaptiv · verlustfreies PNG"}

    def compare(settings, dest, modes, container=album):
        args = ["--recipe", settings, "--input", container, "--output"]
        preview(page)
        planned = check_preview(page, invoke(cli, "plan", *args, dest), dest)
        assert [row["preset"] for row in planned] == modes
        expect(page.locator("#rows .png-preset")).to_have_text([labels[mode] for mode in modes])
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text(f"{len(modes)} geschrieben", timeout=60000)
        ref = dest.with_name("CLI-" + dest.name)
        report = invoke(cli, "run", *args, ref)
        assert report["status"] == "completed" and source.read_bytes() == original
        for i, (row, result, mode) in enumerate(zip(planned, report["outputs"], modes, strict=True)):
            path = Path(row["destination"])
            check_images(path, ref / path.relative_to(dest))
            depth, color = path.read_bytes()[24:26]  # PNG IHDR
            if mode == "adaptive":
                assert (color, depth) in ((3, 2), (6, 8))
            else:
                assert (color, depth) == ((3, 2) if mode == exact else (6, 8))
            assert result["verified"] and result["png_output"] == {
                "color_type": "Indexed" if color == 3 else "Rgba", "bit_depth": depth}
            actual = "Palette · 2 Bit je Index" if color == 3 else "RGBA · 8 Bit je Kanal"
            expect(page.locator("#rows tr").nth(i).locator(".png-output")).to_have_text("PNG · " + actual)
            expected = raster.resize((48, 32), Image.Resampling.NEAREST) if mode == rgba else raster
            with Image.open(path) as output, Image.open(source) as source_image:
                assert output.size == expected.size and output.convert("RGBA").tobytes() == expected.tobytes()
                assert output.info["dpi"] == source_image.info["dpi"]

    direct = root / "Direkter Export"
    page.locator("#source").fill(str(album))
    page.locator("#output").fill(str(direct))
    page.locator("#recipe").select_option(exact)
    explanation = page.locator("#recipe-description")
    expect(explanation).to_be_visible()
    for term in ("kleinste geprüfte Datei", "Pixelwerte", "Auflösung"):
        expect(explanation).to_contain_text(term)
    compare(PROJECT / "examples/kleinste-pixelgleiche-png.json", direct, [exact])
    assert (direct / source.name).stat().st_size < len(original)

    page.locator("#recipe").select_option("editor")
    new_recipe(page)
    variants = page.locator(".editor-variant")
    first = variants.first
    fmt, preset = first.locator(".variant-format"), first.locator(".variant-preset")
    preset.select_option(exact)
    fmt.select_option("webp")
    expect(preset).to_have_value("fast")
    for mode in (exact, rgba, fast, "adaptive"):
        option = preset.locator(f'option[value="{mode}"]')
        expect(option).to_have_js_property("disabled", True)
        expect(option).to_have_js_property("hidden", True)
    fmt.select_option("")  # Source format; native planning checks that it is PNG.
    preset.select_option(exact)
    first.locator(".variant-folder").fill("Automatisch")
    add_variant(page)
    variants.last.locator(".variant-preset").select_option(rgba)
    variants.last.locator(".variant-folder").fill("Vier Kanäle")
    variants.last.locator(".variant-mode").select_option("width")
    variants.last.locator(".variant-width").fill("48")
    variants.last.locator(".variant-filter").select_option("nearest")
    add_variant(page)
    variants.last.locator(".variant-preset").select_option(fast)
    variants.last.locator(".variant-folder").fill("Schnell")
    add_variant(page)
    variants.last.locator(".variant-preset").select_option("adaptive")
    variants.last.locator(".variant-folder").fill("Adaptiv")
    saved = root / "Vier PNG-Varianten.json"
    editor_dialog(page, app, "editor-save", saved)
    assert [v["preset"] for v in json.loads(saved.read_bytes())["outputs"]] == [exact, rgba, fast, "adaptive"]
    new_recipe(page)
    editor_dialog(page, app, "editor-open", saved)
    expect(first.locator(".variant-preset")).to_have_value(exact)
    expect(variants.nth(1).locator(".variant-preset")).to_have_value(rgba)
    expect(variants.nth(2).locator(".variant-preset")).to_have_value(fast)
    expect(variants.last.locator(".variant-preset")).to_have_value("adaptive")
    variants.nth(1).locator(".variant-folder").fill("RGBA")
    edited = root / "Bearbeitete PNG-Varianten.json"
    editor_dialog(page, app, "editor-save", edited)
    variants_json = json.loads(edited.read_bytes())["outputs"]
    assert [(v.get("format"), v.get("preset"), v["folder"]) for v in variants_json] == [
        (None, exact, "Automatisch"), ("png", rgba, "RGBA"), ("png", fast, "Schnell"), ("png", "adaptive", "Adaptiv")]
    dest = root / "Editor-Export"
    page.locator("#output").fill(str(dest))
    presets = [exact, rgba, fast, "adaptive"]
    compare(edited, dest, presets)
    archive = root / "PNG-Originale.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        package.write(source, source.name)
    zip_dest = root / "ZIP-Export"
    page.locator("#source").fill(str(archive))
    page.locator("#output").fill(str(zip_dest))
    compare(edited, zip_dest, presets, archive)
    check_images(zip_dest / "Adaptiv" / source.name, dest / "Adaptiv" / source.name)

    jpeg_album = root / "JPEG-Originale"
    jpeg_album.mkdir()
    raster.convert("RGB").save(jpeg_album / "Foto.jpg")
    blocked = root / "Nicht exportiert"
    page.locator("#recipe").select_option(exact)
    page.locator("#source").fill(str(jpeg_album))
    page.locator("#output").fill(str(blocked))
    page.locator("#preview").click()
    expect(page.locator("#notice")).to_contain_text("PNG-Ausgabe")
    expect(page.locator("#run")).to_be_disabled()
    assert not blocked.exists()
    page.locator("#reset").click()


def mixed_resize_filters(page, app, cli, root):
    album = root / "Motive"
    master = album / "Studio" / "Icon.png"
    master.parent.mkdir(parents=True)
    icon = Image.new("RGBA", (512, 512), (0, 0, 0, 0))
    draw = ImageDraw.Draw(icon)
    draw.ellipse((63, 31, 421, 469), fill=(53, 121, 215, 187))
    draw.line((41, 301, 471, 114), fill=(251, 221, 78, 255), width=7)
    icon.save(master)
    archive = root / "Motive.zip"
    member = master.relative_to(root).as_posix()
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        z.write(master, member)
    originals = [master.read_bytes(), archive.read_bytes()]

    sizes = [(64, "lanczos3"), (128, "smooth"), (256, "smooth")]
    page.locator("#recipe").select_option("editor")
    new_recipe(page)
    variants = page.locator(".editor-variant")
    for i, (width, mode) in enumerate(sizes):
        if i:
            add_variant(page)
        variant = variants.nth(i)
        variant.locator(".variant-folder").fill(f"PNG-{width}")
        variant.locator(".variant-preset").select_option("fast_rgba")
        variant.locator(".variant-mode").select_option("width")
        variant.locator(".variant-width").fill(str(width))
        expect(variant.locator(".variant-filter")).to_have_value("smooth")
        if mode != "smooth":
            variant.locator(".variant-filter").select_option(mode)

    recipe = root / "Gemischte Filter.json"
    editor_dialog(page, app, "editor-save", recipe)
    outputs = json.loads(recipe.read_bytes())["outputs"]
    assert [(v["resize"]["size"]["width"], v["resize"].get("resampling", "smooth")) for v in outputs] == sizes
    new_recipe(page)
    editor_dialog(page, app, "editor-open", recipe)
    expect(variants).to_have_count(len(sizes))
    for variant, (width, mode) in zip(variants.all(), sizes, strict=True):
        expect(variant.locator(".variant-width")).to_have_value(str(width))
        expect(variant.locator(".variant-filter")).to_have_value(mode)

    for source, label in ((album, "Ordner"), (archive, "ZIP")):
        dest, ref = root / label, root / ("CLI-" + label)
        page.locator("#source").fill(str(source))
        page.locator("#output").fill(str(dest))
        preview(page)
        args = ["--recipe", recipe, "--input", source, "--output"]
        rows = check_preview(page, invoke(cli, "plan", *args, dest), dest)
        expect(page.locator("#rows .resize-filter")).to_have_text([
            "Skalierungsfilter · Detailbetont (Lanczos 3)",
            "Skalierungsfilter · Geglättet", "Skalierungsfilter · Geglättet"])
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("3 geschrieben", timeout=60000)
        report = invoke(cli, "run", *args, ref)
        assert report["status"] == "completed"
        for row, result, (width, mode) in zip(rows, report["outputs"], sizes, strict=True):
            relative = Path(f"PNG-{width}/Studio/Icon.png")
            assert row["resize"]["settings"]["resampling"] == mode and result["verified"]
            assert row.get("archive_member") == (member if source == archive else None)
            assert Path(row["destination"]).relative_to(dest) == relative
            check_images(dest / relative, ref / relative)
            with Image.open(dest / relative) as actual:
                assert actual.mode == "RGBA" and actual.size == (width, width)
                assert actual.getchannel("A").getextrema()[0] == 0
    assert [master.read_bytes(), archive.read_bytes()] == originals
    page.locator("#reset").click()


def copy_original_and_variant_names(page, app, cli, root):
    album = root / "Master"
    master_files = [Path("Icons/Bild.png"), Path("Fotos/Bild.jpg")]
    with Image.open(PHOTO) as im:
        for path in master_files:
            (album / path).parent.mkdir(parents=True)
        # A regular optimisation can re-encode this uncompressed master.
        im.convert("RGBA").save(album / master_files[0], compress_level=0)
        im.convert("RGB").crop((8, 24, 136, 120)).save(album / master_files[1], quality=94)
    archive = root / "Master.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for path in master_files:
            z.write(album / path, f"Master/{path.as_posix()}")
    master_hashes = {path: hashlib.sha256((album / path).read_bytes()).hexdigest() for path in master_files}
    archive_hash = hashlib.sha256(archive.read_bytes()).digest()

    page.locator("#recipe").select_option("editor")
    new_recipe(page)
    page.locator("#editor-preserve").check()
    page.locator("#editor-name").fill("{name}_web")
    variants = page.locator(".editor-variant")
    master = variants.first
    title = "Freigabe & Archiv <512>"
    master.locator(".variant-label").fill(title)
    master.locator(".variant-action").select_option("copy_original")
    expand_recipe_fields(page)
    expect(master.locator(".variant-format")).to_be_hidden()
    expect(master.locator(".variant-mode")).to_be_hidden()
    master.locator(".variant-folder").fill("Freigabe")
    master.locator(".variant-name").fill("Freigabe_")
    master.locator(".variant-name").press("End")
    master.locator(".variant-name-token").select_option("{name}")
    expect(master.locator(".variant-name")).to_have_value("Freigabe_{name}")
    master.locator(".variant-action").select_option("process")
    expect(master.locator(".variant-format")).to_have_value("png")
    master.locator(".variant-action").select_option("copy_original")
    expect(master.locator(".variant-folder")).to_have_value("Freigabe")
    expect(master.locator(".variant-name")).to_have_value("Freigabe_{name}")

    # One derivative overrides the recipe name, the second inherits it.
    for folder, width in [("Mini", 64), ("Web", 96)]:
        add_variant(page)
        variant = variants.last
        variant.locator(".variant-format").select_option("png")
        variant.locator(".variant-folder").fill(folder)
        variant.locator(".variant-mode").select_option("width")
        variant.locator(".variant-width").fill(str(width))
    variants.nth(1).locator(".variant-name").fill("{name}_{width}px")
    help_button = variants.nth(1).locator('button[data-help="variant-label"]')
    help_button.click()
    expect(help_button).to_have_attribute("aria-expanded", "true")
    expect(page.locator(".help-popover:popover-open")).to_be_visible()
    page.keyboard.press("Escape")
    expect(help_button).to_be_focused()
    variants.nth(1).locator(".variant-label").fill("Katalog klein")
    variants.last.locator(".variant-name").fill("Test")
    variants.last.locator(".variant-name").fill("")
    variants.last.locator(".variant-label").fill("Entwurf")
    variants.last.locator(".variant-label").fill("")

    toggle = master.locator(".variant-toggle")
    toggle.focus()
    toggle.press("Space")
    expect(toggle).to_have_attribute("aria-expanded", "false")
    expect(master.locator(".variant-title")).to_have_text(title)
    expect(master.locator(".variant-action")).to_be_hidden()
    expect(variants.nth(1).locator(".variant-label")).to_be_visible()
    page.locator("#editor-add").click()
    expect(variants).to_have_count(4)
    expect(toggle).to_have_attribute("aria-expanded", "false")
    variants.last.locator(".variant-remove").click()
    expect(variants).to_have_count(3)
    expect(toggle).to_have_attribute("aria-expanded", "false")
    toggle.press("Enter")
    expect(master.locator(".variant-name")).to_have_value("Freigabe_{name}")
    toggle.click()

    recipe = root / "Original und Ableitungen.json"
    editor_dialog(page, app, "editor-save", recipe)
    settings = json.loads(recipe.read_bytes())
    copy, small, web = settings["outputs"]
    assert copy["copy_original"] and copy["name"] == "Freigabe_{name}"
    assert {"format", "resize", "quality", "preset"}.isdisjoint(copy), copy
    assert small["name"] == "{name}_{width}px" and "name" not in web
    assert copy["label"] == title and small["label"] == "Katalog klein" and "label" not in web
    assert settings["name"] == "{name}_web"
    new_recipe(page)
    editor_dialog(page, app, "editor-open", recipe)
    expect(variants).to_have_count(3)
    expect(variants.first.locator(".variant-action")).to_have_value("copy_original")
    for variant, name in zip(variants.all(), ["Freigabe_{name}", "{name}_{width}px", ""], strict=True):
        expect(variant.locator(".variant-name")).to_have_value(name)
    for variant, label in zip(variants.all(), [title, "Katalog klein", ""], strict=True):
        expect(variant.locator(".variant-label")).to_have_value(label)
        variant.locator(".variant-toggle").click()
    expect(variants.last.locator(".variant-title")).to_have_text("Variante 3")

    expected = {}
    for path in master_files:
        expected[Path("Freigabe") / path.with_name("Freigabe_" + path.name)] = path
        expected[Path("Mini") / path.with_name("Bild_64px.png")] = path
        expected[Path("Web") / path.with_name("Bild_web.png")] = path
    folder_hashes = {}
    for source, label in [(album, "Ordner"), (archive, "ZIP")]:
        dest, ref = root / label, root / ("CLI-" + label)
        page.locator("#source").fill(str(source))
        page.locator("#output").fill(str(dest))
        preview(page)
        args = ["--recipe", recipe, "--input", source, "--output"]
        rows = check_preview(page, invoke(cli, "plan", *args, dest), dest)
        assert {Path(row["destination"]).relative_to(dest) for row in rows} == set(expected)
        expect(page.locator("#rows .original-copy")).to_have_text(["Bytegleiche Originalkopie"] * len(master_files))
        cli_report = invoke(cli, "run", *args, ref)
        for i, result in enumerate(cli_report["outputs"]):
            if result["plan"]["operation"] == "copy_original":
                comparison.check_trial(page, page.locator("#rows tr").nth(i).locator(".trial-open"), result)
        assert not dest.exists()
        # A completion action writes the same report that is shown in the window.
        completion.select_actions(page, clear=True)
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("6 geschrieben", timeout=60000)
        expect(page.locator("#report-path")).to_be_visible()
        reports = [json.loads(Path(page.locator("#report-path").inner_text()).read_bytes()), cli_report]
        for base, report in zip([dest, ref], reports, strict=True):
            assert report["status"] == "completed" and len(report["outputs"]) == len(expected), report
            assert {p.relative_to(base) for p in base.rglob("*") if p.is_file()} == set(expected)
            for index, output in enumerate(report["outputs"]):
                plan = output["plan"]
                actual = Path(plan["destination"])
                rel = actual.relative_to(base)
                path = expected[rel]
                assert output["verified"] and plan["source_sha256"] == master_hashes[path]
                if rel.parts[0] == "Freigabe":
                    assert plan["operation"] == "copy_original" and output["status"] == "original_copied"
                    digest = hashlib.sha256(actual.read_bytes()).hexdigest()
                    assert digest == output["output_sha256"] == master_hashes[path]
                    if base == dest:
                        cell = page.locator("#rows tr").nth(index)
                        cell.get_by_text("SHA-256 geprüft", exact=True).click()
                        expect(cell.locator("code")).to_have_text(digest)
                        expect(cell.locator("code")).to_be_visible()
                else:
                    with Image.open(actual) as image:
                        assert image.format == "PNG" and image.width == (64 if rel.parts[0] == "Mini" else 96)
        for rel in expected:
            check_images(dest / rel, ref / rel)
            digest = hashlib.sha256((dest / rel).read_bytes()).digest()
            if source == album:
                folder_hashes[rel] = digest
            else:
                assert digest == folder_hashes[rel], rel
    assert all(hashlib.sha256((album / path).read_bytes()).hexdigest() == value
               for path, value in master_hashes.items())
    assert hashlib.sha256(archive.read_bytes()).digest() == archive_hash
    page.locator("#reset").click()
    print("Benannte, einklappbare Varianten mit Kontexthilfe geprüft. Sechs Ausgaben pro Quelle in Fenster und CLI, "
          "PNG- und JPEG-Master aus Ordner und ZIP per SHA-256 bestätigt.", flush=True)


def editor_output_options(page, app, cli, root):
    def check_order_details(folder):
        panel = page.locator("#result-details")
        if panel.get_attribute("open") is None:
            panel.locator("summary").click()
        target = panel.locator("#base")
        expect(target).to_be_visible()
        assert Path(target.inner_text().removeprefix("Zielordner · ")) == folder

    root.mkdir()
    # A small photo produces a genuinely larger 160px variant. Only these private
    # fixture copies may be affected by the recipe's original action.
    raw = root / "Ausschnitt.png"
    with Image.open(PHOTO) as photo:
        photo.crop((48, 64, 80, 88)).save(raw, compress_level=0)
    album = root / "Quellordner"
    album.mkdir()
    original = album / "Foto.png"
    invoke(cli, "run", raw, original)
    data = original.read_bytes()
    archive = root / "ZIP" / "Album.zip"
    archive.parent.mkdir()
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("Album/Foto.png", data)
        z.comment = b"x" * 60000  # Compare against a member's size, independently of the ZIP size.
    archive_bytes = archive.read_bytes()

    page.locator("#source").fill(str(album))
    page.locator("#recipe").select_option("editor")
    new_recipe(page)
    use_input = page.locator("#editor-use-input-folder")
    skip = page.locator("#editor-skip-if-larger")
    action = page.locator("#editor-original-action")
    variants = page.locator(".editor-variant")
    expect(use_input).not_to_be_checked()
    expect(skip).not_to_be_checked()
    expect(action).to_have_value("keep")
    expect(variants.first.locator(".variant-skip-if-larger")).to_have_value("")
    preview(page)
    default_recipe = root / "Standard.json"
    write_json(default_recipe, {"schema_version": 1, "outputs": [{"format": "png"}]})
    default_dest = album / "Export"
    check_preview(page, invoke(cli, "plan", "--recipe", default_recipe, "--input", album, "--output", default_dest), default_dest)
    check_order_details(default_dest)
    settings_panel = page.locator("#performance-options")
    settings_panel.locator("summary").click()
    threads = page.locator("#thread-limit")
    ram = page.locator("#ram-limit")
    threads.fill("1")
    ram.fill("256")
    expect(page.locator("#run")).to_be_disabled()
    expect(page.locator("#performance-preview")).to_be_hidden()
    preview(page)
    check_order_details(default_dest)
    limits_view = page.locator("#performance-preview")
    expect(limits_view).to_contain_text("1 Bild gleichzeitig · Threadlimit 1 · RAM-Budget 256 MiB")
    restricted = invoke(cli, "plan", "--recipe", default_recipe, "--input", album, "--output", default_dest,
                        "--threads", "1", "--ram-mib", "256")
    cost = restricted["inputs"][0]["estimated_ram_bytes"]
    expect(page.locator("#rows .estimated-ram")).to_have_text(f"Geschätzter RAM je Quelle · {(cost + 1048575) // 1048576} MiB")
    threads.fill("")
    ram.fill("")
    settings_panel.locator("summary").click()
    expect(page.locator("#run")).to_be_disabled()
    use_input.check()
    expect(page.locator("#run")).to_be_disabled()
    skip.check()
    action.select_option("delete")
    folders = ["Wie im Rezept", "Immer schreiben", "Groessere auslassen"]
    for i, (name, override) in enumerate(zip(folders, ["", "false", "true"], strict=True)):
        if i:
            add_variant(page)
        variant = variants.nth(i)
        variant.locator(".variant-folder").fill(name)
        variant.locator(".variant-mode").select_option("width")
        variant.locator(".variant-width").fill("160")
        variant.locator(".variant-upscale").check()
        variant.locator(".variant-skip-if-larger").select_option(override)
    saved = root / "Ausgaberegeln.json"
    editor_dialog(page, app, "editor-save", saved)
    settings = json.loads(saved.read_bytes())
    assert settings["use_input_folder"] is True and settings["skip_if_larger"] is True
    assert settings["original_action"] == "delete"
    assert [v.get("skip_if_larger") for v in settings["outputs"]] == [None, False, True]
    assert "skip_if_larger" not in settings["outputs"][0]
    new_recipe(page)
    editor_dialog(page, app, "editor-open", saved)
    expect(use_input).to_be_checked()
    expect(skip).to_be_checked()
    expect(action).to_have_value("delete")
    expect(variants).to_have_count(3)
    for variant, value in zip(variants.all(), ["", "false", "true"], strict=True):
        expect(variant.locator(".variant-skip-if-larger")).to_have_value(value)

    def compare(source, base, automatic, config):
        page.locator("#source").fill(str(source))
        page.locator("#output").fill("" if automatic else str(base))
        recipe = root / "CLI-Vergleich.json"
        write_json(recipe, config)
        args = ["--recipe", recipe, "--input", source]
        plan = invoke(cli, "plan", *args, *([] if automatic else ["--output", base]))
        preview(page)
        rows = check_preview(page, plan, base)
        check_order_details(base)
        rendered = page.locator("#rows tr")
        flags = [v.get("skip_if_larger", config["skip_if_larger"]) for v in config["outputs"]]
        assert [p.get("skip_if_larger", False) for p in rows] == flags
        for i, enabled in enumerate(flags):
            expect(rendered.nth(i).locator(".size-rule")).to_have_count(int(enabled))
        reference = root / ("CLI-" + base.name)
        if source.is_dir():
            ref_source = reference / "Original"
            ref_source.mkdir(parents=True)
            (ref_source / original.name).write_bytes(data)
        else:
            ref_source = source
        reference_dest = reference / "Ausgabe"
        retained = config["original_action"] == "delete" and any(flags)
        report = invoke(cli, "run", "--recipe", recipe, "--input", ref_source, "--output", reference_dest,
                        code=1 if retained else 0)
        assert report["status"] == ("partial" if retained else "completed")
        page.locator("#run").click()
        expect(page.locator("#view-title")).to_have_text("Exportergebnis", timeout=30000)
        expect(page.locator("#summary")).to_contain_text("Teilweise abgeschlossen" if retained else "Export abgeschlossen")
        sizes = []
        for i, (row, name, blocked) in enumerate(zip(report["outputs"], folders, flags, strict=True)):
            path = base / name / original.name
            assert row["output_bytes"] > len(data), row
            if blocked:
                assert row["status"] == "skipped" and row["reason"] == "larger_than_original"
                assert not path.exists()
                expect(rendered.nth(i).locator(".flag")).to_have_text("Übersprungen")
                expect(rendered.nth(i).locator(".size-candidate")).to_contain_text(byte_label(row["output_bytes"]))
                sizes.append((len(data), None))
            else:
                assert row["verified"] and row["output_bytes"] == path.stat().st_size
                check_images(path, reference_dest / name / original.name)
                sizes.append((len(data), path.stat().st_size))
        check_size_display(page, len(data), sizes)
        if config["original_action"] == "delete":
            result, = report["original_actions"]
            if any(flags):
                assert result["status"] == "retained" and (source / original.name).read_bytes() == data
                expect(page.locator("#actions")).to_contain_text("Original behalten")
            else:
                assert result["status"] == "applied" and not (source / original.name).exists()
                expect(page.locator("#actions")).to_contain_text("Dauerhaft gelöscht")
        assert archive.read_bytes() == archive_bytes

    compare(album, album, True, settings)
    page.locator("#source").fill(str(archive))
    for invalid in ("delete", "replace", "trash"):
        action.select_option(invalid)
        write_json(default_recipe, {**settings, "original_action": invalid})
        error = invoke(cli, "plan", "--recipe", default_recipe, "--input", archive, code=1)
        assert "nur Behalten" in json.dumps(error, ensure_ascii=False), error
        page.locator("#preview").click()
        expect(page.locator("#notice")).to_contain_text("nur Behalten")
        expect(page.locator("#run")).to_be_disabled()
        assert not any((archive.parent / folder).exists() for folder in folders)
    action.select_option("keep")
    compare(archive, archive.parent, True, {**settings, "original_action": "keep"})
    skip.uncheck()
    compare(archive, root / "Anderes ZIP-Ziel", False,
            {**settings, "original_action": "keep", "skip_if_larger": False})

    second_album = root / "Wegwerfkopie"
    second_album.mkdir()
    (second_album / original.name).write_bytes(data)
    action.select_option("delete")
    variants.last.locator(".variant-skip-if-larger").select_option("")
    final = json.loads(saved.read_bytes())
    final["skip_if_larger"] = False
    del final["outputs"][-1]["skip_if_larger"]
    compare(second_album, root / "Anderes Ordnerziel", False, final)
    assert original.read_bytes() == data
    settings_panel.locator("summary").click()
    threads.fill("2")
    ram.fill("512")
    page.locator("#reset").click()
    expect(threads).to_have_value("")
    expect(ram).to_have_value("")
    settings_panel.locator("summary").click()


def source_format_labels(page, root):
    from psd_fixture import write_fixture

    album = root / "Album"
    png_dir = album / "PNG"
    png_dir.mkdir(parents=True)
    pngs = ["Blau.png", "Rot.png", "Grün.png"]
    for name, color in zip(pngs, ("blue", "red", "green")):
        Image.new("RGB", (36, 24), color).save(png_dir / name)
    psd = album / "Motiv.psd"
    write_fixture(psd)

    def labels(summary, option):
        expect(page.locator("#editor-variants .variant-summary")).to_have_text("Originalgröße · " + summary)
        expect(page.locator("#editor-variants .variant-format option:checked")).to_have_text(option)

    def export(names, output, file_format):
        page.locator("#output").fill(str(output))
        preview(page)
        assert sorted(page.locator("#rows .dest").all_text_contents()) == sorted(names)
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
        assert sorted(path.name for path in output.iterdir()) == sorted(names)
        for name in names:
            with Image.open(output / name) as image:
                assert image.format == file_format
                image.load()

    selector = page.locator("#recipe")
    factory = selector.locator('optgroup[label="Mitgelieferte Rezepte"] option')
    expect(factory).to_have_text([
        "Dateigröße optimieren · Auflösung behalten", "In WebP umwandeln · Auflösung behalten",
        "PNG-Dateigröße verlustfrei optimieren", "Jedes Bild als zwei PNGs exportieren",
    ])
    own = selector.locator('optgroup[label="Eigene Rezepte"] option')
    assert [option.get_attribute("value") for option in own.all()] == ["editor", "custom"]
    expect(selector.locator('option[value="sizes"], option[value="copyright"]')).to_have_count(0)
    description = page.locator("#recipe-description")
    source = page.locator("#source")
    format_filter = page.locator("#source-format")
    labels("Quellformat", "Wie Quelle")
    source.fill(str(png_dir))
    source_rows(page, [png_dir / name for name in pngs])
    labels("PNG", "Wie Quelle (PNG)")
    expect(description).to_contain_text("Quellformat")
    expect(description).not_to_contain_text("Photoshop")
    export(pngs, root / "PNG-Ausgabe", "PNG")

    source.fill(str(album))
    source_rows(page, [psd, *(png_dir / name for name in pngs)])
    labels("Quellformat", "Wie Quelle")
    checkbox = page.locator("#source-rows tr").filter(has_text=psd.name).get_by_role("checkbox")
    checkbox.uncheck()
    labels("PNG", "Wie Quelle (PNG)")
    checkbox.check()
    labels("Quellformat", "Wie Quelle")
    format_filter.select_option("psd")
    labels("WebP (aus PSD)", "Wie Quelle (PSD → WebP)")
    expect(description).to_contain_text("Photoshop")
    expect(description).to_contain_text("WebP")
    export(["Motiv.webp"], root / "PSD-Ausgabe", "WEBP")

    source.fill(str(png_dir))
    source_rows(page, [png_dir / name for name in pngs])
    selector.select_option("webp")
    expect(description).to_be_visible()
    expect(description).to_contain_text("WebP")
    expect(description).to_contain_text("Breite und Höhe")
    labels("WEBP", "WebP")
    output = root / "WebP-Ausgabe"
    export([Path(name).with_suffix(".webp").name for name in pngs], output, "WEBP")
    for name in pngs:
        with Image.open(png_dir / name) as original, Image.open(output / Path(name).with_suffix(".webp")) as webp:
            assert webp.size == original.size and webp.convert("RGBA").tobytes() == original.convert("RGBA").tobytes()
    page.locator("#reset").click()


def edge_png_recipe(page, cli, root):
    album = root / "Originale"
    album.mkdir(parents=True)
    for name, size in (("Foto", (2400, 1600)), ("Klein", (900, 600))):
        Image.new("RGB", size, "blue").save(album / f"{name}.png")

    output = root / "Ausgabe"
    page.locator("#source").fill(str(album))
    page.locator("#output").fill(str(output))
    page.locator("#recipe").select_option("edges")
    description = page.locator("#recipe-description")
    expect(description).to_be_visible()
    for dimensions in ("2400 × 1600", "1800 × 1200", "1200 × 800"):
        expect(description).to_contain_text(dimensions)

    preview(page)
    plan = invoke(cli, "plan", "--recipe", PROJECT / "examples/fotokanten.json", "--input", album, "--output", output)
    check_preview(page, plan, output)
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("4 geschrieben", timeout=60000)
    for folder, photo_size in (("Kurze Kante", (1800, 1200)), ("Lange Kante", (1200, 800))):
        for name, (width, height) in (("Foto", photo_size), ("Klein", (900, 600))):
            with Image.open(output / folder / f"{name}_{width}x{height}.png") as image:
                assert image.format == "PNG" and image.size == (width, height)
    page.locator("#reset").click()


def psd_export(page, app, root, screenshot):
    from psd_cli import verify_webp
    from psd_fixture import write_fixture

    root.mkdir()
    source = root / "Photoshop-Motiv.PSD"
    expected = write_fixture(source)
    source_hash = hashlib.sha256(source.read_bytes()).digest()
    source_bytes = source.stat().st_size
    output = root / "Web"
    webp = output / "Photoshop-Motiv.webp"
    page.locator("#add-files").click()
    native_files("windows_choose_files.ps1", app.pid, source)
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")
    page.locator("#clear-files").click()
    expect(page.locator("#file-selection")).to_be_hidden()
    native_files("windows_drop.ps1", app.pid, source)
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")
    native_files("windows_drop.ps1", app.pid, PHOTO)
    expect(page.locator("#selected-files")).to_have_text("2 Bilder ausgewählt")
    page.locator("#output").fill(str(output))
    expect(page.locator("#recipe")).to_have_value("original")
    preview(page)
    assert {Path(name).name for name in page.locator("#rows .dest").all_text_contents()} == {webp.name, PHOTO.name}

    page.locator("#source-format").select_option("psd")
    source_rows(page, [source])
    page.locator("#recipe").select_option("webp")
    expect(page.locator(".variant-format")).to_have_value("webp")
    preview(page)
    expect(page.locator("#rows .dest")).to_have_text(webp.name)
    page.locator("#recipe").select_option("original")
    preview(page)
    expect(page.locator("#rows .dest")).to_have_text(webp.name)

    def verify_display(button):
        button.click()
        expect(page.locator("#compare-images")).to_be_visible(timeout=30000)
        expect(page.locator("#compare-before-name")).to_have_text(source.name)
        expect(page.locator("#compare-before-bytes")).to_have_text(byte_label(source_bytes))
        for side in ("before", "after"):
            comparison.canvas_matches(page.locator("#compare-" + side), expected)
        after_bytes = page.locator("#compare-after-bytes").inner_text()
        if screenshot:
            page.locator("#compare-zoom").select_option("4")
            page.locator("#compare-close").focus()
            page.locator("#image-comparison").screenshot(path=str(screenshot))
        page.keyboard.press("Escape")
        return after_bytes

    trial_size = verify_display(page.locator("#rows .trial-open"))
    assert not webp.exists()
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    assert webp.is_file()
    assert hashlib.sha256(source.read_bytes()).digest() == source_hash
    verify_webp(webp, expected)
    check_size_display(page, source_bytes, [(source_bytes, webp.stat().st_size)])
    expect(page.locator("#rows .variant-change")).to_contain_text("Format PSD → WebP")
    assert trial_size == byte_label(webp.stat().st_size)
    assert verify_display(page.locator("#rows .compare-open")) == trial_size
    print("Windows: PSD im Öffnen-Dialog, PSD-Filter, WebP-Vorlage, beide Bildvergleiche, "
          f"Farbe, Alpha, ICC-Profil und Größenvergleich geprüft ({source_bytes} → {webp.stat().st_size} Byte).")


def check_size_display(page, input_total, sizes):
    expect(page.locator("#size-totals")).to_be_visible()
    expect(page.locator("#total-input")).to_have_text(byte_label(input_total))
    after_total = sum(after for _, after in sizes if after is not None)
    expect(page.locator("#total-output")).to_have_text(byte_label(after_total))
    if input_total:
        expect(page.locator("#total-change")).to_have_text(change_label(input_total, after_total))
    else:
        expect(page.locator("#total-change")).to_have_text("—")
        expect(page.locator("#size-count")).to_have_text("Keine Ausgabe geschrieben.")
    rows = page.locator("#rows tr")
    expect(rows).to_have_count(len(sizes))
    for row, (before, after) in zip(rows.all(), sizes, strict=True):
        expect(row.locator(".size-input")).to_have_text(byte_label(before))
        if after is None:
            expect(row.locator(".size-output")).to_have_count(0)
            expect(row.locator(".size-change")).to_have_count(0)
        else:
            expect(row.locator(".size-output")).to_have_text(byte_label(after))
            expect(row.locator(".size-change")).to_have_text(change_label(before, after))


def exact_export_sizes(page, cli, root):
    for case, variant_count in [(750, 1), (600, 2)]:
        directory = root / str(case)
        album = directory / "Original"
        album.mkdir(parents=True)
        photo = album / "Foto.png"
        write_savings_example(photo, case)
        before = photo.stat().st_size
        assert before == 1000
        recipe = directory / "Rezept.json"
        write_json(recipe, {"schema_version": 1, "outputs": [{"folder": str(i)} for i in range(variant_count)]})
        dest, ref = directory / "Fenster", directory / "CLI"
        args = ["--recipe", recipe, "--input", album, "--output"]
        page.locator("#source").fill(str(album))
        choose(page, recipe, dest)
        expect(page.locator("#size-totals")).to_be_hidden()
        rows = check_preview(page, invoke(cli, "plan", *args, dest), dest)
        estimate = page.locator("#estimate-result")
        expect(estimate).to_be_empty()
        page.locator("#estimate").click()
        total = case * variant_count
        expect(estimate).to_have_text(
            f"Gemessen für 1 Quelle. {byte_label(before)} → {byte_label(total)} · {change_label(before, total)}",
            timeout=30000,
        )
        assert not dest.exists() and photo.stat().st_size == before
        # A changed plan must discard the measurement immediately, even before a new preview.
        page.locator("#output").fill(str(directory / "Alternatives Ziel"))
        expect(page.locator("#size-estimate")).to_be_hidden()
        expect(estimate).to_be_empty()
        expect(page.locator("#run")).to_be_disabled()
        page.locator("#output").fill(str(dest))
        preview(page)
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
        report = invoke(cli, "run", *args, ref)
        sizes = []
        for row in rows:
            path = Path(row["destination"])
            check_images(path, ref / path.relative_to(dest))
            sizes.append((before, path.stat().st_size))
        assert sizes == [(1000, case)] * variant_count
        check_report_sizes(report, before, sizes)
        check_size_display(page, before, sizes)
        expect(page.locator(".variant-change")).to_have_count(0)

        # A repeat encounters only occupied destinations. None are new output bytes.
        preview(page)
        expect(page.locator("#size-totals")).to_be_hidden()
        page.locator("#estimate").click()
        expect(estimate).to_contain_text("Alle gemessenen Varianten würden übersprungen.")
        page.locator("#run").click()
        expect(page.get_by_text("Übersprungen", exact=True)).to_have_count(variant_count)
        check_size_display(page, 0, [(before, None)] * variant_count)
        page.locator("#reset").click()
        expect(page.locator("#size-totals")).to_be_hidden()


def selected_files(page, app, cli, root, test_clipboard):
    photos(root)
    first, second = root / "Quer/DSC.png", root / "Hoch/DSC.png"
    recipe = root / "Web.json"
    write_json(recipe, {"schema_version": 1, "preserve_folders": False, "name": "{index}_{name}",
                        "outputs": [{"folder": "Web", "resize": {"size": {"mode": "width", "width": 32}}}]})

    def compare(paths, output, export=False):
        args = ["--recipe", recipe, *(a for path in paths for a in ("--file", path)), "--output"]
        rows = check_preview(page, invoke(cli, "plan", *args, output), output)
        assert len(rows) == len(paths)
        for index, (path, row) in enumerate(zip(paths, rows), 1):
            assert path.samefile(row["source"])
            assert Path(row["destination"]).relative_to(output) == Path("Web") / f"{index}_{path.name}"
        if export:
            page.locator("#run").click()
            expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
            reference = root / ("CLI-" + output.name)
            report = invoke(cli, "run", *args, reference)
            assert report["status"] == "completed" and all(r["verified"] for r in report["outputs"])
            for row in rows:
                target = Path(row["destination"])
                check_images(target, reference / target.relative_to(output))

    selection = page.locator("#selected-files")
    dest = root / "Zwei Fotos"
    native_files("windows_drop.ps1", app.pid, first)
    expect(selection).to_have_text("1 Bild ausgewählt")
    source_rows(page, [first])
    expect(page.locator("#rows tr")).to_have_count(0)
    choose(page, recipe, dest)
    compare([first], dest)
    page.locator("#add-files").click()
    native_files("windows_choose_files.ps1", app.pid, second)
    expect(selection).to_have_text("2 Bilder ausgewählt")
    expect(page.locator("#run")).to_be_disabled()
    expect(page.locator("#rows tr")).to_have_count(0)
    sort_sources(page, "path", "ascending")
    assert source_rows(page, [first, second]) == [second, first]
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled()
    sort_sources(page, "path", "descending")
    assert source_rows(page, [first, second]) == [first, second]
    sort_sources(page, "path", "ascending")
    expect(page.locator("#run")).to_be_enabled()
    compare([first, second], dest, export=True)
    page.locator("#reset").click()
    expect(page.locator("#preview")).to_be_disabled()
    expect(page.locator("#source-rows tr")).to_have_count(0)

    # Exercise multiple paths per native input, including names with spaces and Unicode.
    neighbors = [first.with_name(name) for name in ("01 Ähre.png", "02 Ähre.png")]
    for path in neighbors:
        path.write_bytes(first.read_bytes())
    page.locator("#add-files").click()
    native_files("windows_choose_files.ps1", app.pid, *neighbors)
    expect(selection).to_have_text("2 Bilder ausgewählt")
    native_files("windows_drop.ps1", app.pid, neighbors[0], first, second)
    expect(selection).to_have_text("4 Bilder ausgewählt")
    paths = [*neighbors, first, second]
    if test_clipboard:
        copied = [second.with_name(name) for name in ("03 Ähre.png", "04 Ähre.png")]
        for path in copied:
            path.write_bytes(second.read_bytes())
        clipboard_paths = [first, *copied]
        native_files("windows_test_clipboard.ps1", *clipboard_paths)
        try:
            page.locator("#output").focus()
            page.keyboard.press("Control+v")
            expect(selection).to_have_text("6 Bilder ausgewählt")
            expect(page.locator("#output")).to_be_empty()
        finally:
            native_files("windows_test_clipboard.ps1", "-Clear", *clipboard_paths)
        paths.extend(copied)
    dest = root / "Mehrfachauswahl"
    # A name sort and a path sort differ for these photos. Check both directions
    # while the user is still choosing sources, before requesting a preview.
    for column in ("name", "path"):
        for direction in ("ascending", "descending"):
            sort_sources(page, column, direction)
            listed = source_rows(page, paths)
            keys = [(p.name if column == "name" else str(p)).casefold() for p in listed]
            assert keys == sorted(keys, reverse=direction == "descending"), (column, direction, listed)
    expect(page.locator("#rows tr")).to_have_count(0)
    if test_clipboard:
        native_files("windows_test_clipboard.ps1", "-TestText", dest)
        try:
            page.locator("#output").focus()
            page.keyboard.press("Control+v")
            expect(page.locator("#output")).to_have_value(str(dest))
        finally:
            native_files("windows_test_clipboard.ps1", "-Clear", "-TestText", dest)
    choose(page, recipe, dest)
    # Windows chooses the order *within* a dialog multiselection. Both dialog
    # items must precede the later OLE and clipboard additions in the export.
    rendered = page.locator("#rows tr")
    expect(rendered).to_have_count(len(paths))
    dialog_order = [Path(rendered.nth(i).locator("td").first.get_attribute("title").splitlines()[0])
                    for i in range(len(neighbors))]
    assert all(any(selected.samefile(path) for selected in dialog_order) for path in neighbors)
    compare([*dialog_order, *paths[len(neighbors):]], dest, export=True)
    page.locator("#reset").click()


def filtered_sources(page, app, cli, root):
    album = root / "Reise"
    photos(album)
    north, south = album / "Hoch/DSC.png", album / "Quer/DSC.png"
    third, broken = album / "Weitere.png", album / "Kaputt.png"
    jpeg, other_jpeg = album / "Hoch/Licht.JPG", album / "Quer/Abend.jpeg"
    with Image.open(north) as image:
        image.convert("RGB").save(jpeg)
        image.transpose(Image.Transpose.FLIP_LEFT_RIGHT).save(third)
    with Image.open(south) as image:
        image.convert("RGB").save(other_jpeg)
    broken.write_bytes(b"Defektes Foto")
    pngs = [north, south, third, broken]
    jpegs = [jpeg, other_jpeg]
    originals = [*pngs, *jpegs]
    archive = root / "Reise.zip"

    def member(path):
        return path.relative_to(root).as_posix()

    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for path in reversed(sorted(originals)):
            z.write(path, member(path))
    recipe = root / "Auswahl.json"
    write_json(recipe, {"schema_version": 1, "preserve_folders": True, "name": "{index}_{name}",
                        "outputs": [{"folder": "Web", "format": "png",
                                     "resize": {"size": {"mode": "width", "width": 24}}}]})
    format_filter = page.locator("#source-format")
    run = page.locator("#run")

    def choices(visible, checked, source=None):
        archived = source == archive
        identities = {member(p) if archived else p: p for p in visible}
        order = source_rows(page, identities, archive if archived else None)
        boxes = page.locator('#source-rows input[type="checkbox"]')
        expect(boxes).to_have_count(len(visible))
        controls = {identities[key]: boxes.nth(i) for i, key in enumerate(order)}
        actual = {p for p, box in controls.items() if box.is_checked()}
        assert actual == set(checked), (visible, actual, checked)
        return controls

    def compare_export(paths, dest, source=None):
        args = ["--recipe", recipe]
        if source:
            args.extend(["--input", source])
            # Reverse the include switches. Container paths keep their recipe order.
            for path in reversed(paths):
                key = member(path) if source == archive else path.relative_to(album).as_posix()
                args.extend(["--include-source", key])
        else:
            for path in paths:
                args.extend(["--file", path])
        rows = check_preview(page, invoke(cli, "plan", *args, "--output", dest), dest)
        assert len(rows) == len(paths)
        expected = set()
        for index, (row, path) in enumerate(zip(rows, paths), 1):
            if source == archive:
                assert row["archive_member"] == member(path)
            else:
                assert path.samefile(row["source"])
            folder = path.relative_to(album).parent if source else Path()
            target = Path("Web") / folder / f"{index}_{path.stem}.png"
            assert Path(row["destination"]).relative_to(dest) == target
            expected.add(target)
        run.click()
        expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
        expect(page.get_by_text("Geschrieben", exact=True)).to_have_count(len(paths))
        reference = root / ("CLI-" + dest.name)
        report = invoke(cli, "run", *args, "--output", reference)
        assert report["status"] == "completed" and len(report["outputs"]) == len(paths)
        assert all(row["verified"] for row in report["outputs"])
        for directory in (dest, reference):
            assert {p.relative_to(directory) for p in directory.rglob("*") if p.is_file()} == expected
        for target in expected:
            check_images(dest / target, reference / target)

    for name, source in [("Ordner", album), ("ZIP", archive)]:
        dest = root / name
        if source == archive:
            page.locator("#add-files").click()
            native_files("windows_choose_files.ps1", app.pid, source)
            field = page.locator("#source")
            expect(field).to_have_value(re.compile(r"\.zip$", re.IGNORECASE))
            assert Path(field.input_value()).samefile(source)
        else:
            page.locator("#source").fill(str(source))
        configure(page, recipe, dest)
        expect(format_filter).to_have_value("")
        for direction in ("ascending", "descending"):
            sort_sources(page, "size", direction)
            boxes = choices(originals, originals, source)
            sizes = [path.stat().st_size for path in boxes]
            assert sizes == sorted(sizes, reverse=direction == "descending")
        boxes[broken].uncheck()
        format_filter.select_option("png")
        boxes = choices(pngs, [north, south, third], source)
        boxes[north].uncheck()
        boxes[third].uncheck()
        format_filter.select_option("jpeg")
        boxes = choices(jpegs, jpegs, source)
        for box in boxes.values():
            box.uncheck()
        expect(page.locator("#preview")).to_be_disabled()
        expect(page.locator("#source-status")).to_have_text("0 von 6 Quellen ausgewählt · 2 sichtbar")
        boxes[jpeg].check()
        preview(page)
        expect(page.locator("#rows tr")).to_have_count(1)
        expect(page.locator("#rows tr .dest")).to_have_text(str(Path("Web/Hoch/1_Licht.png")))
        format_filter.select_option("png")
        expect(run).to_be_disabled()
        sort_sources(page, "path", "descending")
        choices(pngs, [south], source)
        preview(page)
        expect(page.locator("#rows tr")).to_have_count(1)
        # A reviewed plan must leave the other visible photos available for reselection.
        choices(pngs, [south], source)[north].check()
        expect(run).to_be_disabled()
        if source == album:
            # A new PNG appearing on disk was never part of this restricted selection.
            (album / "Später hinzugefügt.png").write_bytes(third.read_bytes())
        preview(page)
        sort_sources(page, "name", "ascending")
        choices(pngs, [north, south], source)
        expect(run).to_be_enabled()
        compare_export([north, south], dest, source)

    page.locator("#reset").click()
    dest = root / "Einzeldateien"

    def add_files(*paths):
        for path in paths:
            page.locator("#add-files").click()
            native_files("windows_choose_files.ps1", app.pid, path)

    add_files(third, south, jpeg)
    configure(page, recipe, dest)
    choices([third, south, jpeg], [third, south, jpeg])
    format_filter.select_option("png")
    choices([third, south], [third, south])[third].uncheck()
    preview(page)
    add_files(north, other_jpeg)
    expect(run).to_be_disabled()
    expect(format_filter).to_have_value("png")
    choices([third, south, north], [south, north])
    format_filter.select_option("")
    choices([third, south, jpeg, north, other_jpeg], [south, jpeg, north, other_jpeg])
    format_filter.select_option("png")
    sort_sources(page, "path", "ascending")
    preview(page)
    compare_export([south, north], dest)
    page.locator("#reset").click()


def successful(page, app, cli, root, zipped):
    album = root / "Reise"
    photos(album)
    (album / "Notizen.txt").write_text("Kein Bild", encoding="utf-8")
    source = album
    if zipped:
        source = root / "Reise.zip"
        with zipfile.ZipFile(source, "w", zipfile.ZIP_DEFLATED) as archive:
            for entry in album.rglob("*"):
                if entry.is_file():
                    archive.write(entry, entry.relative_to(root))
    recipe = root / "Varianten.json"
    write_json(recipe, {"schema_version": 1, "outputs": [
        {"folder": "Kurz", "resize": {"size": {"mode": "short_edge", "length": 32}}},
        {"folder": "Lang", "format": "webp", "resize": {"size": {"mode": "long_edge", "length": 32}}},
        {"folder": "WebP", "format": "webp"}]})
    dest, ref = root / "Fenster", root / "CLI"
    args = ["--recipe", recipe, "--input", source, "--output"]
    plan = invoke(cli, "plan", *args, dest)
    drop(page, app, source)
    originals = sorted(album.rglob("*.png"), reverse=True)
    expect(page.locator("#source-rows tr")).to_have_count(len(originals))
    sort_sources(page, "path", "descending")
    if zipped:
        # A wrapper matching the ZIP name is omitted from output folders, but
        # belongs in the displayed original member, including forward slashes.
        members = [p.relative_to(root).as_posix() for p in originals]
        assert source_rows(page, members, source) == members
    else:
        assert source_rows(page, originals) == originals
    expect(page.locator("#rows tr")).to_have_count(0)
    configure(page, recipe, dest, app if not zipped else None)
    if not zipped:
        # The user has finished configuring the recipe and sees both originals.
        # Only the filesystem changes between this list and the preview request.
        source_rows(page, originals)
        late = album / "Nachgetragen.png"
        late.write_bytes(originals[0].read_bytes())
        preview(page)
        source_rows(page, [*originals, late])
        check_preview(page, invoke(cli, "plan", *args, dest), dest)
        late.unlink()
    preview(page)
    if not zipped:
        source_rows(page, originals)
    rows = check_preview(page, plan, dest)
    # Editing any path invalidates the complete reviewed plan.
    page.locator("#output").fill(str(ref))
    expect(page.locator("#run")).to_be_disabled()
    choose(page, recipe, dest)
    assert not dest.exists()
    if zipped:
        saved = root / "CLI-Plan.json"
        write_json(saved, invoke(cli, "plan", *args, ref))
        # The export must use precisely the reviewed plan even if the recipe file is edited.
        write_json(recipe, {"schema_version": 1, "outputs": [{"folder": "Neuer Ordner"}]})
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    report = invoke(cli, "run", "--plan", saved) if zipped else invoke(cli, "run", *args, ref)
    assert len(rows) == len(report["outputs"]) == 6
    sizes = []
    if zipped:
        with zipfile.ZipFile(source) as archive:
            input_sizes = {m: len(archive.read(m)) for m in members}
    else:
        input_sizes = {p: p.stat().st_size for p in originals}
    for i, row in enumerate(rows):
        target = Path(row["destination"])
        assert report["outputs"][i]["verified"]
        check_images(target, ref / target.relative_to(dest))
        input_key = row["archive_member"] if zipped else Path(row["source"])
        sizes.append((input_sizes[input_key], target.stat().st_size))
        original = root / input_key if zipped else input_key
        with Image.open(original) as a, Image.open(target) as b:
            changes = []
            if a.size != b.size:
                changes.append(f"Skaliert {a.width} × {a.height} → {b.width} × {b.height} px")
            if a.format != b.format:
                assert (a.format, b.format) == ("PNG", "WEBP")
                changes.append("Format PNG → WebP")
        expect(page.locator("#rows tr").nth(i).locator(".variant-change")).to_have_text(" · ".join(changes))
    check_report_sizes(report, sum(input_sizes.values()), sizes)
    check_size_display(page, sum(input_sizes.values()), sizes)
    expect(page.get_by_text("Geschrieben", exact=True)).to_have_count(6)
    # Removing the relative folders merges both DSC.png names into one target.
    write_json(recipe, {"schema_version": 1, "preserve_folders":False, "outputs":[{"folder":"Flach"}]})
    page.locator("#preview").click()
    expect(page.locator("#notice")).to_contain_text("dasselbe Ziel")
    expect(page.locator("#run")).to_be_disabled()
    assert not (dest / "Flach").exists()
    if zipped:
        broken = root / "Defekt.zip"
        broken.write_bytes(b"Kein ZIP")
        page.locator("#source").fill(str(broken))
        expect(page.locator("#source-status")).to_contain_text("Quellen konnten nicht gelesen werden")
        expect(page.locator("#source-rows tr")).to_have_count(0)
        expect(page.locator("#run")).to_be_disabled()
        page.locator("#source").fill(str(source))
        source_rows(page, members, source)
    page.locator("#reset").click()
    expect(page.locator("#source-list")).to_be_hidden()


def partial(page, cli, root, screenshot, log_file):
    recipe = root / "Originale.json"
    write_json(recipe, {"schema_version": 1, "original_action": "delete", "outputs": [
        {"folder": name, "resize": {"size": {"mode": "width", "width": w}}}
        for name, w in [("Klein", 24), ("Web", 32)]]})
    for name in ("CLI", "Fenster"):
        source, dest = root / name / "Fotos", root / name / "Ausgabe"
        photos(source)
        mixed = source / "Teilweise/DSC.png"
        mixed.parent.mkdir()
        mixed.write_bytes((source / "Quer/DSC.png").read_bytes())
        occupied = dest / "Klein/Teilweise/DSC.png"
        occupied.parent.mkdir(parents=True)
        occupied.write_bytes(b"bereits vorhanden")
        original_sizes = {p.parent.name: p.stat().st_size for p in source.rglob("*.png")}
        args = ["--recipe", recipe, "--input", source, "--output", dest]
        if name == "CLI":
            saved = root / "plan.json"
            write_json(saved, invoke(cli, "plan", *args))
        else:
            page.locator("#source").fill(str(source))
            choose(page, recipe, dest)
            expect(page.locator("#notice")).to_contain_text("Dauerhaft löschen")
            completion.select_actions(page, sound=True, folder=True, clear=True, quit_after=True)
        # One planned source changes before export; the other source still succeeds.
        changed = source / "Quer/DSC.png"
        with Image.open(PHOTO) as original:
            original.crop((12, 8, 108, 72)).save(changed)
        before = changed.read_bytes()
        if name == "CLI":
            reference = invoke(cli, "run", "--plan", saved, code=1)
            assert reference["status"] == "partial"
            assert [r["status"] for r in reference["original_actions"]] == ["applied", "retained", "retained"]
        else:
            page.locator("#run").click()
            expect(page.locator("#summary")).to_contain_text("Teilweise abgeschlossen", timeout=30000)
            expect(page.locator("#rows .bad")).to_have_count(2)
            expect(page.locator("#actions")).to_contain_text("Original behalten")
            expect(page.locator("#actions")).to_contain_text("Dauerhaft gelöscht")
            saved_report = completion.blocked_actions(page, log_file, "partial", source)
            assert [r["status"] for r in saved_report["outputs"]] == [r["status"] for r in reference["outputs"]]
            expect(page.locator("#source-rows tr")).to_have_count(3)
            for i, result in enumerate(reference["outputs"]):
                cell = page.locator("#rows tr").nth(i).locator("td").last
                if result["status"] == "error":
                    expect(cell).to_contain_text(result["message"])
                elif result["status"] == "skipped":
                    expect(cell).to_contain_text("Übersprungen")
                else:
                    expect(cell).to_contain_text("Geschrieben")
            if screenshot:
                page.screenshot(path=screenshot)
        assert changed.read_bytes() == before and not (source / "Hoch/DSC.png").exists()
        assert not (dest / "Klein/Quer/DSC.png").exists() and not (dest / "Web/Quer/DSC.png").exists()
        assert mixed.exists() and occupied.read_bytes() == b"bereits vorhanden"
        sizes = []
        for folder in ("Hoch", "Quer", "Teilweise"):
            for variant in ("Klein", "Web"):
                path = dest / variant / folder / "DSC.png"
                counted = folder == "Hoch" or (folder == "Teilweise" and variant == "Web")
                sizes.append((original_sizes[folder], path.stat().st_size if counted else None))
        input_total = original_sizes["Hoch"] + original_sizes["Teilweise"]
        if name == "CLI":
            check_report_sizes(reference, input_total, sizes)
        else:
            check_size_display(page, input_total, sizes)
    for name in ("Web","Klein"):
        check_images(root / f"Fenster/Ausgabe/{name}/Hoch/DSC.png", root / f"CLI/Ausgabe/{name}/Hoch/DSC.png")


def check_live_log(page, log_file, root):
    def entries():
        return [json.loads(line) for line in log_file.read_text(encoding="utf-8").splitlines()]

    events = entries()
    assert events[0]["event"] == "session.start"
    finished = [e for e in events if e["event"] == "export.finished"][-1]
    assert finished["detail"]["status"] == "partial"
    errors = [e for e in events if e["job"] == finished["job"] and e["level"] == "error"]
    assert len(errors) == 2 and all("Quelle geändert" in e["detail"]["message"] for e in errors)
    assert any(e["event"] == "export.original" and e["detail"]["status"] == "retained" for e in events)
    assert events.index(errors[0]) < events.index(finished)

    page.locator("#reset").click()
    root.mkdir()
    photo = root / "Referenz.png"
    raw = PHOTO.read_bytes()
    density = struct.pack(">IIB", 3779, 3779, 1)
    photo.write_bytes(raw[:33] + chunk(b"pHYs", density[:-1] + bytes([9])) + raw[33:])
    page.locator("#source").fill(str(root))
    page.locator("#recipe").select_option("custom")
    page.locator("#file").fill(str(PROJECT / "examples/mehrgroessen.json"))
    page.locator("#preview").click()
    expect(page.locator("#notice")).to_contain_text("4 blockierten Ausgaben")
    expect(page.locator("#run")).to_be_disabled()
    events = entries()
    blocked = [e for e in events if e["event"] == "preview.blocked" and e["job"] == events[-1]["job"]]
    assert len(blocked) == 4 and len({e["detail"]["destination"] for e in blocked}) == 4
    assert all(Path(e["detail"]["source"]).samefile(photo) and "pHYs-Einheit" in e["detail"]["message"] for e in blocked)
    assert events[-1]["event"] == "preview.failed"
    photo.write_bytes(raw[:33] + chunk(b"pHYs", density) + raw[33:])
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled()
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("4 geschrieben", timeout=30000)
    assert entries()[-1]["event"] == "export.finished"
    assert entries()[-1]["job"] != blocked[0]["job"]


def completion_exports(page, app, cli, root, log_file, test_sound, test_explorer):
    page.locator("#reset").click()
    album, dest = root / "Originale", root / f"Gemeinsames Ziel {root.parent.name}"
    album.mkdir(parents=True)
    original = album / "Studio.png"
    original_bytes = PHOTO.read_bytes()
    original.write_bytes(original_bytes)
    recipe = root / "Abmessungen.json"
    write_json(recipe, {"schema_version": 1, "outputs": [
        {"folder": label, "resize": {"size": {"mode": "width", "width": width}}}
        for label, width in [("Online", 256), ("Vorschau", 128)]]})
    page.locator("#source").fill(str(album))
    choose(page, recipe, dest)
    completion.default_actions(page)
    completion.select_actions(page, folder=True, clear=True)
    reference = root / "CLI"
    cli_report = invoke(cli, "run", "--recipe", recipe, "--input", album, "--output", reference)
    window = completion.native_window(app)
    previous_windows = completion.explorer_probe("-Snapshot", *(["-RequireMatch"] if test_explorer else []))
    try:
        completion.show_minimized(window, True)
        # A CDP DOM click reaches the same export handler while leaving WebView2 minimized.
        page.locator("#run").dispatch_event("click")
        # Background WebView2 can throttle animation frames. The native worker must
        # persist its report and finish all actions while its window remains minimized.
        deadline = time.monotonic() + 40
        found = False
        while time.monotonic() < deadline:
            found = any(e["event"] == "completion.clear_list" for e in completion.job_events(log_file))
            if found:
                break
            time.sleep(.15)
        assert found, completion.job_events(log_file)
        assert ctypes.windll.user32.IsIconic(window)
    finally:
        completion.show_minimized(window, False)
        if dest.exists():
            completion.close_test_explorer(dest, previous_windows, test_explorer)
    expect(page.locator("#summary")).to_contain_text("2 geschrieben")
    events = completion.check_events(log_file, ["report.saved", "completion.open_folder", "completion.clear_list"])
    assert Path(events["completion.open_folder"]["path"]).samefile(dest)
    report = completion.saved_report(log_file, events, "completed", page)
    expect(page.locator("#source-list")).to_be_hidden()
    expect(page.locator("#source")).to_have_value("")
    expect(page.locator("#output")).to_have_value(str(dest))
    expect(page.locator("#file")).to_have_value(str(recipe))
    expect(page.locator("#completion-status")).to_contain_text("Eingabeliste geleert")
    expect(page.locator("#completion-status")).to_contain_text("Ausgabeordner geöffnet")
    assert original.read_bytes() == original_bytes
    sizes = []
    for i, (row, cli_row) in enumerate(zip(report["outputs"], cli_report["outputs"], strict=True)):
        target = Path(row["plan"]["destination"])
        relative = target.relative_to(dest)
        assert Path(row["plan"]["source"]).samefile(original)
        assert row["verified"] and row["status"] == cli_row["status"]
        check_images(target, reference / relative)
        view = page.locator("#rows tr").nth(i)
        expect(view.locator(".dest")).to_have_text(str(relative))
        expect(view.locator("td").last).to_contain_text("Geschrieben")
        sizes.append((len(original_bytes), target.stat().st_size))
    assert len(sizes) == 2 and report["size_totals"] == cli_report["size_totals"]
    check_report_sizes(report, len(original_bytes), sizes)
    check_size_display(page, len(original_bytes), sizes)

    # Submit the next export without touching any completion setting.
    completion.default_actions(page)
    previous_reports = set((log_file.parent / "reports").glob("*.json"))
    page.locator("#source").fill(str(album))
    page.locator("#output").fill(str(root / "Folgeauftrag"))
    preview(page)
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("2 geschrieben")
    completion.check_events(log_file, [])
    assert set((log_file.parent / "reports").glob("*.json")) == previous_reports
    expect(page.locator("#report-path")).to_be_hidden()
    expect(page.locator("#source-list")).to_be_visible()
    expect(page.locator("#source")).to_have_value(str(album))

    # Cancel only after the backend has published a real output. Further sources
    # leave enough work even on fast machines without sleeps in the application.
    for index in range(1, 10):
        (album / f"Foto-{index}.png").write_bytes(original_bytes)
    cancelled_dest = root / "Abbruch"
    page.locator("#output").fill(str(cancelled_dest))
    page.locator("#performance-options summary").click()
    page.locator("#thread-limit").fill("1")
    preview(page)
    expect(page.locator("#rows tr")).to_have_count(20)
    completion.select_actions(page, sound=True, folder=True, clear=True, quit_after=True)
    page.locator("#run").click()
    expect(page.locator("#progress")).to_have_attribute("value", re.compile(r"^[1-9]\d*$"), timeout=30000)
    page.locator("#cancel").click()
    expect(page.locator("#summary")).to_contain_text("Export abgebrochen", timeout=30000)
    report = completion.blocked_actions(page, log_file, "cancelled", album)
    expect(page.locator("#source-rows tr")).to_have_count(10)
    written = [r for r in report["outputs"] if r.get("verified")]
    stopped = [r for r in report["outputs"] if r["status"] == "cancelled"]
    assert written and stopped and len(written) + len(stopped) == 20
    for row in written:
        target = Path(row["plan"]["destination"])
        check_images(target, reference / target.relative_to(cancelled_dest).parent / original.name)
    assert all(not Path(r["plan"]["destination"]).exists() for r in stopped)
    originals = [original, *(album / f"Foto-{index}.png" for index in range(1, 10))]
    assert all(p.read_bytes() == original_bytes for p in originals)

    # Auto-quit must be the final case in this real test process.
    quit_dest = root / "Automatisch beenden"
    page.locator("#source").fill(str(album))
    page.locator("#output").fill(str(quit_dest))
    preview(page)
    completion.select_actions(page, sound=test_sound, quit_after=True)
    completion.show_minimized(window, True)
    page.locator("#run").dispatch_event("click")
    assert ctypes.windll.user32.IsIconic(window)
    assert app.wait(timeout=90) == 0
    expected = ["report.saved", *(["completion.sound"] if test_sound else []), "completion.quit"]
    events = completion.check_events(log_file, expected)
    report = completion.saved_report(log_file, events, "completed")
    assert len(report["outputs"]) == 20
    assert all(row["verified"] and Path(row["plan"]["destination"]).stat().st_size == row["output_bytes"]
               for row in report["outputs"])


def large_png(page, app, root):
    from large_png_cli import HEIGHT, WIDTH, make_fixture, pixel_digest

    root.mkdir()
    source = root / "Groß.png"
    target = root / "Export"
    digest = make_fixture(source, "RGB")
    native_files("windows_drop.ps1", app.pid, source)
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")
    page.locator("#output").fill(str(target))
    page.locator("#performance-options summary").click()
    ram = page.locator("#ram-limit")
    ram.fill("128")
    page.locator("#preview").click()
    expect(page.locator("#notice")).to_contain_text("RAM", timeout=60000)
    expect(page.locator("#run")).to_be_disabled()
    ram.fill("")
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled(timeout=120000)
    expect(page.locator("#rows .output-dimensions")).to_have_text(f"{WIDTH} × {HEIGHT}")
    # Hold the real measurement until both canvases show the verified source pixels.
    # This proves early display even on a fast test machine, without timing thresholds.
    page.evaluate("""() => {
        const fetch = window.fetch;
        window.restorePreviewFetch = () => { window.fetch = fetch; };
        window.previewMeasurements = 0;
        window.fetch = async (...args) => {
            const url = new URL(args[0], location.href);
            if (url.pathname === '/measure_preview_variant') {
                window.previewMeasurements++;
                if (window.previewMeasurements === 1) {
                    await new Promise(resolve => { window.continuePreviewMeasurement = resolve; });
                }
            }
            return fetch.apply(window, args);
        };
    }""")
    status = page.locator("#compare-status")
    after_bytes = page.locator("#compare-after-bytes")
    trial = page.locator("#rows .trial-open")

    def check_pixels():
        expect(page.locator("#compare-images")).to_be_visible(timeout=180000)
        for side in ("before", "after"):
            canvas = page.locator(f"#compare-{side}")
            assert canvas.evaluate("c => [c.width, c.height]") == [WIDTH, HEIGHT]
            assert canvas.evaluate("c => [...c.getContext('2d').getImageData(1, 0, 1, 1).data]") == [111, 21, 64, 255]

    def check_comparison(button):
        button.click()
        expect(status).to_have_attribute("data-state", "ready", timeout=180000)
        check_pixels()
        size = after_bytes.inner_text()
        page.locator("#compare-close").click()
        return size

    trial.click()
    expect(status).to_have_attribute("data-state", "measuring", timeout=180000)
    check_pixels()
    expect(after_bytes).to_have_text("")
    page.wait_for_function("() => typeof window.continuePreviewMeasurement === 'function'")
    page.evaluate("() => window.continuePreviewMeasurement()")
    expect(status).to_have_attribute("data-state", "ready", timeout=180000)
    expected_bytes = after_bytes.inner_text()
    page.locator("#compare-close").click()
    assert check_comparison(trial) == expected_bytes
    assert page.evaluate("window.previewMeasurements") == 1
    assert not target.exists()

    # A cached length must not mask a newly occupied destination or changed source.
    target.mkdir()
    occupied = target / source.name
    occupied.write_bytes(b"belegt")
    trial.click()
    expect(status).to_have_attribute("data-state", "skipped")
    expect(page.locator("#compare-images")).to_be_hidden()
    page.locator("#compare-close").click()
    assert occupied.read_bytes() == b"belegt"
    occupied.unlink()
    original = source.read_bytes()
    source.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
    trial.click()
    expect(status).to_have_attribute("data-state", "error")
    expect(page.locator("#compare-images")).to_be_hidden()
    page.locator("#compare-close").click()
    source.write_bytes(original)
    assert page.evaluate("window.previewMeasurements") == 1

    # A newly planned job starts a fresh measurement, even with the same input pixels.
    target = root / "Neuer Export"
    page.locator("#output").fill(str(target))
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled(timeout=120000)
    assert check_comparison(trial) == expected_bytes
    assert page.evaluate("window.previewMeasurements") == 2
    page.evaluate("() => window.restorePreviewFetch()")
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("1 geschrieben", timeout=180000)
    written, = target.rglob("*.png")
    assert byte_label(written.stat().st_size) == expected_bytes
    assert pixel_digest(written, "RGB") == digest
    assert check_comparison(page.locator("#rows .compare-open")) == expected_bytes
    page.locator("#proof-open").click()
    proof.ready(page)
    proof_image = page.locator("#proof-grid img.proof-image")
    expect(proof_image).to_have_count(1)
    assert proof_image.evaluate("img => [img.naturalWidth, img.naturalHeight]") == [WIDTH, HEIGHT]
    # Sample the original using only a single additional pixel of canvas storage.
    assert proof_image.evaluate("""img => {
        const c = document.createElement('canvas');
        c.width = c.height = 1;
        const ctx = c.getContext('2d');
        ctx.drawImage(img, 1, 0, 1, 1, 0, 0, 1, 1);
        return [...ctx.getImageData(0, 0, 1, 1).data];
    }""") == [111, 21, 64, 255]
    page.locator("#proof-close").click()

    # With a byte copy the same budget fits the export, but not a single RGBA display surface.
    page.evaluate("""() => {
        window.largePngDecodes = 0;
        const bitmap = window.createImageBitmap;
        window.createImageBitmap = function(...args) {
            window.largePngDecodes++;
            return bitmap.apply(this, args);
        };
        const decode = HTMLImageElement.prototype.decode;
        HTMLImageElement.prototype.decode = function(...args) {
            window.largePngDecodes++;
            return decode.apply(this, args);
        };
    }""")
    recipe = root / "Kopie.json"
    write_json(recipe, {"schema_version": 1, "outputs": [{"copy_original": True}]})
    copy_target = root / "Kopien"
    configure(page, recipe, copy_target)
    ram.fill("128")
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled(timeout=60000)
    expect(page.locator("#rows .trial-unavailable")).to_contain_text("RAM")
    expect(page.locator("#rows .trial-open")).to_have_count(0)
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("1 geschrieben", timeout=60000)
    assert (copy_target / source.name).read_bytes() == source.read_bytes()
    compare = page.locator("#rows .compare-open")
    if compare.count():
        compare.click()
        expect(page.locator("#compare-status")).to_contain_text("RAM")
        expect(page.locator("#compare-images")).to_be_hidden()
        page.locator("#compare-close").click()
    else:
        expect(page.locator("#rows .compare-unavailable")).to_contain_text("RAM")
    for side in ("before", "after"):
        assert page.locator(f"#compare-{side}").evaluate("c => c.width === 0 && c.height === 0")
    page.locator("#proof-open").click()
    proof.ready(page)
    expect(page.locator("#proof-grid .proof-reason")).to_contain_text("RAM")
    expect(proof_image).to_have_count(0)
    assert page.evaluate("window.largePngDecodes") == 0
    page.locator("#proof-close").click()
    print(f"Windows: PNG {WIDTH} × {HEIGHT} in Vorschau, Exportvergleich und Prüfbogen sowie RAM-Ablehnung geprüft.", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("desktop", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--screenshot", type=Path)
    parser.add_argument("--copy-original-only", action="store_true", help="Only run the master copy and variant name comparison.")
    parser.add_argument("--conditions-only", action="store_true", help="Only test conditional variants and explanations.")
    parser.add_argument("--recipes-only", action="store_true", help="Check factory recipes, custom sizes, metadata and saved drafts.")
    parser.add_argument("--png-only", action="store_true", help="Only test PNG preset selection, recipe round trips and export.")
    parser.add_argument("--large-png-only", action="store_true", help="Run the opt-in large PNG preview and export check.")
    parser.add_argument("--photo-edit-only", action="store_true", help="Test ordered rotate and crop edits.")
    parser.add_argument("--series-crop-only", action="store_true", help="Test shared series cropping for folder and ZIP.")
    parser.add_argument("--delivery-only", action="store_true", help="Only test delivery verification and selective repair.")
    parser.add_argument("--proof-only", action="store_true", help="Only test the batch proof sheet with folder and ZIP input.")
    parser.add_argument("--source-format-only", action="store_true", help="Check recipe format labels, preview and export for PNG and PSD sources.")
    parser.add_argument("--psd-only", action="store_true", help="Run the PSD to WebP export and visual comparison.")
    parser.add_argument("--metadata-only", action="store_true", help="Exercise shared metadata sources, drafts and checked exports.")
    parser.add_argument("--media-tabs-only", action="store_true", help="Exercise independent image, video and audio jobs across tab switches.")
    parser.add_argument("--workspace-only", action="store_true", help="Check restored, compact and maximized windows with image, video and audio jobs.")
    parser.add_argument("--preview-loading-only", action="store_true", help="Test preview activity, errors and cancellation.")
    parser.add_argument("--appearance-only", action="store_true", help="Check system, light and dark appearance, saved preference and preview.")
    parser.add_argument("--updates-only", action="store_true", help="Check stable update notices and the release-page action.")
    parser.add_argument("--language-only", action="store_true", help="Check the desktop language preference and English media workflows.")
    parser.add_argument("--obs-video-only", action="store_true", help="Run the local OBS video export check using FFmpeg.")
    parser.add_argument("--audio-only", action="store_true", help="Run the local single-file and batch audio export checks.")
    parser.add_argument("--test-sound", action="store_true", help="Play the real completion sound before auto-quit.")
    parser.add_argument("--test-explorer", action="store_true", help="Require a visible Explorer view of the export folder.")
    parser.add_argument("--test-clipboard", action="store_true",
                        help="Also test Ctrl+V. Replaces the Windows clipboard; use an isolated test session.")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp, sync_playwright() as pw:
        # Hosted Windows can expose TEMP using a DOS alias such as RUNNER~1.
        root = Path(tmp).resolve()
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env = {**os.environ, "COMPRESSION_TOOL_LOG_DIR": str(root / "Protokolle"), "WEBVIEW2_USER_DATA_FOLDER": str(root / "WebView"),
               "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={port}"}
        process = subprocess.Popen([args.desktop.resolve()], env=env)
        try:
            browser = pw.chromium.connect_over_cdp(connect_url(port, process))
            page = wait_for_app_page(browser)
            # Keep the disposable OLE drop target on the primary display. A window
            # spanning monitors with different DPI can give the drag source a
            # physical target outside the desktop even when the WebView is visible.
            window = completion.native_window(process)
            assert ctypes.windll.user32.SetWindowPos(window, None, 24, 24, 0, 0, 0x0015)
            page.on("pageerror", lambda error: print(f"WebView: {error}", flush=True))
            page.on("console", lambda msg: print(f"WebView: {msg.text}", flush=True) if msg.type == "error" else None)
            expect(page.locator("#preview")).to_be_disabled()
            if args.updates_only:
                from desktop_updates import exercise as check_updates
                check_updates(page)
                return
            if args.language_only:
                from desktop_language import exercise
                exercise(page, process, root / "Language", native_files, args.screenshot)
                return
            page.locator("#language").select_option("de")
            expect(page.locator("html")).to_have_attribute("lang", "de")
            check_workspace_layout(page)
            check_context_help(page)
            if args.workspace_only:
                workspace.exercise(page, process, window, root / "Fensterlayout", check_workspace_columns,
                                   native_files, args.screenshot)
                return
            if args.preview_loading_only:
                preview_loading.exercise(page, root / "Vorschauladen", args.screenshot,
                                         lambda *paths: native_files("windows_drop.ps1", process.pid, *paths))
                return
            if args.appearance_only:
                appearance.exercise(page, root / "Darstellung", check_workspace_columns, args.screenshot)
                return
            if args.large_png_only:
                large_png(page, process, root / "Großes PNG")
                comparison.large_transformed(page, args.cli.resolve(), root / "Große Variante", configure=configure)
                return
            if args.recipes_only:
                recipe_editor(page, process, args.cli.resolve(), root / "Rezepteditor")
                editor_output_options(page, process, args.cli.resolve(), root / "Ausgabeoptionen")
                copyright_editor(page, process, args.cli.resolve(), root / "Copyright")
                source_format_labels(page, root / "Quellformat")
                edge_png_recipe(page, args.cli.resolve(), root / "Fotokanten")
                pixel_exact_png(page, process, args.cli.resolve(), root / "PNG-Presets")
                return
            if args.png_only:
                pixel_exact_png(page, process, args.cli.resolve(), root / "PNG-Presets")
                return
            if args.photo_edit_only:
                from desktop_photo_edit import exercise
                exercise(page, process, args.cli.resolve(), root / "Fotoausschnitt", editor_dialog, preview)
                return
            if args.series_crop_only:
                from desktop_series_crop import exercise
                exercise(page, process, args.cli.resolve(), root / "Serienzuschnitt", editor_dialog, preview)
                return
            if args.delivery_only:
                from desktop_delivery import exercise
                exercise(page, args.cli.resolve(), root / "Lieferprüfung", choose=choose, configure=configure)
                return
            if args.proof_only:
                proof.exercise(page, args.cli.resolve(), root / "Prüfbogen", choose=choose,
                               configure=configure, screenshot=args.screenshot)
                return
            if args.conditions_only:
                conditional_variants(page, process, args.cli.resolve(), root / "Bedingungen")
                return
            if args.source_format_only:
                source_format_labels(page, root / "Quellformat")
                return
            if args.psd_only:
                psd_export(page, process, root / "Photoshop", args.screenshot)
                return
            if args.metadata_only:
                from desktop_metadata import exercise
                exercise(page, process, root / "Metadaten", native_files, check_workspace_columns, args.screenshot)
                return
            if args.media_tabs_only:
                from desktop_media_tabs import exercise
                exercise(page, process, root / "Medienreiter", native_files, check_workspace_columns)
                return
            if args.obs_video_only:
                from desktop_obs_video import exercise
                from desktop_obs_batch import exercise as batch_export
                exercise(page, process, root / "OBS", native_files, args.screenshot)
                batch_export(page, process, root / "OBS-Stapel", native_files, args.screenshot)
                return
            if args.audio_only:
                from desktop_audio import exercise
                exercise(page, process, root / "Audio", native_files)
                return
            if args.copy_original_only:
                copy_original_and_variant_names(page, process, args.cli.resolve(), root / "Masterkopien")
                return
            from desktop_updates import exercise as check_updates
            check_updates(page)
            workspace.exercise(page, process, window, root / "Fensterlayout", check_workspace_columns)
            appearance.exercise(page, root / "Darstellung", check_workspace_columns)
            preview_loading.exercise(page, root / "Vorschauladen")
            conditional_variants(page, process, args.cli.resolve(), root / "Bedingungen")
            copy_original_and_variant_names(page, process, args.cli.resolve(), root / "Masterkopien")
            source_format_labels(page, root / "Quellformat")
            edge_png_recipe(page, args.cli.resolve(), root / "Fotokanten")
            psd_export(page, process, root / "Photoshop", None)
            page.locator("#reset").click()
            byte_limited_export(page, process, args.cli.resolve(), root / "Bytegrenzen")
            recipe_editor(page, process, args.cli.resolve(), root / "Rezepteditor")
            pixel_exact_png(page, process, args.cli.resolve(), root / "Pixelgleiche PNG")
            mixed_resize_filters(page, process, args.cli.resolve(), root / "Skalierungsfilter")
            editor_output_options(page, process, args.cli.resolve(), root / "Ausgabeoptionen")
            copyright_editor(page, process, args.cli.resolve(), root / "Copyright", args.test_clipboard)
            exact_export_sizes(page, args.cli.resolve(), root / "Bytebeispiele")
            selected_files(page, process, args.cli.resolve(), root / "Einzeldateien", args.test_clipboard)
            filtered_sources(page, process, args.cli.resolve(), root / "Quellenauswahl")
            comparison.exercise(page, args.cli.resolve(), root / "Bildvergleich", choose=choose,
                                drop_file=lambda path: native_files("windows_drop.ps1", process.pid, path))
            proof.exercise(page, args.cli.resolve(), root / "Prüfbogen", choose=choose, configure=configure)
            from desktop_photo_edit import exercise as check_photo_edit
            check_photo_edit(page, process, args.cli.resolve(), root / "Fotoausschnitt", editor_dialog, preview)
            from desktop_series_crop import exercise as check_series_crop
            check_series_crop(page, process, args.cli.resolve(), root / "Serienzuschnitt", editor_dialog, preview)
            from desktop_delivery import exercise as check_delivery
            check_delivery(page, args.cli.resolve(), root / "Lieferprüfung", choose=choose, configure=configure)
            for name, zipped in [("Ordner", False), ("Archiv", True)]:
                successful(page, process, args.cli.resolve(), root / name, zipped)
            partial_root = root / "Teilfehler"
            partial_root.mkdir()
            log_file, = (root / "Protokolle").glob("*.jsonl")
            partial(page, args.cli.resolve(), partial_root, args.screenshot, log_file)
            page.locator("details.diagnostics summary").click()
            expect(page.locator("#log-path")).to_contain_text(".jsonl")
            log_file = Path(page.locator("#log-path").inner_text())
            assert log_file.parent == root / "Protokolle"
            check_live_log(page, log_file, root / "Pixeldichte")
            completion_exports(page, process, args.cli.resolve(), root / "Abschlussaktionen", log_file,
                               args.test_sound, args.test_explorer or args.test_sound)
        except Exception:
            if 'page' in locals() and not page.is_closed():
                print(page.locator("body").inner_text()[:2500], flush=True)
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=15)
    methods = "Dialog, Drag-and-drop und Strg+V" if args.test_clipboard else "Dialog und Drag-and-drop"
    print(f"Windows-Fenster: Rezepteditor, Einzeldateien ({methods}), sortierbare Quellenliste, "
          "Formatauswahl für Einzeldateien, Ordner und ZIP, Vorher-Nachher-Vergleich, Export, Teilfehler, Abbruch, "
          "Abschlussaktionen und Live-Protokoll geprüft.")


if __name__ == "__main__":
    main()
