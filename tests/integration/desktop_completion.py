"""Windows acceptance checks for export completion, the OS window and saved reports."""
import ctypes
import json
import subprocess
import time
from pathlib import Path

from playwright.sync_api import expect


def select_actions(page, *, sound=False, folder=False, clear=False, quit_after=False):
    details = page.locator("#completion-options")
    if details.get_attribute("open") is None:
        details.locator("summary").click()
    for selector, value in [("sound", sound), ("open-folder", folder), ("clear-list", clear)]:
        page.locator("#completion-" + selector).set_checked(value)
    page.locator("#completion-end").select_option("quit" if quit_after else "none")


def default_actions(page):
    expect(page.locator("#completion-selection")).to_have_text("Keine Aktion")
    for selector in ("sound", "open-folder", "clear-list"):
        expect(page.locator("#completion-" + selector)).not_to_be_checked()
    expect(page.locator("#completion-end")).to_have_value("none")


def job_events(log):
    # Native export can still be appending. Only parse newline-terminated records.
    entries = [json.loads(line) for line in log.read_bytes().split(b"\n")[:-1]]
    job = next(e["job"] for e in reversed(entries) if e["event"] == "export.start")
    return [entry for entry in entries if entry["job"] == job]


def check_events(log, actions):
    entries = job_events(log)
    performed = [(e["event"], e) for e in entries if e["event"] in {
        "report.saved", "completion.sound", "completion.open_folder", "completion.clear_list",
        "completion.quit", "completion.shutdown", "completion.failed",
    }]
    assert [name for name, _ in performed] == actions, entries
    return {name: entry["detail"] for name, entry in performed}


def saved_report(log, events, status, page=None):
    path = Path(events["report.saved"]["path"])
    assert path.is_absolute() and path.parent.samefile(log.parent / "reports"), path
    report = json.loads(path.read_bytes())
    assert report["schema_version"] == 1 and report["status"] == status, report
    if page:
        expect(page.locator("#report-path")).to_be_visible()
        shown = Path(page.locator("#report-path").inner_text())
        assert shown.is_absolute() and shown.samefile(path), shown
        expect(page.locator("#view-title")).to_have_text("Exportergebnis")
        expect(page.locator("#rows tr")).to_have_count(len(report["outputs"]))
    return report


def blocked_actions(page, log, status, source):
    expect(page.locator("#report-path")).to_be_visible()
    report = saved_report(log, check_events(log, ["report.saved"]), status, page)
    expect(page.locator("#source")).to_have_value(str(source))
    expect(page.locator("#source-list")).to_be_visible()
    expect(page.locator("#completion-status")).to_contain_text("Abschlussaktionen ausgelassen")
    default_actions(page)
    return report


def native_window(process):
    # MainWindowHandle belongs to this exact disposable Tauri process.
    result = subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
         f"(Get-Process -Id {int(process.pid)}).MainWindowHandle.ToInt64()"],
        text=True, timeout=15, creationflags=subprocess.CREATE_NO_WINDOW)
    window = ctypes.c_void_p(int(result.strip()))
    assert window.value, process.pid
    return window


def show_minimized(window, value):
    api = ctypes.windll.user32
    api.ShowWindowAsync(window, 6 if value else 9)  # SW_MINIMIZE / SW_RESTORE
    until = time.monotonic() + 8
    while bool(api.IsIconic(window)) != value:
        if time.monotonic() >= until:
            raise AssertionError(f"IsIconic did not change to {value}")
        time.sleep(.025)


def explorer_probe(*args):
    script = Path(__file__).with_name("windows_test_explorer.ps1")
    return subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-ExecutionPolicy", "Bypass",
         "-File", str(script), *args], creationflags=subprocess.CREATE_NO_WINDOW,
        timeout=30, encoding="utf-8", errors="replace").splitlines()


def close_test_explorer(directory, existing, require_match):
    args = ["-Directory", str(directory), "-ExistingWindows", ",".join(existing) or "none"]
    if require_match:
        args.append("-RequireMatch")
    explorer_probe(*args)
