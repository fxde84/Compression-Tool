"""Exercise the three-column workspace at real Windows window sizes."""
import ctypes
from ctypes.wintypes import RECT
import re
import shutil

from PIL import Image
from playwright.sync_api import expect

from audio_cli import recording
from video_cli import FIXTURE


def dimensions(page):
    return page.evaluate("() => [innerWidth, innerHeight]")


def check_page_fits(page):
    metrics = page.evaluate("""() => {
        const {scrollWidth, scrollHeight, clientWidth, clientHeight} = document.scrollingElement;
        return [scrollWidth, scrollHeight, clientWidth, clientHeight, innerWidth, innerHeight, scrollX, scrollY];
    }""")
    assert metrics[:2] == metrics[2:4] == metrics[4:6] and metrics[6:] == [0, 0], metrics


def visible_control(control, *, allow_scroll=False):
    if allow_scroll:
        control.scroll_into_view_if_needed()
    expect(control).to_be_in_viewport(ratio=.98)
    # A pinned footer or another scroll container can cover a control that is
    # geometrically inside the viewport. Check its actual pointer target too.
    assert control.evaluate("""el => {
        const box = el.getBoundingClientRect();
        return el.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
    }"""), control


def check_image_results(page):
    for selector in ("#source-table", "#panel-images .result-body"):
        pane = page.locator(selector)
        assert pane.evaluate("el => el.scrollWidth <= el.clientWidth"), selector
    assert page.locator("#count").evaluate("""count => {
        const heading = count.parentElement.querySelector(".help-line").getBoundingClientRect();
        const label = count.getBoundingClientRect();
        return heading.bottom <= label.top || heading.right <= label.left;
    }""")
    first = page.locator("#rows tr").first
    for selector in (".dest", ".output-dimensions", ".flag"):
        expect(first.locator(selector)).to_be_visible()


def exercise(page, process, window, root, check_columns, native_files=None, screenshot=None):
    root.mkdir()
    images = root / "Bilder"
    images.mkdir()
    for i in range(24):
        Image.new("RGB", (72, 48), (38, 55 + i * 4, 90)).save(images / f"Szene-{i + 1:02}.png")
    page.locator("#source").fill(str(images))
    expect(page.locator("#source-rows tr")).to_have_count(24)
    page.locator("#recipe").select_option("webp")
    variant = page.locator(".editor-variant").first
    expect(variant.locator(".variant-format")).to_be_visible()
    expect(variant.locator(".variant-mode")).to_be_visible()
    expect(variant.locator(".variant-quality")).to_be_hidden()
    options = variant.locator(".variant-options > summary")
    options.click()
    expect(variant.locator(".variant-preset")).to_be_visible()
    options.click()
    preview_button = page.locator("#preview")
    primary = re.compile(r"\bprimary\b")
    expect(preview_button).to_have_class(primary)
    preview_button.click()
    expect(page.locator("#rows .dest")).to_have_count(24)
    expect(preview_button).not_to_have_class(primary)
    expect(page.locator("#run")).to_be_enabled()

    if native_files:
        page.locator("#tab-video").click()
        clips = [root / f"{name}.mp4" for name in ("Kommentar", "Spielaufnahme")]
        for clip in clips:
            shutil.copyfile(FIXTURE, clip)
        native_files("windows_drop.ps1", process.pid, *clips)
        expect(page.locator("#video-batch-rows li")).to_have_count(len(clips))
        settings = page.locator("#video-batch-settings")
        expect(settings.get_by_role("heading", level=3)).to_have_text(["Für alle Aufnahmen", "Je Aufnahme"])
        expect(settings.locator("#video-batch-limit")).to_be_hidden()
        page.locator("#video-batch-profile").select_option("webm")
        for index, clip in enumerate(clips, 1):
            page.locator("#video-batch-edit-row").select_option(label=clip.name)
            page.locator("#video-batch-editor .batch-track").select_option(str(index))
            page.locator("#video-batch-editor .batch-limit").fill("8")
        page.locator("#video-batch-action").click()
        expect(page.locator("#video-batch-action")).to_have_text("WebM exportieren", timeout=30000)
        page.locator("#tab-audio").click()
        wav = root / "Kommentar.wav"
        recording(wav)
        native_files("windows_drop.ps1", process.pid, wav)
        page.locator("#audio-profile").select_option("mp3")
        page.locator("#audio-bitrate").select_option("128")
        details = page.locator("#audio-format-details > summary")
        details.click()
        expect(page.locator("#audio-format")).to_be_visible()
        details.click()
        page.locator("#audio-action").click()
        expect(page.locator("#audio-action")).to_have_text("Export starten", timeout=30000)

    api = ctypes.windll.user32
    outer, client = RECT(), RECT()
    assert api.GetWindowRect(window, ctypes.byref(outer))
    assert api.GetClientRect(window, ctypes.byref(client))
    start_width, start_height = dimensions(page)
    # Win32 may virtualize coordinates depending on the monitor's DPI.
    scale_x, scale_y = client.right / start_width, client.bottom / start_height
    window_width, window_height = outer.right - outer.left, outer.bottom - outer.top

    def wait_for_resize():
        actual = RECT()
        assert api.GetClientRect(window, ctypes.byref(actual))
        page.wait_for_function("""([width, height]) =>
            Math.abs(innerWidth - width) <= 2 && Math.abs(innerHeight - height) <= 2""",
            arg=[actual.right / scale_x, actual.bottom / scale_y])

    def check_tabs(*, capture=False, compact=False):
        for kind in ("images", "video", "audio", "metadata"):
            page.locator("#tab-" + kind).click()
            panel = page.locator("#panel-" + kind)
            check_page_fits(page)
            check_columns(panel)
            for column in ("sources", "settings", "results"):
                visible_control(panel.locator(f'[data-column="{column}"] h2').first)
            log = page.locator(".diagnostics > summary")
            visible_control(log)
            if capture and screenshot:
                suffix = {"images": "-bilder", "video": "", "audio": "-audio", "metadata": "-metadaten"}[kind]
                page.screenshot(path=str(screenshot.with_stem(screenshot.stem + suffix)))
            if kind != "metadata":
                visible_control(page.locator(f"#{kind}-metadata"))
            if kind == "images":
                visible_control(page.locator("#preview"))
                visible_control(page.locator("#run"))
                last_source = page.locator("#source-rows tr").last.get_by_role("checkbox")
                visible_control(last_source, allow_scroll=True)
                if compact:
                    assert last_source.evaluate("""el => {
                        for (let node = el.parentElement; node && node !== document.body; node = node.parentElement) {
                            if (node.scrollTop > 0) return true;
                        }
                        return false;
                    }""")
                    check_image_results(page)
                    visible_control(page.locator("#sort-size"), allow_scroll=True)
                    visible_control(page.locator("#source-format"), allow_scroll=True)
                    visible_control(page.locator('button[data-help="selection"]'))
                    details = page.locator("#performance-options")
                    details.locator("summary").click()
                    visible_control(page.locator("#ram-limit"), allow_scroll=True)
                    details.locator("summary").click()
                visible_control(page.locator("#add-files"), allow_scroll=True)
                visible_control(page.locator("#recipe"), allow_scroll=True)
            elif kind == "metadata":
                visible_control(page.locator("#metadata-origin"), allow_scroll=True)
                visible_control(page.locator("#metadata-filter"))
                visible_control(page.locator("#metadata-destination"))
                visible_control(page.locator("#metadata-undo"))
                visible_control(page.locator("#metadata-export"))
                rows = page.locator("#metadata-sources button")
                rows.last.scroll_into_view_if_needed()
                visible_control(rows.last)
                visible_control(page.locator("#metadata-origin"))
                visible_control(page.locator("#metadata-filter"))
                visible_control(page.locator("#metadata-export"))
            elif native_files:
                prefix = "video-batch" if kind == "video" else "audio"
                target_id = "#video-batch-output" if kind == "video" else "#audio-destination"
                visible_control(page.locator(target_id), allow_scroll=True)
                visible_control(page.locator(f"#{prefix}-action"), allow_scroll=True)
                visible_control(page.locator(f"#{prefix}-profile"), allow_scroll=True)
            check_page_fits(page)
            log.click()
            visible_control(page.locator("#open-log"), allow_scroll=True)
            check_page_fits(page)
            log.click()

    appearance = page.locator("#appearance")
    previous_appearance = appearance.input_value()
    try:
        if screenshot:
            appearance.select_option("dark")
        check_tabs(capture=True)
        assert api.SetWindowPos(window, None, 0, 0, round(window_width + (760 - start_width) * scale_x),
                                round(window_height + (570 - start_height) * scale_y), 0x0016)
        wait_for_resize()
        compact = dimensions(page)
        assert abs(compact[0] - 760) <= 2 and abs(compact[1] - 570) <= 2, compact
        check_tabs(compact=True)
        page.locator("#tab-images").click()
        page.locator("#run").click()
        expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
        expect(page.locator("#rows .flag.ok")).to_have_count(24)
        expect(page.locator("#rows .size-output")).to_have_count(24)
        check_image_results(page)
        totals = page.locator("#size-totals")
        expect(totals.locator("#total-change")).to_be_hidden()
        page.locator("#panel-images .result-body").evaluate("el => el.scrollTop = 0")
        expect(page.locator("#rows .flag").first).to_be_in_viewport()
        totals.locator("summary").click()
        expect(totals.locator("#total-change")).to_be_visible()
        expect(preview_button).to_have_class(primary)
        api.ShowWindow(window, 3)  # SW_MAXIMIZE
        assert api.IsZoomed(window)
        wait_for_resize()
        maximized = dimensions(page)
        assert maximized[0] > compact[0] or maximized[1] > compact[1], (compact, maximized)
        check_tabs()
        print(f"Windows-Arbeitsfläche bei {start_width} × {start_height}, {compact[0]} × {compact[1]} und "
              f"maximiert bei {maximized[0]} × {maximized[1]} ohne Seiten-Scrollleiste geprüft.", flush=True)
    finally:
        if api.IsZoomed(window):
            api.ShowWindow(window, 9)  # SW_RESTORE
        assert api.SetWindowPos(window, None, outer.left, outer.top, window_width, window_height, 0x0014)
        wait_for_resize()
        if screenshot:
            appearance.select_option(previous_appearance)
        page.reload()
