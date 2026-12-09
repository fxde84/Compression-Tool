"""Export through the Windows file picker and a multi-file drop."""

import shutil

from playwright.sync_api import expect

from audio_cli import check_audio, decode, recording
from desktop_comparison import byte_label, change_label


def exercise(page, process, root, native_files):
    root.mkdir()
    clip = root / "Aufnahme.wav"
    original_pcm = recording(clip)
    original_file = clip.read_bytes()
    page.locator("#tab-audio").click()
    page.locator("#audio-add-files").click()
    native_files("windows_choose_files.ps1", process.pid, clip)
    panel = page.locator("#panel-audio")
    profile = panel.locator("#audio-profile")
    bitrate = panel.locator("#audio-bitrate")
    action = panel.locator("#audio-action")
    rows = panel.locator("#audio-rows")
    results = panel.locator("#audio-results")
    dest = panel.locator("#audio-destination")
    expect(panel).to_be_visible()
    expect(profile).to_have_value("flac")
    expect(bitrate).to_be_hidden()
    flac = root / "Archiv.flac"
    dest.fill(str(flac))
    action.click()
    expect(action).to_have_text("Export starten")
    assert not flac.exists()
    action.click()
    expect(results).to_contain_text("Ersparnis", timeout=60000)
    assert decode(flac, "s24le") == original_pcm
    before, after = len(original_file), flac.stat().st_size
    expect(rows).to_contain_text(byte_label(before))
    expect(results).to_contain_text(byte_label(before))
    expect(results).to_contain_text(byte_label(after))
    expect(results).to_contain_text(change_label(before, after))
    expect(rows).not_to_contain_text(change_label(before, after))
    page.locator("#reset").click()

    second = root / "Musik.wav"
    shutil.copyfile(clip, second)
    native_files("windows_drop.ps1", process.pid, clip, second)
    expect(rows.locator("li")).to_have_count(2)
    profile.select_option("mp3")
    expect(bitrate).to_have_value("128")
    bitrate.select_option("96")
    output = root / "Lieferung"
    output.mkdir()
    occupied = output / "Musik.mp3"
    occupied.write_bytes(b"keep")
    dest.fill(str(output))
    action.click()
    expect(results.locator("li").filter(has_text=second.name)).to_contain_text("existiert bereits")
    expect(action).to_have_text("Export starten")
    bitrate.select_option("64")
    expect(action).to_have_text("Export prüfen")
    assert not (output / "Aufnahme.mp3").exists()
    action.click()
    expect(action).to_have_text("Export starten")
    action.click()
    expect(results.locator("li").filter(has_text=clip.name)).to_contain_text("Ersparnis", timeout=60000)
    check_audio(output / "Aufnahme.mp3", "mp3")
    assert occupied.read_bytes() == b"keep"
    assert clip.read_bytes() == second.read_bytes() == original_file
    page.locator("#reset").click()

    subfolder = root / "Anderes Album"
    subfolder.mkdir()
    duplicate = subfolder / clip.name
    duplicate.write_bytes(original_file)
    broken = root / "Defekt.wav"
    broken.write_bytes(b"incomplete")
    native_files("windows_drop.ps1", process.pid, clip, duplicate, broken, second)
    new_output = root / "Teilerfolg"
    dest.fill(str(new_output))
    action.click()
    expect(results.locator("li").filter(has_text="denselben Zielnamen")).to_have_count(2)
    expect(action).to_have_text("Export starten")
    action.click()
    expect(panel.locator("#audio-status")).to_contain_text("1 exportiert", timeout=60000)
    expect(panel.locator("#audio-status")).to_contain_text("3 fehlgeschlagen")
    assert [file.name for file in new_output.iterdir()] == ["Musik.flac"]
    assert decode(new_output / "Musik.flac", "s24le") == original_pcm
    page.locator("#reset").click()
