"""Exercise the OBS batch through native Windows multi-select and file drop."""
import ctypes
from concurrent.futures import ThreadPoolExecutor
import hashlib
import shutil
import subprocess

from playwright.sync_api import expect

from desktop_comparison import byte_label, change_label
from desktop_completion import native_window
from video_cli import FIXTURE, check_mp4, check_webm


def exercise(page, app, root, native_files, screenshot):
    root.mkdir()
    game, mic, tiny, busy = [root / (name + ".mp4") for name in ("Spielton", "Kommentar", "Zu klein", "Belegt")]
    for clip in (game, mic, tiny, busy):
        shutil.copyfile(FIXTURE, clip)
    silent = root / "Stumm.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-i", game, "-map", "0:v:0", "-c", "copy", silent], check=True)
    broken = root / "Defekt.mkv"
    broken.write_bytes(b"unfinished container")
    clips = (game, tiny, broken, silent, mic, busy)
    originals = {clip: hashlib.sha256(clip.read_bytes()).digest() for clip in clips}
    action = page.locator("#video-batch-action")
    reset = page.locator("#reset")
    rows = page.locator("#video-batch-rows > li")

    def result_row(clip):
        return page.locator("#video-batch-results > li").filter(has_text=clip.name)

    def field(clip, selector):
        page.locator("#video-batch-edit-row").select_option(label=clip.name)
        return page.locator("#video-batch-editor").locator(selector)

    page.locator("#tab-images").click()
    native_files("windows_drop.ps1", app.pid, game, FIXTURE.with_name("avif-astronaut.png"))
    expect(page.locator("#notice")).to_contain_text("ausschließlich MP4- oder MKV-Aufnahmen")
    expect(page.locator("#video-batch")).to_be_hidden()
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")

    for fmt, name, verify in (("mp4", "MP4", check_mp4), ("webm", "WebM", check_webm)):
        page.locator("#tab-video").click()
        if fmt == "mp4":
            page.locator("#video-add-files").click()
            native_files("windows_choose_files.ps1", app.pid, *clips)
        else:
            native_files("windows_drop.ps1", app.pid, *clips)
        expect(rows).to_have_count(len(clips))
        expect(reset).to_be_enabled(timeout=30000)
        output = root / name
        output.mkdir()
        occupied = output / ("Belegt-web." + fmt)
        occupied.write_bytes(b"existing destination")
        page.locator("#video-batch-profile").select_option(fmt)
        page.locator("#video-batch-output").fill(str(output))
        expect(field(game, ".batch-track")).to_have_value("")
        expect(field(silent, ".batch-track")).to_be_disabled()
        expect(action).to_be_disabled()
        limit_field = page.locator("#video-batch-limit")
        if not limit_field.is_visible():
            page.locator("#video-batch details.common-limit summary").click()
        limit_field.fill("0,065001")
        page.locator("#video-batch-apply-limit").click()
        for source, track in ((game, "1"), (mic, "2"), (tiny, "1"), (busy, "1")):
            field(source, ".batch-track").select_option(track)
        mic_limit = field(mic, ".batch-limit")
        expect(mic_limit).to_have_value("0,065001")
        mic_limit.fill("0")
        expect(action).to_be_disabled()
        mic_limit.fill("0,055000")
        field(tiny, ".batch-limit").fill("0,000001")
        action.click()
        expect(action).to_have_text(name + " exportieren", timeout=30000)
        expect(result_row(busy)).to_contain_text("Belegt-web." + fmt)
        assert list(output.iterdir()) == [occupied]
        field(mic, ".batch-limit").fill("0,055001")
        expect(action).to_have_text("Stapel prüfen")
        action.click()
        expect(action).to_have_text(name + " exportieren", timeout=30000)
        action.click()
        expect(reset).to_be_enabled(timeout=120000)
        targets = {occupied}
        for source, tone, cap in ((game, 440, 65001), (mic, 880, 55001), (silent, None, 65001)):
            target = output / (source.stem + "-web." + fmt)
            verify(target, tone)
            actual = target.stat().st_size
            assert 0 < actual <= cap
            expect(result_row(source)).to_contain_text(byte_label(actual))
            expect(result_row(source)).to_contain_text(change_label(source.stat().st_size, actual))
            targets.add(target)
            print(f"Windows-Stapel {fmt}: {source.name}, {tone} Hz, {actual}/{cap} Byte.", flush=True)
        expect(result_row(tiny).locator(".batch-result")).to_contain_text("1 Byte")
        assert occupied.read_bytes() == b"existing destination"
        assert set(output.iterdir()) == targets
        if screenshot:
            page.locator("#panel-video").screenshot(path=str(screenshot.with_stem(screenshot.stem + "-stapel-" + fmt)))
        reset.click()
        page.locator("#tab-images").click()
        expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")

    # Cancel only after a finished file, while further actual encodes are queued.
    page.locator("#tab-video").click()
    ordered = []
    for index in range(7):
        source = root / f"Teil-{index}.mp4"
        shutil.copyfile(game, source)
        ordered.append(source)
    native_files("windows_drop.ps1", app.pid, *ordered)
    expect(reset).to_be_enabled(timeout=30000)
    cancelled = root / "Abbruch"
    cancelled.mkdir()
    page.locator("#video-batch-output").fill(str(cancelled))
    for source in ordered:
        field(source, ".batch-track").select_option("2")
    action.click()
    expect(action).to_have_text("MP4 exportieren", timeout=30000)
    action.click()
    expect(result_row(ordered[0]).locator(".batch-result")).to_contain_text("Gespeichert", timeout=90000)
    page.locator("#video-batch-cancel").click()
    expect(reset).to_be_enabled(timeout=60000)
    written = list(cancelled.glob("*.mp4"))
    assert 0 < len(written) < len(ordered) and set(cancelled.iterdir()) == set(written)
    for result in written:
        check_mp4(result, 880)
    reset.click()
    # A native close request must cancel the whole initial inspection. The first
    # source has been inspected when the second source starts; it stays usable.
    window = native_window(app)
    with ThreadPoolExecutor(max_workers=1) as pool:
        drop = pool.submit(native_files, "windows_drop.ps1", app.pid, *ordered)
        page.wait_for_function("""() => {
            const status = document.getElementById('video-batch-status');
            return document.getElementById('video-batch').getClientRects().length > 0 && /Aufnahme [2-7] von 7/.test(status.textContent);
        }""", timeout=35000)
        assert ctypes.windll.user32.PostMessageW(window, 0x0010, 0, 0)  # WM_CLOSE
        drop.result(timeout=35)
    expect(reset).to_be_enabled(timeout=30000)
    expect(page.locator("#video-batch-status")).to_contain_text("abgebrochen")
    ready = rows.filter(has=page.locator(".batch-include:checked"))
    stop_count = len(ordered) - ready.count()
    assert 0 < stop_count < len(ordered)
    recovered = root / "Nach abgebrochener Prüfung"
    recovered.mkdir()
    page.locator("#video-batch-output").fill(str(recovered))
    for source in ordered:
        if rows.filter(has_text=source.name).locator(".batch-include").is_checked():
            field(source, ".batch-track").select_option("1")
    action.click()
    expect(action).to_have_text("MP4 exportieren", timeout=30000)
    action.click()
    expect(reset).to_be_enabled(timeout=90000)
    expect(page.locator("#video-batch-status")).to_contain_text(f"{stop_count} abgebrochen")
    finished_after_close = list(recovered.glob("*.mp4"))
    assert len(finished_after_close) == len(ordered) - stop_count
    for target in finished_after_close:
        check_mp4(target, 440)
    reset.click()
    assert all(hashlib.sha256(clip.read_bytes()).digest() == original for clip, original in originals.items())
    print(f"Windows-Stapel: Abbruch nach {len(written)}/{len(ordered)} Ausgaben; Originale und vorhandene Ziele geprüft.")
