"""Verify the per-user Windows setup, the Start menu launch and uninstallation.

Run on Windows as a standard (unelevated) user with the normal desktop test
dependencies. A pre-existing installation is never used for this test.
"""
import argparse
import ctypes
import hashlib
import sys
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import tempfile
import time
from types import SimpleNamespace
import winreg
from zipfile import ZipFile

from playwright.sync_api import expect, sync_playwright

from desktop_completion import native_window
from desktop_windows import connect_url, wait_for_app_page
from portable_windows import export_samples


APP_ID = "de.fxde84.compressiontool"
REG_PATH = rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{APP_ID}_is1"
PRODUCT = "FX Compress & Convert"
PROJECT = Path(__file__).resolve().parents[2]
SILENT = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]


def registration(hive=winreg.HKEY_CURRENT_USER, view=winreg.KEY_WOW64_64KEY):
    try:
        key = winreg.OpenKey(hive, REG_PATH, 0, winreg.KEY_READ | view)
    except FileNotFoundError:
        return None
    with key:
        values = (winreg.EnumValue(key, n) for n in range(winreg.QueryInfoKey(key)[1]))
        return {name: data for name, data, _ in values}


def start_menu():
    path = ctypes.create_unicode_buffer(260)
    # CSIDL_PROGRAMS follows the actual current user's Start menu redirection.
    if ctypes.windll.shell32.SHGetFolderPathW(None, 2, None, 0, path) != 0:
        raise OSError("Der persönliche Startmenüordner konnte nicht ermittelt werden.")
    return Path(path.value)


def launch(shortcut, exe, root, playwright, first):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    system32 = Path(os.environ["SYSTEMROOT"]) / "System32"
    env = dict(os.environ, PATH=str(system32), FX_TEST_SHORTCUT=str(shortcut), FX_TEST_EXE=str(exe),
               WEBVIEW2_USER_DATA_FOLDER=str(root / "WebView2"),
               WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=f"--remote-debugging-port={port}",
               COMPRESSION_TOOL_LOG_DIR=str(root / "Logs"))
    env.pop("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", None)
    assert all(not shutil.which(name, path=env["PATH"]) for name in ("ffmpeg.exe", "ffprobe.exe"))
    # Use ShellExecute through the real .lnk. Verify its target before starting it.
    command = """
$ErrorActionPreference = 'Stop'
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($env:FX_TEST_SHORTCUT)
if ($link.TargetPath -ne $env:FX_TEST_EXE) { throw "Unerwartetes Verknüpfungsziel: $($link.TargetPath)" }
$p = Start-Process -FilePath $env:FX_TEST_SHORTCUT -PassThru
if ($p.Path -ne $env:FX_TEST_EXE) { throw "Unerwartete gestartete Anwendung: $($p.Path)" }
Write-Output $p.Id
$p.WaitForExit()
exit $p.ExitCode
"""
    workflow = [str(system32 / "WindowsPowerShell/v1.0/powershell.exe"), "-NoProfile",
                "-NonInteractive", "-Command", command]
    with subprocess.Popen(workflow, env=env, stdout=subprocess.PIPE,
                          creationflags=subprocess.CREATE_NO_WINDOW) as launcher:
        pid = None
        try:
            pid = int(launcher.stdout.readline().strip())
            browser = playwright.chromium.connect_over_cdp(connect_url(port, launcher))
            page = wait_for_app_page(browser)
            appearance = page.locator("#appearance")
            if first:
                expect(appearance).to_have_value("system")
                appearance.select_option("dark")
                export_samples(page, pid, root, exe.parent / "tools/ffmpeg")
            else:
                expect(appearance).to_have_value("dark")
            page.locator("details.diagnostics summary").click()
            log = Path(page.locator("#log-path").inner_text())
            assert log.is_file() and log.parent.samefile(root / "Logs"), log
            assert ctypes.windll.user32.PostMessageW(native_window(SimpleNamespace(pid=pid)), 0x0010, 0, 0)
            assert launcher.wait(timeout=20) == 0
            browser.close()
        finally:
            if launcher.poll() is None:
                if pid:
                    os.kill(pid, signal.SIGTERM)
                launcher.kill()


def fingerprint(paths):
    result = {}
    for path in paths:
        with path.open("rb") as file:
            result[path] = hashlib.file_digest(file, "sha256").hexdigest()
    return result


def uninstall_registered(install):
    info = registration()
    if not info:
        return
    uninstaller = Path(info["UninstallString"].strip('"'))
    if not uninstaller.parent.samefile(install) or not uninstaller.is_file():
        raise RuntimeError(f"Unerwartete Deinstallation außerhalb des Testordners: {uninstaller}")
    subprocess.run([uninstaller, *SILENT], check=True, timeout=120)


def compare_bundled_files(install, reference):
    with ZipFile(reference) as portable:
        entries = {item.filename.split("/", 1)[1]: item for item in portable.infolist()
                   if not item.is_dir() and "/" in item.filename}
        expected = {name for name in entries if name.startswith(("licenses/", "tools/ffmpeg/"))}
        actual = {file.relative_to(install).as_posix() for folder in ("licenses", "tools/ffmpeg")
                  for file in (install / folder).rglob("*") if file.is_file()}
        assert actual == expected and {"tools/ffmpeg/ffmpeg.exe", "tools/ffmpeg/ffprobe.exe"} <= actual
        line_endings = []
        for name in sorted(expected):
            path = install / name
            with portable.open(entries[name]) as zipped, path.open("rb") as installed:
                if hashlib.file_digest(zipped, "sha256").digest() == hashlib.file_digest(installed, "sha256").digest():
                    continue
            assert name.startswith("licenses/"), name
            upstream = portable.read(entries[name]).decode("utf-8").replace("\r\n", "\n")
            contents = path.read_bytes().decode("utf-8").replace("\r\n", "\n")
            assert upstream == contents, name
            line_endings.append(name)
        print(f"{len(expected)} Medienwerkzeuge und Lizenzdateien mit dem portablen ZIP verglichen. "
              f"Abweichende Zeilenenden in Lizenztexten: {line_endings}", flush=True)


def main(setup, reference=None):
    version = subprocess.check_output(
        [sys.executable, PROJECT / "tools/version.py", "--check"], text=True).strip()
    setup_hash = fingerprint([setup])[setup]
    print(f"Setup-SHA-256: {setup_hash}", flush=True)
    if ctypes.windll.shell32.IsUserAnAdmin():
        raise RuntimeError("Den Installationstest mit einem normalen, nicht erhöhten Benutzer starten.")
    for hive in (winreg.HKEY_CURRENT_USER, winreg.HKEY_LOCAL_MACHINE):
        for view in (winreg.KEY_WOW64_32KEY, winreg.KEY_WOW64_64KEY):
            if registration(hive, view) is not None:
                raise RuntimeError("Eine Installation ist bereits registriert. Bitte ein separates Testkonto verwenden.")
    with tempfile.TemporaryDirectory(prefix="FX-Setup-") as temp:
        root = Path(temp).resolve()
        install = root / "Installierte Anwendung ä"
        shortcuts = start_menu() / PRODUCT
        if shortcuts.exists():
            raise RuntimeError(f"Der Startmenüordner existiert bereits: {shortcuts}")
        assert not install.exists()
        try:
            portable = root / "Portable Ausgabe"
            portable.mkdir()
            marker = portable / "portable.flag"
            marker.touch()
            refused = subprocess.run([setup, *SILENT, f"/DIR={portable}"], timeout=120)
            assert refused.returncode != 0 and list(portable.iterdir()) == [marker]
            assert registration() is None and not shortcuts.exists()
            install.mkdir()
            other_license = install / "LICENSE"
            original = b"License for another application\n"
            other_license.write_bytes(original)
            refused = subprocess.run([setup, *SILENT, f"/DIR={install}"], timeout=120)
            assert refused.returncode != 0 and list(install.iterdir()) == [other_license]
            assert other_license.read_bytes() == original
            assert registration() is None and not shortcuts.exists()
            other_license.unlink()
            install.rmdir()
            subprocess.run([setup, *SILENT, f"/DIR={install}"], check=True, timeout=200)
            info = registration()
            assert info and info["DisplayName"] == PRODUCT and info["DisplayVersion"] == version, info
            assert Path(info["InstallLocation"]).samefile(install)
            assert registration(winreg.HKEY_LOCAL_MACHINE) is None
            shortcut = shortcuts / (PRODUCT + ".lnk")
            exe = install / "compression-desktop.exe"
            assert shortcut.is_file(), (shortcut, list(shortcuts.glob("*")), info.get("Inno Setup: Icon Group"))
            assert exe.is_file() and not (install / "portable.flag").exists(), list(install.iterdir())
            assert (install / "installed.flag").is_file()
            assert (install / "LICENSE").read_bytes() == (PROJECT / "LICENSE").read_bytes()
            assert (install / "licenses/FFmpeg/Herkunft.txt").is_file()
            if reference is not None:
                compare_bundled_files(install, reference)
            print("Installation ohne Administratorrechte, Startmenü und Windows-Deinstallationseintrag bestätigt.", flush=True)
            with sync_playwright() as playwright:
                launch(shortcut, exe, root, playwright, first=True)
                launch(shortcut, exe, root, playwright, first=False)
            print("Start über Startmenü, Erhalt der Darstellung und Bild-/Audio-/MP4-/WebM-Exporte bestätigt.", flush=True)
            assert not (install / "Daten").exists()
            profile = root / "WebView2"
            # Capture actual persisted user settings (Chromium localStorage) after
            # closing both application sessions, alongside logs and all exports.
            persisted = list(profile.glob("**/Local Storage/leveldb/*.log"))
            assert persisted and any(profile.rglob("Preferences"))
            exports = [root / path for path in ("Bilder/Bild.webp", "Stimme.flac", "Export.mp4", "Export.webm")]
            logs = list((root / "Logs").glob("*.jsonl"))
            assert logs
            before = fingerprint(exports + logs + persisted)
        finally:
            if install.is_dir():
                uninstall_registered(install)
        deadline = time.monotonic() + 15
        while install.exists() and time.monotonic() < deadline:
            time.sleep(.15)
        assert not install.exists() and not shortcuts.exists()
        assert registration() is None
        assert fingerprint(before) == before
        assert fingerprint([setup])[setup] == setup_hash
        print("Deinstallation vollständig. Exporte, Benutzereinstellungen und Protokolle blieben bytegleich.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("setup", type=Path)
    parser.add_argument("--reference-portable", type=Path, help="Compare bundled media tools and license files")
    args = parser.parse_args()
    main(args.setup.resolve(), args.reference_portable)
