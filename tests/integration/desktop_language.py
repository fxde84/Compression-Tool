"""Verify the stored desktop language and export workflows in the Windows WebView."""

import ctypes
import shutil

from PIL import Image
from playwright.sync_api import expect

from audio_cli import decode, recording
from video_cli import FIXTURE, check_mp4


def check_system_language(page):
    language = page.locator("#language")
    html = page.locator("html")
    windows_language = "de" if ctypes.windll.kernel32.GetUserDefaultUILanguage() & 0x03ff == 7 else "en"
    expect(language).to_have_value("system")
    assert page.evaluate("window.__FX_SYSTEM_LANGUAGE__") == windows_language
    expect(html).to_have_attribute("lang", windows_language)

    # Simulate different display languages without changing Windows settings.
    # A German secondary preference must not override a non-German primary one.
    page.add_init_script("""(() => {
        const locale = () => sessionStorage.getItem('test-display-language');
        if (!locale()) return;
        Object.defineProperty(window, '__FX_SYSTEM_LANGUAGE__', {
            configurable: true, get: () => sessionStorage.getItem('test-native-language') || undefined, set() {}
        });
        Object.defineProperty(navigator, 'languages', {get: () => [locale(), 'de-DE']});
        Object.defineProperty(navigator, 'language', {get: locale});
    })();""")
    for locale, expected in (("de-AT", "de"), ("de", "de"), ("en-US", "en"), ("fr-CH", "en"), ("ja-JP", "en")):
        page.evaluate("value => sessionStorage.setItem('test-display-language', value)", locale)
        page.reload()
        expect(language).to_have_value("system")
        expect(html).to_have_attribute("lang", expected)

    language.select_option("de")
    page.reload()
    expect(language).to_have_value("de")
    expect(html).to_have_attribute("lang", "de")
    language.select_option("system")
    expect(html).to_have_attribute("lang", "en")

    # Native Windows language has precedence even when the WebView prefers Japanese.
    page.evaluate("sessionStorage.setItem('test-native-language', 'de')")
    page.reload()
    expect(html).to_have_attribute("lang", "de")
    language.select_option("en")
    page.reload()
    expect(language).to_have_value("en")
    expect(html).to_have_attribute("lang", "en")
    language.select_option("system")
    expect(html).to_have_attribute("lang", "de")
    page.evaluate("""() => {
        sessionStorage.removeItem('test-native-language');
        sessionStorage.removeItem('test-display-language');
    }""")
    page.reload()
    expect(language).to_have_value("system")
    expect(html).to_have_attribute("lang", windows_language)


def help_texts(page):
    return page.locator("button[data-help]").evaluate_all("""buttons => Object.fromEntries(buttons.map(button => [
        button.dataset.help, document.getElementById(button.getAttribute('aria-controls')).querySelector('p').textContent
    ]))""")


def exercise(page, process, root, native_files, screenshot=None):
    root.mkdir()
    sources = root / "Bilder"
    sources.mkdir()
    image = sources / "Bildexport.png"
    Image.new("RGBA", (96, 64), (35, 91, 178, 210)).save(image)
    original_image = image.read_bytes()

    variant = page.locator("#language")
    check_system_language(page)
    variant.select_option("de")
    page.evaluate("window.testDocument = document")
    expect(page.locator("html")).to_have_attribute("lang", "de")
    expect(page.get_by_role("tab", name="Bilder")).to_be_visible()
    expect(page.locator("#recipe")).to_have_value("original")
    expect(page.locator(".variant-format")).to_have_value("")
    expect(page.locator(".variant-mode")).to_have_value("original")
    german_help = help_texts(page)
    selected_recipe = page.locator("#recipe option:checked").inner_text()
    assert selected_recipe in german_help["recipe"]
    assert "„Wie Quelle“ und „Originalgröße“" in german_help["recipe"]
    assert "PSD-Dateien" in german_help["recipe"]
    assert "ZIP-Archiv" in german_help["source"] and "WebP" not in german_help["source"]
    page.locator("#source").fill(str(sources))
    expect(page.locator("#source-rows")).to_contain_text(image.name)
    variant.select_option("en")
    expect(page.locator("#source-rows")).to_contain_text(image.name)
    expect(page.locator("#source")).to_have_value(str(sources))
    expect(page.locator("#source-status")).to_contain_text("1 of 1 source selected")
    assert page.evaluate("window.testDocument === document")
    expect(page.locator("html")).to_have_attribute("lang", "en")
    expect(page.get_by_role("combobox", name="Language")).to_have_value("en")
    expect(page.get_by_role("tab", name="Images")).to_be_visible()
    expect(page.locator("#language-status")).to_be_hidden()
    english_help = help_texts(page)
    assert german_help.keys() == english_help.keys()
    for topic, german_text in german_help.items():
        assert english_help[topic].strip() and english_help[topic] != german_text, topic
    page.get_by_role("button", name="About: Recipe selection").click()
    help_popup = page.locator(".help-popover:popover-open")
    expect(help_popup).to_contain_text(page.locator("#recipe option:checked").inner_text())
    expect(help_popup).to_contain_text("“Same as source” and “Original dimensions”")
    expect(help_popup).to_contain_text("For PSD files")
    page.keyboard.press("Escape")

    page.locator("#recipe").select_option("editor")
    editor = page.locator("#recipe-editor")
    expect(editor.get_by_role("heading", name="Output variants")).to_be_visible()
    editor.get_by_role("button", name="New", exact=True).click()
    editor.get_by_role("combobox", name="Output format").select_option("png")
    variant.select_option("de")
    expect(editor.get_by_role("combobox", name="Ausgabeformat")).to_have_value("png")
    variant.select_option("en")
    expect(editor.get_by_role("combobox", name="Output format")).to_have_value("png")
    recipe = root / "Eigenes Rezept.json"
    editor.get_by_role("button", name="Save as…").click()
    native_files("windows_choose_files.ps1", process.pid, "-Save", "-English", recipe)
    expect(page.locator("#editor-file-status")).to_contain_text(recipe.name)
    assert recipe.is_file()

    page.locator("#source").fill("relative-image-path")
    expect(page.locator("#source-status")).to_contain_text("Choose a full folder or ZIP path")
    page.locator("#source").fill(str(sources))
    expect(page.locator("#source-rows")).to_contain_text(image.name)
    expect(page.locator("#source-status")).to_contain_text("1 of 1 source selected")
    destination = root / "Image output"
    page.locator("#output").fill(str(destination))
    page.locator("#recipe").select_option("webp")
    page.get_by_role("button", name="Create preview").click()
    expect(page.locator("#rows .dest")).to_have_text("Bildexport.webp")
    variant.select_option("de")
    expect(page.get_by_role("button", name="Export starten", exact=True)).to_be_enabled()
    expect(page.locator("#recipe")).to_have_value("webp")
    expect(page.locator("#output")).to_have_value(str(destination))
    variant.select_option("en")
    page.locator("#rows .trial-open").click()
    comparison = page.get_by_role("dialog", name="Image preview")
    expect(comparison).to_be_visible()
    expect(page.locator("#compare-before-name")).to_have_text(image.name)
    expect(page.locator("#compare-after-bytes")).to_contain_text("bytes")
    comparison.locator('button[data-help="comparison"]').click()
    expect(help_popup).to_contain_text("a trial output made with the current settings")
    expect(help_popup).to_contain_text("After export, “Compare images” shows the saved file")
    page.keyboard.press("Escape")
    page.get_by_role("button", name="Close", exact=True).click()
    page.locator("#delivery-options summary").click()
    page.get_by_role("checkbox", name="Save a verification manifest during export").check()
    page.get_by_role("button", name="Start export", exact=True).click()
    expect(page.locator("#summary")).to_contain_text("Export complete", timeout=30000)
    expect(page.locator("#total-change")).to_contain_text("saved")
    expect(page.locator("#delivery-saved")).to_contain_text("Verification manifest saved")
    variant.select_option("de")
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen")
    expect(page.locator("#rows .dest")).to_have_text("Bildexport.webp")
    variant.select_option("en")
    expect(page.locator("#summary")).to_contain_text("Export complete")
    with Image.open(destination / "Bildexport.webp") as exported:
        assert exported.format == "WEBP" and exported.size == (96, 64)
        assert exported.convert("RGBA").getpixel((0, 0)) == (35, 91, 178, 210)
    assert image.read_bytes() == original_image

    page.get_by_role("button", name="Open proof sheet").click()
    proof = page.get_by_role("dialog", name="Proof sheet")
    expect(proof.locator(".proof-file")).to_have_text("Bildexport.webp")
    expect(proof.get_by_role("button", name="Recheck files")).to_be_visible()
    proof.get_by_role("button", name="Close", exact=True).click()

    page.get_by_role("button", name="Check delivery").click()
    delivery = page.get_by_role("dialog", name="Delivery check and repair plan")
    expect(delivery.get_by_role("cell", name="Valid")).to_be_visible()
    expect(delivery.locator("#delivery-summary")).to_contain_text("1 entry checked · No repair required")
    delivery.get_by_role("button", name="Close", exact=True).click()

    sound = root / "Aufnahme.wav"
    pcm = recording(sound)
    page.get_by_role("tab", name="Audio").click()
    page.get_by_role("button", name="Add audio files").click()
    native_files("windows_choose_files.ps1", process.pid, sound)
    panel = page.get_by_role("tabpanel", name="Audio")
    expect(panel.get_by_role("heading", name="Audio settings")).to_be_visible()
    expect(panel.locator("#audio-format")).to_contain_text("integer samples up to 24 bits")
    flac = root / "Audio output.flac"
    panel.locator("#audio-destination").fill(str(flac))
    panel.get_by_role("button", name="Check export").click()
    panel.get_by_role("button", name="Start export").click()
    expect(panel.locator("#audio-status")).to_contain_text("1 exported", timeout=60000)
    variant.select_option("de")
    expect(panel.locator("#audio-status")).to_contain_text("1 exportiert")
    expect(panel.locator("#audio-destination")).to_have_value(str(flac))
    variant.select_option("en")
    assert decode(flac, "s24le") == pcm

    recording_path = root / "OBS-Aufnahme.mp4"
    shutil.copyfile(FIXTURE, recording_path)
    page.get_by_role("tab", name="Video").click()
    expect(page.locator("#video-empty p")).to_contain_text("H.264 recordings in MP4 or MKV format")
    page.get_by_role("button", name="Add recordings").click()
    native_files("windows_choose_files.ps1", process.pid, recording_path)
    panel = page.get_by_role("tabpanel", name="Video")
    expect(panel.locator("#video-limit-hint")).to_contain_text("entire output file")
    track = panel.locator("#video-track")
    expect(track).to_contain_text("Audio track 2 · Mikrofon · AAC")
    track.select_option("2")
    mp4 = root / "Video output.mp4"
    panel.locator("#video-destination").fill(str(mp4))
    panel.locator("#video-max-mb").fill("0.055001")
    panel.get_by_role("button", name="Check export").click()
    variant.select_option("de")
    expect(panel.get_by_role("button", name="MP4 exportieren")).to_be_enabled()
    expect(track).to_have_value("2")
    expect(panel.locator("#video-destination")).to_have_value(str(mp4))
    expect(panel.locator("#video-max-mb")).to_have_value("0.055001")
    panel.get_by_role("button", name="MP4 exportieren").click()
    variant.select_option("en")
    expect(panel.locator("#video-status")).to_contain_text("Saved to", timeout=90000)
    assert 0 < mp4.stat().st_size <= 55_001
    check_mp4(mp4, 880)

    page.set_viewport_size({"width": 760, "height": 570})
    page.get_by_role("tab", name="Images").click()
    header = page.locator(".appbar")
    assert header.evaluate("header => header.scrollWidth === header.clientWidth")
    for selector in ("#language", "#appearance", "#reset"):
        assert header.locator(selector).evaluate("element => element.getBoundingClientRect().right <= innerWidth")
    if screenshot:
        page.screenshot(path=str(screenshot))

    # Checking the delivery created a fresh preview for the already exported destination.
    expect(page.locator("#rows")).to_contain_text("Output file exists")
    variant.select_option("de")
    expect(page.locator("#rows")).to_contain_text("Ziel belegt")
    expect(page.locator("#rows .dest")).to_have_text("Bildexport.webp")
    expect(page.locator("#output")).to_have_value(str(destination))
    assert page.evaluate("window.testDocument === document")
    page.reload()
    expect(page.locator("html")).to_have_attribute("lang", "de")
    expect(page.get_by_role("combobox", name="Sprache")).to_have_value("de")
    expect(page.get_by_role("tab", name="Bilder")).to_be_visible()
