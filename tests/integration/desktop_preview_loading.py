"""Inspect transient preview states in the Windows WebView with real native responses."""
from contextlib import contextmanager
import shutil

from PIL import Image
from playwright.sync_api import expect


@contextmanager
def pending_reply(page, command, button):
    # Hold delivery of the native response so even a tiny fixture exercises the
    # busy state for more than a paint. The command still runs in the real app.
    page.evaluate("""command => {
        const original = window.fetch;
        let release;
        const gate = new Promise(resolve => { release = resolve; });
        window.previewReplyReceived = false;
        window.fetch = async (...args) => {
            const response = await original.apply(window, args);
            if (new URL(args[0], location.href).pathname === '/' + command) {
                window.previewReplyReceived = true;
                await gate;
            }
            return response;
        };
        window.finishPreviewTest = () => {
            window.fetch = original;
            release();
            delete window.finishPreviewTest;
            delete window.previewReplyReceived;
        };
    }""", command)
    try:
        button.click()
        page.wait_for_function("() => window.previewReplyReceived")
        yield
    finally:
        page.evaluate("() => window.finishPreviewTest()")


def check_spinner(indicator):
    expect(indicator).to_be_in_viewport()
    expect(indicator).to_be_visible()
    assert indicator.inner_text().strip()
    assert indicator.evaluate("""async el => {
        const style = () => getComputedStyle(el, '::before');
        if (style().animationName === 'none' || !(parseFloat(style().width) > 0)) return false;
        const before = style().transform;
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        return style().transform !== before;
    }""")


def check_media_plan(page, command, prefix, ready_label):
    action = page.locator(f"#{prefix}-action")
    with pending_reply(page, command, action):
        check_spinner(page.locator(f"#{prefix}-status"))
    expect(action).to_have_text(ready_label)
    expect(page.locator(f"#{prefix}-status.preview-loading")).to_have_count(0)


def exercise(page, root, screenshot=None, drop_files=None):
    root.mkdir()
    Image.new("RGB", (192, 108), "teal").save(root / "Stream.png")
    page.locator("#source").fill(str(root))
    expect(page.locator("#source-rows tr")).to_have_count(1)
    page.locator("#recipe").select_option("webp")
    preview = page.locator("#preview")
    loading = page.locator('#panel-images [data-column="results"] #preview-loading')
    run = page.locator("#run")
    page.emulate_media(reduced_motion="no-preference")
    try:
        with pending_reply(page, "preview", preview):
            check_spinner(loading)
            expect(loading).to_have_attribute("role", "status")
            expect(run).to_be_disabled()
            expect(page.locator("#empty")).to_be_hidden()
            if screenshot:
                page.screenshot(path=str(screenshot))
            page.emulate_media(reduced_motion="reduce")
            expect(loading).to_be_visible()
            assert loading.evaluate("el => getComputedStyle(el,'::before').animationName") == "none"
            page.emulate_media(reduced_motion="no-preference")
        expect(run).to_be_enabled()
        expect(loading).to_be_hidden()
        expect(page.locator("#rows .dest")).to_have_text("Stream.webp")

        with pending_reply(page, "estimate_size", page.locator("#estimate")):
            check_spinner(page.locator("#estimate-result"))
        expect(page.locator("#estimate-result")).to_contain_text("Gemessen")
        expect(page.locator("#estimate-result.preview-loading")).to_have_count(0)

        trial = page.locator(".trial-open")
        dialog_status = page.locator("#compare-status")
        with pending_reply(page, "preview_variant", trial):
            check_spinner(dialog_status)
            page.locator("#compare-close").click()
        with pending_reply(page, "preview_variant", trial):
            check_spinner(dialog_status)
        expect(dialog_status).to_have_attribute("data-state", "ready")
        expect(page.locator("#compare-status.preview-loading")).to_have_count(0)
        expect(page.locator("#compare-images")).to_be_visible()
        page.locator("#compare-close").click()

        # The app rereads a linked recipe when previewing. Exercise its actual
        # cancellation path and a disk-read error after the initial valid load.
        recipe = root / "Rezept.json"
        recipe.write_text('{"schema_version":1,"outputs":[{"format":"webp"}]}', encoding="utf-8")
        page.locator("#recipe").select_option("custom")
        page.locator("#file").fill(str(recipe))
        expect(preview).to_be_enabled()
        with pending_reply(page, "read_editor_recipe", preview):
            check_spinner(loading)
            page.locator("#cancel").click()
            expect(page.locator("#summary")).to_contain_text("abgebrochen")
            expect(loading).to_be_hidden()
        recipe.write_text("{", encoding="utf-8")
        with pending_reply(page, "read_editor_recipe", preview):
            check_spinner(loading)
        expect(page.locator("#notice")).to_be_visible()
        expect(loading).to_be_hidden()
        expect(run).to_be_disabled()

        if drop_files:
            from audio_cli import recording
            from video_cli import FIXTURE

            clips = [root / "Spiel.mp4", root / "Kommentar.mp4"]
            for clip in clips:
                shutil.copyfile(FIXTURE, clip)
            page.locator("#tab-video").click()
            drop_files(clips[0])
            page.locator("#video-track").select_option("1")
            check_media_plan(page, "plan_video", "video", "MP4 exportieren")
            page.locator("#reset").click()

            drop_files(*clips)
            expect(page.locator("#video-batch-rows li")).to_have_count(2)
            for index, clip in enumerate(clips, 1):
                page.locator("#video-batch-edit-row").select_option(label=clip.name)
                page.locator("#video-batch-editor .batch-track").select_option(str(index))
            check_media_plan(page, "plan_video_batch", "video-batch", "MP4 exportieren")

            audio = root / "Kommentar.wav"
            recording(audio)
            page.locator("#tab-audio").click()
            drop_files(audio)
            page.locator("#audio-profile").select_option("mp3")
            check_media_plan(page, "plan_audio", "audio", "Export starten")
    finally:
        page.emulate_media(reduced_motion="null")
        page.reload()
