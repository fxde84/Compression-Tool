"""Verify the comparison dialog against the original image and a separate CLI export."""
import base64
import hashlib
import io
import zipfile
from decimal import Decimal, ROUND_HALF_UP
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, PngImagePlugin
from playwright.sync_api import expect

from resize_cli import invoke, write_json


def byte_label(count):
    return f"{count:,} Byte".replace(",", ".")


def change_label(before, after):
    difference = after - before
    percent = Decimal(100 * abs(difference)) / before
    rounded = percent.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)
    amount = f"{rounded:,.2f}".rstrip("0").rstrip(".").translate(str.maketrans(",.", ".,"))
    if 0 < percent < Decimal("0.01"):
        amount = "< 0,01"
    direction = " Ersparnis" if difference < 0 else " Zuwachs" if difference > 0 else ""
    return f"{byte_label(abs(difference))} ({amount} %){direction}"


def motif(size, colors):
    image = Image.new("RGBA", size, (255, 0, 255, 0))
    w, h = size
    paint = ImageDraw.Draw(image)
    paint.rectangle((3, 10, w - 5, h - 4), fill=colors[0] + (255,))
    paint.ellipse((w // 3, 8, w - 2, h - 7), fill=colors[1] + (119,))
    paint.line((6, h - 2, w - 2, 8), fill=(255, 255, 255, 204), width=2)
    return image


def canvas_matches(canvas, expected):
    """Read the actual shown backing canvas at its native resolution, independent of CSS zoom."""
    data = canvas.evaluate("c => c.toDataURL('image/png').split(',')[1]")
    with Image.open(io.BytesIO(base64.b64decode(data))) as stored:
        actual = stored.convert("RGBA")
    assert actual.size == expected.size, (actual.size, expected.size)
    assert actual.getchannel("A").tobytes() == expected.getchannel("A").tobytes()
    # WebView2 can round partial-alpha colors on a premultiplied surface. Check all
    # visible RGB samples against Pillow on black and white, allowing only one code unit.
    for backdrop in ("black", "white"):
        base = Image.new("RGBA", expected.size, backdrop)
        surfaces = [Image.alpha_composite(base, item).convert("RGB") for item in (actual, expected)]
        error = ImageChops.difference(*surfaces).getextrema()
        assert all(high <= 1 for _, high in error), (backdrop, error, actual.size)


def zoom_matches(page, sizes, zoom):
    for role, size in zip(("before", "after"), sizes):
        canvas = page.locator("#compare-" + role)
        width, height, native_w, native_h, rendering = canvas.evaluate("""c => {
            const box = c.getBoundingClientRect();
            return [box.width * devicePixelRatio, box.height * devicePixelRatio,
                    c.width, c.height, getComputedStyle(c).imageRendering];
        }""")
        assert (native_w, native_h) == size
        assert abs(width - zoom * native_w) < .1 and abs(height - zoom * native_h) < .1, (size, width, height, zoom)
        if zoom > 1:
            assert rendering == "pixelated", rendering


def appearance(page, sizes):
    zoom = page.locator("#compare-zoom")
    expect(zoom).to_have_value("1")
    zoom_matches(page, sizes, 1)
    for factor in (2, 4, 8, 1):
        zoom.select_option(str(factor))
        zoom_matches(page, sizes, factor)
    control = page.locator("#compare-background")
    expect(control).to_have_value("checker")
    for setting in ("light", "dark", "checker"):
        control.select_option(setting)
        expect(page.locator("#compare-images")).to_have_attribute("data-background", setting)
        # A screenshot includes the actual background behind the transparent canvas.
        # Sample inside the unpainted top margin, outside any border and scrollbars.
        png = page.locator("#compare-before").screenshot(scale="device")
        with Image.open(io.BytesIO(png)) as image:
            top = image.convert("RGB").crop((2, 2, image.width - 2, 4))
        colors = set(top.get_flattened_data())
        if setting == "checker":
            assert (255, 255, 255) in colors and (196, 204, 199) in colors, colors
        else:
            assert colors == ({(255, 255, 255)} if setting == "light" else {(0, 0, 0)}), colors


def fixture(root):
    album = root / "Album"
    first, second = album / "Nord/Motiv.png", album / "Süd/Motiv.png"
    for path, size, colors in [(first, (53, 35), ((242, 64, 51), (45, 205, 198))),
                               (second, (35, 51), ((88, 104, 241), (217, 180, 39)))]:
        path.parent.mkdir(parents=True)
        motif(size, colors).save(path, compress_level=0)
    archive_path = root / "Album.zip"
    with zipfile.ZipFile(archive_path, "w", zipfile.ZIP_DEFLATED) as package:
        for path in (second, first):
            package.write(path, path.relative_to(root).as_posix())
    settings = root / "Varianten.json"
    write_json(settings, {"schema_version": 1, "preserve_folders": True, "outputs": [
        {"folder": label, "format": "png", "preset": "fast_rgba",
         "resize": {"size": {"mode": "width", "width": width}, "resampling": "smooth"}}
        for label, width in [("Mini", 17), ("Detail", 23)]]})
    return first, album, archive_path, settings


def check_trial(page, button, result):
    """Compare the containers passed to the actual WebView decoder with original and CLI."""
    plan = result["plan"]
    path = Path(plan["source"])
    if "archive_member" in plan:
        with zipfile.ZipFile(path) as archive:
            original = archive.read(plan["archive_member"])
    else:
        original = path.read_bytes()
    candidate = Path(plan["destination"]).read_bytes()
    original_decoder = page.evaluate_handle("() => window.createImageBitmap")
    try:
        page.evaluate("""() => {
            const decode = window.createImageBitmap.bind(window);
            window.trialHashes = [];
            window.createImageBitmap = async (blob, ...options) => {
                const index = window.trialHashes.length;
                window.trialHashes.push(null);
                const hash = await crypto.subtle.digest("SHA-256", await blob.arrayBuffer());
                window.trialHashes[index] = [...new Uint8Array(hash)];
                return decode(blob, ...options);
            };
        }""")
        button.click()
        expect(page.locator("#compare-images")).to_be_visible(timeout=30000)
        hashes = page.evaluate("window.trialHashes")
        assert [bytes(item) for item in hashes] == [hashlib.sha256(data).digest()
                                                    for data in (original, candidate)], plan["destination"]
        for side, data in (("before", original), ("after", candidate)):
            expect(page.locator(f"#compare-{side}-bytes")).to_have_text(byte_label(len(data)))
        change = ("Gleiche Dateigröße" if len(original) == len(candidate)
                  else change_label(len(original), len(candidate)))
        expect(page.locator("#compare-difference")).to_have_text(change)
        page.keyboard.press("Escape")
        expect(button).to_be_focused()
    finally:
        page.evaluate("decoder => { window.createImageBitmap = decoder; delete window.trialHashes; }",
                      original_decoder)
        original_decoder.dispose()


def large_transformed(page, cli, root, *, configure):
    """The source is inspectable while a genuinely different candidate is being encoded."""
    page.locator("#reset").click()
    root.mkdir()
    original = root / "Breit.png"
    with Image.new("RGB", (4000, 2000), (26, 40, 84)) as image:
        ImageDraw.Draw(image).rectangle((1300, 400, 2800, 1600), fill=(240, 32, 99))
        image.save(original)
    archive = root / "Fotos.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        package.write(original, original.name)
    recipe = root / "Klein.json"
    write_json(recipe, {"schema_version": 1, "outputs": [{
        "format": "webp", "resize": {"size": {"mode": "width", "width": 100}},
    }]})
    reference_dir = root / "CLI"
    result, = invoke(cli, "run", "--recipe", recipe, "--input", archive, "--output", reference_dir)["outputs"]
    assert result["verified"]
    reference = Path(result["plan"]["destination"])
    target = root / "Fenster"
    page.locator("#source").fill(str(archive))
    configure(page, recipe, target)
    page.locator("#preview").click()
    trial = page.locator("#rows .trial-open")
    expect(trial).to_be_enabled(timeout=60000)
    # Hold the first command before it reaches Rust; cancel that opening. Reopen
    # and release the stale and current requests independently to check isolation.
    page.evaluate("""() => {
        const previous = window.fetch;
        window.transformGates = [];
        window.fetch = async (...args) => {
            if (new URL(args[0], location.href).pathname === '/measure_preview_variant') {
                await new Promise(resolve => window.transformGates.push(resolve));
            }
            return previous.apply(window, args);
        };
        window.endTransformTest = () => { window.fetch = previous; };
    }""")
    status = page.locator("#compare-status")
    before = page.locator("#compare-before")
    after = page.locator("#compare-after")
    try:
        for index in range(2):
            trial.click()
            expect(status).to_have_attribute("data-state", "loading-after", timeout=60000)
            expect(page.locator("#compare-images")).to_be_visible()
            assert before.evaluate("c => [c.width, c.height]") == [4000, 2000]
            assert before.evaluate("c => [...c.getContext('2d').getImageData(1400, 500, 1, 1).data]") == [240, 32, 99, 255]
            assert after.evaluate("c => [c.width, c.height]") == [0, 0]
            expect(page.locator("#compare-after-bytes")).to_have_text("")
            page.wait_for_function("count => window.transformGates.length === count", arg=index + 1)
            if index == 0:
                page.locator("#compare-close").click()
        page.evaluate("() => window.transformGates.forEach(release => release())")
        expect(status).to_have_attribute("data-state", "ready", timeout=60000)
        with Image.open(reference) as expected:
            assert expected.size == (100, 50)
            canvas_matches(after, expected.convert("RGBA"))
        expect(page.locator("#compare-after-bytes")).to_have_text(byte_label(reference.stat().st_size))
        assert not target.exists()
        page.locator("#compare-close").click()
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("1 geschrieben", timeout=60000)
        assert reference.read_bytes() == (target / reference.name).read_bytes()
    finally:
        page.evaluate("() => { window.transformGates.forEach(release => release()); window.endTransformTest(); }")


def exercise(page, cli, root, *, choose, drop_file):
    first, album, archive_path, settings = fixture(root)
    dialog = page.locator("#image-comparison")
    pictures = page.locator("#compare-images")
    close = page.locator("#compare-close")
    for entry, input_path in [("Datei", first), ("Ordner", album), ("ZIP", archive_path)]:
        dest, ref = root / ("Fenster-" + entry), root / ("CLI-" + entry)
        if entry == "Datei":
            drop_file(first)
            expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")
        else:
            page.locator("#source").fill(str(input_path))
        choose(page, settings, dest)
        expect(page.locator("#rows .compare-open")).to_have_count(0)
        report = invoke(cli, "run", "--recipe", settings, "--file" if entry == "Datei" else "--input",
                        input_path, "--output", ref)
        rows = report["outputs"]
        assert report["status"] == "completed" and len(rows) == (2 if entry == "Datei" else 4)
        for result in reversed(rows):
            relative = Path(result["plan"]["destination"]).relative_to(ref)
            row = page.locator("#rows tr").filter(has=page.get_by_text(str(relative), exact=True))
            check_trial(page, row.locator(".trial-open"), result)
            assert not dest.exists()
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
        expect(page.locator("#rows .compare-open")).to_have_count(len(rows))

        def trigger(relative):
            row = page.locator("#rows tr").filter(has=page.get_by_text(str(relative), exact=True))
            return row.locator(".compare-open")

        def rejected(relative, side):
            launch = trigger(relative)
            launch.click()
            status = page.locator("#compare-status")
            expect(status).to_have_attribute("data-state", "error")
            expect(status).to_contain_text(side)
            expect(pictures).to_be_hidden()
            for name in ("before", "after"):
                assert page.locator("#compare-" + name).evaluate("c => c.width === 0 && c.height === 0")
            close.click()
            expect(launch).to_be_focused()

        # Reverse report order. Names repeat across folders and between output variants.
        for n, result in enumerate(reversed(rows)):
            plan = result["plan"]
            cli_file = Path(plan["destination"])
            relative = cli_file.relative_to(ref)
            assert result["verified"] and cli_file.read_bytes() == (dest / relative).read_bytes()
            if entry == "ZIP":
                member = plan["archive_member"]
                assert member.startswith("Album/")
                with zipfile.ZipFile(archive_path) as package, Image.open(io.BytesIO(package.read(member))) as master:
                    before = master.convert("RGBA")
            else:
                with Image.open(plan["source"]) as master:
                    before = master.convert("RGBA")
            with Image.open(cli_file) as image:
                after = image.convert("RGBA")
            launch = trigger(relative)
            launch.click()
            expect(dialog).to_be_visible()
            expect(pictures).to_be_visible()
            expect(close).to_be_focused()
            for role, image in (("before", before), ("after", after)):
                name = page.locator(f"#compare-{role}-name")
                expect(name).to_have_text("Motiv.png")
                title = name.get_attribute("title").splitlines()
                if role == "before":
                    assert Path(title[0]).samefile(plan["source"])
                    if entry == "ZIP":
                        assert title[1:] == [member]
                else:
                    assert Path(title[0]).samefile(dest / relative)
                expect(page.locator(f"#compare-{role}-size")).to_have_text(f"{image.width} × {image.height} px")
                canvas_matches(page.locator("#compare-" + role), image)
            if entry == "Datei" and n == 0:
                appearance(page, [before.size, after.size])
            if n % 2:
                close.click()
            else:
                page.keyboard.press("Escape")
            expect(dialog).to_be_hidden()
            expect(launch).to_be_focused()

        if entry == "Ordner":
            # Same dimensions and byte length, different pixels. A cached photo from the
            # preceding dialog must never appear in place of the hash-checked original.
            previous = first.read_bytes()
            motif((53, 35), ((8, 7, 6), (50, 67, 25))).save(first, compress_level=0)
            assert first.stat().st_size == len(previous) and first.read_bytes() != previous
            rejected(Path("Mini/Nord/Motiv.png"), "Original")
            first.write_bytes(previous)
        if entry == "ZIP":
            # The archive member can still be read; failure of the second side must clear both canvases.
            missing = Path("Detail/Süd/Motiv.png")
            (dest / missing).rename(dest / missing.with_suffix(".missing"))
            rejected(missing, "Export")
        if entry == "Datei":
            page.locator("#preview").click()
            expect(page.locator("#run")).to_be_enabled()
            page.locator("#run").click()
            expect(page.get_by_text("Übersprungen", exact=True)).to_have_count(len(rows))
            expect(page.locator("#rows .compare-open")).to_have_count(0)
        page.locator("#reset").click()
        expect(dialog).to_be_hidden()
        expect(page.locator("#rows .compare-open")).to_have_count(0)
    xmp_orientation(page, cli, root, choose)


def xmp_orientation(page, cli, root, choose):
    source = root / "XMP"
    source.mkdir()
    photo = source / "Spiegelung.png"
    master = motif((52, 36), ((39, 183, 71), (218, 73, 156))).resize((1248, 864), Image.Resampling.NEAREST)
    tags = PngImagePlugin.PngInfo()
    tags.add_itxt("XML:com.adobe.xmp", """<x:xmpmeta xmlns:x="adobe:ns:meta/">
      <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
        <rdf:Description rdf:about="" xmlns:tiff="http://ns.adobe.com/tiff/1.0/" tiff:Orientation="7"/>
      </rdf:RDF></x:xmpmeta>""")
    master.save(photo, pnginfo=tags)
    with Image.open(photo) as saved:
        assert "exif" not in saved.info and "XML:com.adobe.xmp" in saved.info
    recipe = root / "XMP.json"
    write_json(recipe, {"schema_version": 1, "outputs": [
        {"folder": "Klein", "format": "png",
         "resize": {"resampling": "nearest", "size": {"mode": "width", "width": 18}}}]})
    reference = root / "CLI-XMP"
    report = invoke(cli, "run", "--recipe", recipe, "--input", source, "--output", reference)
    row, = report["outputs"]
    resize = row["plan"]["resize"]
    assert row["verified"] and resize.get("exif_orientation", 1) == 1 and resize["applied_orientation"] == 7
    expected = master.transpose(Image.Transpose.TRANSVERSE)
    with Image.open(reference / "Klein" / photo.name) as exported:
        after = exported.convert("RGBA")
    assert after.size == (18, 26)
    assert after.tobytes() == expected.resize(after.size, Image.Resampling.NEAREST).tobytes()
    page.locator("#source").fill(str(source))
    choose(page, recipe, root / "Fenster-XMP")
    page.locator("#rows .trial-open").click()
    expect(page.locator("#compare-images")).to_be_visible()
    zoom = page.locator("#compare-zoom")
    expect(zoom).to_have_value("fit")
    for role in ("before", "after"):
        assert page.locator("#compare-" + role).evaluate("""c => {
            const pane = c.closest('.compare-viewport');
            const size = c.getBoundingClientRect();
            return size.width > 0 && size.width <= pane.clientWidth + 1
                && size.height > 0 && size.height <= pane.clientHeight + 1;
        }""")
    zoom.select_option("1")
    zoom_matches(page, [expected.size, after.size], 1)
    canvas_matches(page.locator("#compare-before"), expected)
    canvas_matches(page.locator("#compare-after"), after)
    page.locator("#compare-close").click()
    assert not (root / "Fenster-XMP").exists()
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    page.locator("#rows .compare-open").click()
    expect(page.locator("#compare-images")).to_be_visible()
    canvas_matches(page.locator("#compare-before"), expected)
    canvas_matches(page.locator("#compare-after"), after)
    page.locator("#compare-close").click()
    page.locator("#reset").click()
