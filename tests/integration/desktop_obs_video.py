"""Use the Windows dialogs and drag-and-drop to export a finalized OBS recording."""

import hashlib
import re
import shutil
import subprocess

from playwright.sync_api import expect

from desktop_comparison import byte_label, change_label
from video_cli import FIXTURE, check_mp4, check_webm


def check_upload_limit(page, root, clip, original_sizes, screenshot):
    limit = page.locator("#video-max-mb")
    profile = page.locator("#video-profile")
    track = page.locator("#video-track")
    destination = page.locator("#video-destination")
    action = page.locator("#video-action")
    status = page.locator("#video-status")
    sizes = page.locator("#video-sizes")
    expect(limit).to_have_value("")
    for invalid in ("0", "-1", "1.2,3", "0,0000001", "1e2", "9007199254.740992"):
        limit.fill(invalid)
        expect(limit).to_have_attribute("aria-invalid", "true")
        expect(action).to_be_disabled()
        expect(status).to_contain_text("Uploadlimit")
    limit.fill("0,055001")
    cap = 55_001
    for fmt, name, verify in (("mp4", "MP4", check_mp4), ("webm", "WebM", check_webm)):
        previous = limit.input_value()
        profile.select_option(fmt)
        expect(limit).to_have_value(previous)
        expect(track).to_have_value("2")
        out = root / ("Upload." + fmt)
        destination.fill(str(out))
        limit.fill("0.055" if fmt == "webm" else "0,055")
        action.click()
        expect(action).to_have_text(name + " exportieren")
        expect(status).to_contain_text(byte_label(55_000))
        limit.fill("0.055001" if fmt == "webm" else "0,055001")
        expect(action).to_have_text("Export prüfen")
        action.click()
        expect(status).to_contain_text(byte_label(cap))
        expect(status).to_contain_text("Mikrofon")
        action.click()
        expect(sizes).to_be_visible(timeout=90000)
        verify(out, 880)
        actual = out.stat().st_size
        assert 0 < actual <= cap < original_sizes[fmt], (fmt, actual, cap, original_sizes[fmt])
        expect(page.locator("#video-after")).to_have_text(byte_label(actual))
        expect(page.locator("#video-difference")).to_have_text(change_label(clip.stat().st_size, actual))
        if screenshot:
            page.locator("#tab-video").focus()
            page.locator("#video-export").screenshot(path=str(screenshot.with_stem(screenshot.stem + "-limit-" + fmt)))

        blocked = root / ("Zu klein." + fmt)
        destination.fill(str(blocked))
        limit.fill("0,000001")
        action.click()
        expect(status).to_contain_text("Uploadlimit 1 Byte")
        files_before = set(root.iterdir())
        action.click()
        expect(status).to_contain_text("Uploadlimit von 1 Byte verfehlt", timeout=90000)
        expect(sizes).to_be_hidden()
        assert not blocked.exists() and set(root.iterdir()) == files_before
        smallest = re.search(r"kleinste getestete Datei hatte ([\d.]+) Byte", status.inner_text())
        assert smallest and int(smallest[1].replace(".", "")) > 1, status.inner_text()
        print(f"Windows: {name} mit Mikrofonspur und Uploadlimit {cap} Byte ergibt {actual} Byte. "
              f"{status.inner_text()}", flush=True)


def exercise(page, app, root, native_files, screenshot):
    root.mkdir()
    clip = root / "OBS Zweispur.mp4"
    shutil.copyfile(FIXTURE, clip)
    original = hashlib.sha256(clip.read_bytes()).digest()
    image = FIXTURE.with_name("avif-astronaut.png")
    native_files("windows_drop.ps1", app.pid, image)
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")

    page.locator("#tab-video").click()
    page.locator("#video-add-files").click()
    native_files("windows_choose_files.ps1", app.pid, clip)
    panel = page.locator("#video-export")
    profile = page.locator("#video-profile")
    track = page.locator("#video-track")
    destination = page.locator("#video-destination")
    action = page.locator("#video-action")
    status = page.locator("#video-status")
    expect(panel).to_be_visible()
    expect(profile).to_have_value("mp4")
    expect(page.locator("#video-info")).to_contain_text("160 × 90 px")
    expect(page.locator("#video-info")).to_contain_text("15 fps")
    expect(track).to_have_value("")
    expect(action).to_be_disabled()
    expect(track.locator("option")).to_have_text([
        "Tonspur wählen …", "Tonspur 1 · Spiel · AAC", "Tonspur 2 · Mikrofon · AAC",
    ])
    track.select_option("2")
    expect(page.locator("#video-omitted")).to_contain_text("Spiel")
    occupied = root / "Belegt.mp4"
    occupied.write_bytes(b"behalten")
    destination.fill(str(occupied))
    action.click()
    expect(status).to_contain_text("existiert bereits")
    assert occupied.read_bytes() == b"behalten"

    output = root / "Ausgabe mit Mikrofon.mp4"
    destination.fill(str(output))
    action.click()
    expect(action).to_have_text("MP4 exportieren")
    expect(status).to_contain_text("Mikrofon")
    assert not output.exists()

    webm = output.with_suffix(".webm")
    profile.select_option("webm")
    expect(destination).to_have_value(str(webm))
    expect(track).to_have_value("2")
    expect(page.locator("#video-format")).to_contain_text("VP9 und Opus")
    expect(action).to_have_text("Export prüfen")
    destination.fill(str(output))
    expect(action).to_be_disabled()
    expect(status).to_contain_text(".webm")
    destination.fill(str(webm))
    expect(action).to_be_enabled()
    profile.select_option("mp4")
    expect(destination).to_have_value(str(output))
    expect(track).to_have_value("2")
    action.click()
    expect(action).to_have_text("MP4 exportieren")
    action.click()
    expect(page.locator("#video-sizes")).to_be_visible(timeout=60000)
    check_mp4(output, 880)
    before, after = clip.stat().st_size, output.stat().st_size
    expect(page.locator("#video-before")).to_have_text(byte_label(before))
    expect(page.locator("#video-after")).to_have_text(byte_label(after))
    expect(page.locator("#video-difference")).to_have_text(change_label(before, after))
    assert hashlib.sha256(clip.read_bytes()).digest() == original
    if screenshot:
        page.locator("#tab-video").focus()
        panel.screenshot(path=str(screenshot))

    profile.select_option("webm")
    expect(page.locator("#video-sizes")).to_be_hidden()
    expect(destination).to_have_value(str(webm))
    expect(track).to_have_value("2")
    action.click()
    expect(action).to_have_text("WebM exportieren")
    expect(status).to_contain_text("Mikrofon")
    assert not webm.exists()
    action.click()
    expect(page.locator("#video-sizes")).to_be_visible(timeout=60000)
    check_webm(webm, 880)
    webm_bytes = webm.stat().st_size
    expect(page.locator("#video-output-label")).to_have_text("WebM-Export")
    expect(page.locator("#video-before")).to_have_text(byte_label(before))
    expect(page.locator("#video-after")).to_have_text(byte_label(webm_bytes))
    expect(page.locator("#video-difference")).to_have_text(change_label(before, webm_bytes))
    assert hashlib.sha256(clip.read_bytes()).digest() == original
    if screenshot:
        page.locator("#tab-video").focus()
        panel.screenshot(path=str(screenshot.with_stem(screenshot.stem + "-webm")))
    check_upload_limit(page, root, clip, {"mp4": after, "webm": webm_bytes}, screenshot)
    assert hashlib.sha256(clip.read_bytes()).digest() == original
    page.locator("#reset").click()
    page.locator("#tab-images").click()
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")
    page.locator("#tab-video").click()

    silent = root / "Stumme Aufnahme.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-i", clip, "-map", "0:v:0",
                    "-c", "copy", silent], check=True)
    native_files("windows_drop.ps1", app.pid, silent)
    expect(track).to_be_disabled()
    expect(page.locator("#video-max-mb")).to_have_value("")
    expect(track.locator("option")).to_have_text(["Ohne Ton"])
    silent_out = root / "Stumme Aufnahme-web.mp4"
    expect(destination).to_have_value(str(silent_out))
    action.click()
    expect(action).to_have_text("MP4 exportieren")
    action.click()
    expect(page.locator("#video-sizes")).to_be_visible(timeout=60000)
    check_mp4(silent_out, None)
    profile.select_option("webm")
    expect(track).to_be_disabled()
    expect(page.locator("#video-format")).to_have_text("Verlustbehafteter Export mit VP9 in Originalauflösung.")
    expect(destination).to_have_value(str(silent_out.with_suffix(".webm")))
    action.click()
    expect(action).to_have_text("WebM exportieren")
    action.click()
    expect(page.locator("#video-sizes")).to_be_visible(timeout=60000)
    check_webm(silent_out.with_suffix(".webm"), None)
    page.locator("#reset").click()

    compact = root / "Kompakte Aufnahme.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-i", clip, "-map", "0:v:0",
                    "-map", "0:a:0", "-c:v", "copy", "-c:a", "aac", "-ac", "1",
                    "-b:a", "16k", compact], check=True)
    native_files("windows_drop.ps1", app.pid, compact)
    expect(track).to_have_value("1")
    action.click()
    expect(action).to_have_text("MP4 exportieren")
    action.click()
    expect(page.locator("#video-sizes")).to_be_visible(timeout=60000)
    compact_output = root / "Kompakte Aufnahme-web.mp4"
    compact_size, exported_size = compact.stat().st_size, compact_output.stat().st_size
    expect(page.locator("#video-difference")).to_have_text(change_label(compact_size, exported_size))
    page.locator("#reset").click()
    page.locator("#tab-images").click()
    print(f"Windows: Hybrid-MP4 mit Tonspur 2 (880 Hz), {before} → {after} Byte als MP4 "
          f"und {webm_bytes} Byte als WebM; "
          f"einzelne Tonspur {compact_size} → {exported_size} Byte, stummes MKV per "
          "Drag-and-drop, Zielkonflikt und Erhalt des Bildauftrags geprüft.")
