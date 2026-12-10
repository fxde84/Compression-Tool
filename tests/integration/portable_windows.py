"""Exercise the unpacked Windows ZIP without a system FFmpeg installation."""
import ctypes
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from unittest.mock import patch
from zipfile import ZipFile

from PIL import Image
from playwright.sync_api import expect, sync_playwright

from audio_cli import recording
from desktop_completion import native_window
from desktop_windows import connect_url, native_files, wait_for_app_page
from video_cli import FIXTURE, check_mp4, check_webm


def native_message(executable, cwd, env, expected, button):
    # Read the actual native error dialog, scoped to this disposable process.
    api = ctypes.windll.user32
    with subprocess.Popen([executable], cwd=cwd, env=env) as process:
        try:
            dialog = native_window_when_ready(process)
            text = ctypes.create_unicode_buffer(2048)
            control = api.FindWindowExW(dialog, None, "Static", None)
            while control:
                api.SendMessageW(ctypes.c_void_p(control), 0x000D, len(text), ctypes.byref(text))  # WM_GETTEXT
                if expected in text.value:
                    break
                control = api.FindWindowExW(dialog, ctypes.c_void_p(control), "Static", None)
            assert control, expected
            if button == 1:  # MB_OK accepts the normal window-close command.
                assert api.PostMessageW(dialog, 0x0010, 0, 0)
            else:
                control = api.GetDlgItem(dialog, button)
                assert control and api.PostMessageW(ctypes.c_void_p(control), 0x00F5, 0, 0)  # BM_CLICK
            assert process.wait(timeout=10) != 0
        finally:
            if process.poll() is None:
                process.kill()


def native_window_when_ready(process):
    deadline = time.monotonic() + 15
    while process.poll() is None and time.monotonic() < deadline:
        try:
            return native_window(process)
        except AssertionError:
            time.sleep(.1)
    raise AssertionError(f"Native Startmeldung fehlt, Exitcode {process.poll()}")


def export_samples(page, pid, cwd, tools):
    page.locator("#language").select_option("de")
    expect(page.locator("html")).to_have_attribute("lang", "de")
    album = cwd / "Bildquellen"
    album.mkdir()
    image = album / "Bild.png"
    Image.new("RGB", (37, 19), (17, 103, 250)).save(image)
    page.locator("#source").fill(str(album))
    page.locator("#output").fill(str(cwd / "Bilder"))
    page.locator("#recipe").select_option("webp")
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled()
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("1 geschrieben", timeout=30000)
    with Image.open(cwd / "Bilder" / "Bild.webp") as result:
        assert result.format == "WEBP" and result.size == (37, 19)
        assert result.convert("RGB").getpixel((0, 0)) == (17, 103, 250)

    wave = cwd / "Stimme.wav"
    samples = recording(wave)
    page.locator("#tab-audio").click()
    page.locator("#audio-add-files").click()
    native_files("windows_choose_files.ps1", pid, wave)
    page.locator("#audio-destination").fill(str(cwd / "Stimme.flac"))
    action = page.locator("#audio-action")
    action.click()
    expect(action).to_have_text("Export starten")
    action.click()
    expect(page.locator("#audio-results")).to_contain_text("Ersparnis", timeout=60000)
    decoded = subprocess.check_output([tools / "ffmpeg.exe", "-v", "error", "-nostdin",
                                       "-i", cwd / "Stimme.flac", "-f", "s24le", "-"])
    assert decoded == samples

    clip = cwd / "OBS mit zwei Spuren.mp4"
    shutil.copyfile(FIXTURE, clip)
    page.locator("#tab-video").click()
    page.locator("#video-add-files").click()
    native_files("windows_choose_files.ps1", pid, clip)
    page.locator("#video-track").select_option("2")
    for profile, verify in (("mp4", check_mp4), ("webm", check_webm)):
        destination = cwd / f"Export.{profile}"
        page.locator("#video-profile").select_option(profile)
        page.locator("#video-destination").fill(str(destination))
        action = page.locator("#video-action")
        action.click()
        expect(action).to_have_text(f"{'MP4' if profile == 'mp4' else 'WebM'} exportieren")
        action.click()
        expect(page.locator("#video-sizes")).to_be_visible(timeout=60000)
        # Only the verifier gets this PATH. The already-running desktop has only System32.
        with patch.dict(os.environ, {"PATH": str(tools)}):
            verify(destination, 880)


def launch(executable, cwd, env, playwright, first):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    launch_env = {**env, "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={port}"}
    with subprocess.Popen([executable], cwd=cwd, env=launch_env) as process:
        try:
            browser = playwright.chromium.connect_over_cdp(connect_url(port, process))
            page = wait_for_app_page(browser)
            preference = page.locator("#appearance")
            if first:
                expect(preference).to_have_value("system")
                preference.select_option("dark")
                export_samples(page, process.pid, cwd, executable.parent / "tools" / "ffmpeg")
            else:
                expect(preference).to_have_value("dark")
                expect(page.locator("html")).to_have_css("color-scheme", "dark")
            page.locator("details.diagnostics summary").click()
            log = Path(page.locator("#log-path").inner_text())
            assert log.is_file() and log.parent.samefile(executable.parent / "Daten" / "Logs"), log
            assert ctypes.windll.user32.PostMessageW(native_window(process), 0x0010, 0, 0)  # WM_CLOSE
            assert process.wait(timeout=15) == 0
            browser.close()
        finally:
            if process.poll() is None:
                process.kill()


def move_after_shutdown(source, destination):
    # WebView2 flushes its profile just after the owning application exits.
    deadline = time.monotonic() + 15
    while True:
        try:
            source.rename(destination)
            return
        except PermissionError:
            if time.monotonic() >= deadline:
                raise
            time.sleep(.1)


def main(archive):
    with tempfile.TemporaryDirectory() as temp, sync_playwright() as playwright:
        root = Path(temp).resolve()
        source = root / "Erster USB-Stick ä"
        cwd = root / "Fremder Arbeitsordner"
        cwd.mkdir()
        with ZipFile(archive) as package:
            names = {Path(item).name.lower() for item in package.namelist()}
            assert {"ffmpeg.exe", "ffprobe.exe"} <= names
            assert not ({"msedgewebview2.exe", "microsoftedgewebview2setup.exe"} & names)
            package.extractall(source)
        exe, = source.rglob("compression-desktop.exe")
        relative = exe.relative_to(source)
        assert (exe.parent / "portable.flag").is_file()
        assert (exe.parent / "LICENSE").read_bytes() == (Path(__file__).resolve().parents[2] / "LICENSE").read_bytes()
        assert not (exe.parent / "Daten").exists()
        env = os.environ.copy()
        env["PATH"] = str(Path(env["SYSTEMROOT"]) / "System32")
        for key in ("WEBVIEW2_USER_DATA_FOLDER", "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", "COMPRESSION_TOOL_LOG_DIR"):
            env.pop(key, None)
        assert all(not shutil.which(name, path=env["PATH"]) for name in ("ffmpeg.exe", "ffprobe.exe"))
        missing = {**env, "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER": str(root / "Fehlende Laufzeit")}
        german = ctypes.windll.kernel32.GetUserDefaultUILanguage() & 0x03ff == 7
        runtime_hint = "Zum Start benötigt" if german else "needs the Microsoft Edge WebView2 Runtime to start"
        native_message(exe, cwd, missing, runtime_hint, 7)  # IDNO
        data = exe.parent / "Daten"
        assert not data.exists()
        data.write_bytes(b"Already occupied")
        data_hint = "Datenordner ist nicht beschreibbar" if german else "data folder is not writable"
        native_message(exe, cwd, env, data_hint, 1)  # IDOK
        assert data.read_bytes() == b"Already occupied"
        data.unlink()
        launch(exe, cwd, env, playwright, first=True)
        assert any((exe.parent / "Daten" / "WebView2").rglob("Preferences"))
        destination = root / "Verschobener Stick ö"
        move_after_shutdown(source, destination)
        launch(destination / relative, cwd, env, playwright, first=False)
        move_after_shutdown(destination, source)
    print("Portables ZIP: echter Laufzeitfehler, Bild/Audio/MP4/WebM mit lokalem FFmpeg, Daten und Umzug bestätigt.")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
