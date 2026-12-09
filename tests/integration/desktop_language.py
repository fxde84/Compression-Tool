"""Verify the stored desktop language and export workflows in the Windows WebView."""

import shutil

from PIL import Image
from playwright.sync_api import expect

from audio_cli import decode, recording
from video_cli import FIXTURE, check_mp4


def exercise(page, process, root, native_files, screenshot=None):
    root.mkdir()
    sources = root / "Bilder"
    sources.mkdir()
    image = sources / "Bildexport.png"
    Image.new("RGBA", (96, 64), (35, 91, 178, 210)).save(image)
    original_image = image.read_bytes()

    variant = page.locator("#language")
    expect(variant).to_have_value("de")
    expect(page.locator("html")).to_have_attribute("lang", "de")
    expect(page.get_by_role("tab", name="Bilder")).to_be_visible()
    page.locator("#source").fill(str(sources))
    expect(page.locator("#source-rows")).to_contain_text(image.name)
    variant.select_option("en")
    expect(page.locator("#language-status")).to_contain_text("beim nächsten App-Start")
    expect(page.locator("#source-rows")).to_contain_text(image.name)

    page.reload()
    expect(page.locator("html")).to_have_attribute("lang", "en")
    expect(page.get_by_role("combobox", name="Language")).to_have_value("en")
    expect(page.get_by_role("tab", name="Images")).to_be_visible()
    expect(page.locator("#language-status")).to_be_hidden()
    page.get_by_role("button", name="About: Recipe selection").click()
    expect(page.locator(".help-popover:popover-open")).to_contain_text("Choose a preset")
    page.keyboard.press("Escape")

    page.locator("#recipe").select_option("editor")
    editor = page.locator("#recipe-editor")
    expect(editor.get_by_role("heading", name="Output variants")).to_be_visible()
    editor.get_by_role("button", name="New", exact=True).click()
    expect(editor.get_by_role("combobox", name="Output format")).to_be_visible()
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
    page.locator("#rows .trial-open").click()
    expect(page.get_by_role("dialog", name="Image preview")).to_be_visible()
    expect(page.locator("#compare-before-name")).to_have_text(image.name)
    expect(page.locator("#compare-after-bytes")).to_contain_text("bytes")
    page.get_by_role("button", name="Close", exact=True).click()
    page.locator("#delivery-options summary").click()
    page.get_by_role("checkbox", name="Save a verification manifest during export").check()
    page.get_by_role("button", name="Start export", exact=True).click()
    expect(page.locator("#summary")).to_contain_text("Export complete", timeout=30000)
    expect(page.locator("#total-change")).to_contain_text("saved")
    expect(page.locator("#delivery-saved")).to_contain_text("Verification manifest saved")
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
    flac = root / "Audio output.flac"
    panel.locator("#audio-destination").fill(str(flac))
    panel.get_by_role("button", name="Check export").click()
    panel.get_by_role("button", name="Start export").click()
    expect(panel.locator("#audio-status")).to_contain_text("1 exported", timeout=60000)
    assert decode(flac, "s24le") == pcm

    recording_path = root / "OBS-Aufnahme.mp4"
    shutil.copyfile(FIXTURE, recording_path)
    page.get_by_role("tab", name="Video").click()
    page.get_by_role("button", name="Add recordings").click()
    native_files("windows_choose_files.ps1", process.pid, recording_path)
    panel = page.get_by_role("tabpanel", name="Video")
    track = panel.locator("#video-track")
    expect(track).to_contain_text("Audio track 2 · Mikrofon · AAC")
    track.select_option("2")
    mp4 = root / "Video output.mp4"
    panel.locator("#video-destination").fill(str(mp4))
    panel.locator("#video-max-mb").fill("0.055001")
    panel.get_by_role("button", name="Check export").click()
    panel.get_by_role("button", name="Export MP4").click()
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

    variant.select_option("de")
    expect(page.locator("#language-status")).to_contain_text("next time you open the app")
    page.reload()
    expect(page.locator("html")).to_have_attribute("lang", "de")
    expect(page.get_by_role("combobox", name="Sprache")).to_have_value("de")
    expect(page.get_by_role("tab", name="Bilder")).to_be_visible()
