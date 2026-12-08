"""Keep three real export jobs usable after switching between their Windows tabs."""
import shutil
from pathlib import Path

from PIL import Image
from playwright.sync_api import expect

from audio_cli import check_audio, recording
from video_cli import FIXTURE, check_webm


def exercise(page, process, root, native_files, check_columns):
    root.mkdir()
    panels = {kind: page.locator("#panel-" + kind) for kind in ("images", "video", "audio")}

    def switch(kind):
        tab = page.locator("#tab-" + kind)
        tab.click()
        expect(tab).to_have_attribute("aria-selected", "true")
        for name, panel in panels.items():
            if name == kind:
                expect(panel).to_be_visible()
            else:
                expect(panel).to_be_hidden()

    def drop(*paths):
        native_files("windows_drop.ps1", process.pid, *paths)

    photo = root / "Start.png"
    Image.new("RGB", (37, 29), "#604080").save(photo)
    first, second = [root / (name + ".mp4") for name in ("Kommentar", "Spiel")]
    for clip in (first, second):
        shutil.copyfile(FIXTURE, clip)
    audio = root / "Begrüßung.wav"
    recording(audio)
    extra_audio = root / "Abspann.wav"
    shutil.copyfile(audio, extra_audio)

    image_out, video_out = root / "Bildausgabe", root / "Videoausgabe"
    video_out.mkdir()
    audio_dir = root / "Audioausgabe"
    audio_dir.mkdir()
    audio_out = audio_dir / "Begrüßung.mp3"
    switch("images")
    drop(photo)
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")
    page.locator("#recipe").select_option("webp")
    page.locator("#output").fill(str(image_out))
    page.locator("#preview").click()
    expect(page.locator("#rows .dest")).to_have_text("Start.webp")
    expect(page.locator("#run")).to_be_enabled()
    check_columns(panels["images"], sources=["#source-rows"], settings=["#recipe", "#output"],
                  results=["#rows .dest", "#run"])

    # Start with one recording and add a second after visiting another tab.
    switch("video")
    drop(first)
    expect(page.locator("#video-name")).to_contain_text(first.name)
    page.locator("#video-profile").select_option("webm")
    page.locator("#video-track").select_option("2")
    page.locator("#video-max-mb").fill("0,055001")
    page.locator("#video-destination").fill(str(video_out / "Kommentar.webm"))
    check_columns(panels["video"], sources=["#video-name", "#video-info"],
                  settings=["#video-profile", "#video-track", "#video-max-mb", "#video-destination"],
                  results=["#video-status", "#video-action", "#video-sizes"])

    switch("audio")
    drop(audio, extra_audio)
    expect(page.locator("#audio-rows")).to_contain_text(audio.name)
    audio_extra_row = page.locator("#audio-rows li").filter(has_text=extra_audio.name)
    audio_extra_row.get_by_role("checkbox").uncheck()
    page.locator("#audio-profile").select_option("mp3")
    page.locator("#audio-bitrate").select_option("96")
    page.locator("#audio-destination").fill(str(audio_dir))
    audio_action = page.locator("#audio-action")
    audio_action.click()
    expect(audio_action).to_have_text("Export starten")
    check_columns(panels["audio"], sources=["#audio-rows"], settings=["#audio-profile", "#audio-bitrate", "#audio-destination"],
                  results=["#audio-results", "#audio-status", "#audio-action"])
    ready_audio = page.locator("#audio-results li").filter(has_text=audio.name)
    expect(ready_audio).to_contain_text(audio_out.name)
    expect(ready_audio).to_contain_text("Bereit zum Export")
    expect(page.locator("#audio-rows")).not_to_contain_text(audio_out.name)

    switch("video")
    expect(page.locator("#video-profile")).to_have_value("webm")
    expect(page.locator("#video-track")).to_have_value("2")
    expect(page.locator("#video-max-mb")).to_have_value("0,055001")
    expect(page.locator("#video-destination")).to_have_value(str(video_out / "Kommentar.webm"))
    drop(second)
    rows = page.locator("#video-batch-rows > li")
    expect(rows).to_have_count(2)
    expect(page.locator("#video-batch-profile")).to_have_value("webm")
    assert Path(page.locator("#video-batch-output").input_value()).samefile(video_out)
    edit = page.locator("#video-batch-edit-row")
    track = page.locator("#video-batch-editor .batch-track")
    limit = page.locator("#video-batch-editor .batch-limit")
    edit.select_option(label=first.name)
    expect(track).to_have_value("2")
    expect(limit).to_have_value("0,055001")
    edit.select_option(label=second.name)
    track.select_option("1")
    limit.fill("0,065001")
    video_action = page.locator("#video-batch-action")
    video_action.click()
    expect(video_action).to_have_text("WebM exportieren", timeout=30000)
    check_columns(panels["video"], sources=["#video-batch-rows"],
                  settings=["#video-batch-profile", "#video-batch-edit-row", "#video-batch-editor .batch-track",
                            "#video-batch-editor .batch-limit", "#video-batch-output"],
                  results=["#video-batch-results", "#video-batch-action", "#video-batch-status"])
    video_results = page.locator("#video-batch-results > li")
    for clip in (first, second):
        destination = clip.stem + "-web.webm"
        expect(video_results.filter(has_text=clip.name).locator(".batch-destination")).to_contain_text(destination)
        expect(rows.filter(has_text=clip.name)).not_to_contain_text(destination)
    assert not list(video_out.iterdir())

    switch("images")
    expect(page.locator("#recipe")).to_have_value("webp")
    expect(page.locator("#output")).to_have_value(str(image_out))
    expect(page.locator("#source-rows")).to_contain_text(photo.name)
    expect(page.locator("#run")).to_be_enabled()
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    with Image.open(image_out / "Start.webp") as exported:
        assert exported.format == "WEBP" and exported.size == (37, 29)

    switch("audio")
    expect(page.locator("#audio-profile")).to_have_value("mp3")
    expect(page.locator("#audio-bitrate")).to_have_value("96")
    expect(audio_extra_row.get_by_role("checkbox")).not_to_be_checked()
    expect(page.locator("#audio-destination")).to_have_value(str(audio_dir))
    expect(audio_action).to_have_text("Export starten")
    audio_action.click()
    expect(page.locator("#audio-status")).to_contain_text("1 exportiert", timeout=60000)
    check_audio(audio_out, "mp3")
    assert list(audio_dir.iterdir()) == [audio_out]
    page.locator("#reset").click()
    expect(page.locator("#audio-rows li")).to_have_count(0)

    switch("video")
    expect(edit.locator("option:checked")).to_have_text(second.name)
    expect(track).to_have_value("1")
    expect(limit).to_have_value("0,065001")
    expect(video_action).to_have_text("WebM exportieren")
    video_action.click()
    for path, tone, cap in ((first, 880, 55001), (second, 440, 65001)):
        row = video_results.filter(has_text=path.name)
        expect(row.locator(".batch-result")).to_contain_text("Gespeichert", timeout=90000)
        result = video_out / (path.stem + "-web.webm")
        assert 0 < result.stat().st_size <= cap
        check_webm(result, tone)
    page.locator("#reset").click()

    switch("images")
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen")
    expect(page.locator("#source-rows")).to_contain_text(photo.name)
    page.locator("#reset").click()
    print("Bilder, Video und Audio behalten Quellen, Einstellungen, Ziel und geprüften Export. "
          "Bild, beide Tonspuren mit eigenen Uploadlimits und Audio-Ausgabe geprüft.", flush=True)
