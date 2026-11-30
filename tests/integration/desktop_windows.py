"""Compare the Windows WebView's native file inputs, preview and export with the CLI."""
import argparse
import json
import os
import re
import socket
import struct
import subprocess
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

from PIL import Image
from playwright.sync_api import expect, sync_playwright
from resize_cli import invoke, write_json
from png_cli import chunk


PROJECT = Path(__file__).resolve().parents[2]
PHOTO = PROJECT / "tests/fixtures/avif-astronaut.png"
SAMPLES = [("Hoch", (64, 96)), ("Quer", (96, 64))]


def photos(root):
    with Image.open(PHOTO) as original:
        for folder, (width, height) in SAMPLES:
            directory = root / folder
            directory.mkdir(parents=True)
            original.crop((13, 20, 13 + width, 20 + height)).save(directory / "DSC.png")


def connect_url(port, process):
    url = f"http://127.0.0.1:{port}"
    deadline = time.monotonic() + 45
    last_response = None
    # This endpoint always belongs to the disposable local WebView profile.
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"Desktop-Start fehlgeschlagen: {process.returncode}")
        try:
            with client.open(url + "/json/list", timeout=1) as response:
                last_response = [page["url"] for page in json.load(response)]
                if any("tauri.localhost" in address for address in last_response):
                    return url
        except OSError as error:
            last_response = str(error)
        time.sleep(.15)
    raise RuntimeError(f"WebView2 des Testfensters war nicht erreichbar: {last_response}")


def native_files(script, *args):
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File",
         str(Path(__file__).with_name(script)), *map(str, args)],
        creationflags=subprocess.CREATE_NO_WINDOW, capture_output=True, timeout=20,
    )
    assert result.returncode == 0, result.stderr.decode(errors="replace")


def drop(page, process, source):
    native_files("windows_drop.ps1", process.pid, source)
    field = page.locator("#source")
    expect(field).to_have_value(re.compile(".+"))
    assert Path(field.input_value()).samefile(source)


def choose(page, recipe, output, app=None):
    page.locator("#recipe").select_option("custom")
    if app:
        page.locator("#browse-file").click()
        native_files("windows_choose_files.ps1", app.pid, recipe)
        field = page.locator("#file")
        expect(field).to_have_value(re.compile(".+"))
        assert Path(field.input_value()).samefile(recipe)
    else:
        page.locator("#file").fill(str(recipe))
    page.locator("#output").fill(str(output))
    page.get_by_role("button", name="Vorschau erstellen").click()
    expect(page.locator("#run")).to_be_enabled()


def check_preview(page, plan, base):
    rows = [row for group in plan["inputs"] for row in group["outputs"]]
    rendered = page.locator("#rows tr")
    expect(rendered).to_have_count(len(rows))
    for i, row in enumerate(rows):
        path = Path(row["destination"])
        cells = rendered.nth(i).locator("td")
        source = cells.nth(0).get_attribute("title").splitlines()[0]
        assert Path(source).samefile(row["source"])
        expect(cells.nth(0).locator(".dest")).to_have_text(str(path.relative_to(base)))
        dims = row["resize"]
        expect(cells.nth(1)).to_have_text(f'{dims["output_width"]} × {dims["output_height"]}')
        assert not path.exists()
    return rows


def check_images(actual, reference):
    assert actual.read_bytes() == reference.read_bytes(), actual
    with Image.open(actual) as a, Image.open(reference) as b:
        assert a.size == b.size and a.convert("RGBA").tobytes() == b.convert("RGBA").tobytes()


def selected_files(page, app, cli, root, test_clipboard):
    photos(root)
    first, second = root / "Quer/DSC.png", root / "Hoch/DSC.png"
    recipe = root / "Web.json"
    write_json(recipe, {"schema_version": 1, "preserve_folders": False, "name": "{index}_{name}",
                        "outputs": [{"folder": "Web", "resize": {"size": {"mode": "width", "width": 32}}}]})

    def compare(paths, output, export=False):
        args = ["--recipe", recipe, *(a for path in paths for a in ("--file", path)), "--output"]
        rows = check_preview(page, invoke(cli, "plan", *args, output), output)
        assert len(rows) == len(paths)
        assert all(path.samefile(row["source"]) for path, row in zip(paths, rows))
        if export:
            page.locator("#run").click()
            expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
            reference = root / ("CLI-" + output.name)
            report = invoke(cli, "run", *args, reference)
            assert report["status"] == "completed" and all(r["verified"] for r in report["outputs"])
            for row in rows:
                target = Path(row["destination"])
                check_images(target, reference / target.relative_to(output))

    selection = page.locator("#selected-files")
    dest = root / "Zwei Fotos"
    native_files("windows_drop.ps1", app.pid, first)
    expect(selection).to_have_text("1 Bild ausgewählt")
    choose(page, recipe, dest)
    compare([first], dest)
    page.locator("#add-files").click()
    native_files("windows_choose_files.ps1", app.pid, second)
    expect(selection).to_have_text("2 Bilder ausgewählt")
    expect(page.locator("#run")).to_be_disabled()
    expect(page.locator("#rows tr")).to_have_count(0)
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled()
    compare([first, second], dest, export=True)
    page.locator("#reset").click()
    expect(page.locator("#preview")).to_be_disabled()

    # Exercise multiple paths per native input, including names with spaces and Unicode.
    neighbors = [first.with_name(name) for name in ("01 Ähre.png", "02 Ähre.png")]
    for path in neighbors:
        path.write_bytes(first.read_bytes())
    page.locator("#add-files").click()
    native_files("windows_choose_files.ps1", app.pid, *neighbors)
    expect(selection).to_have_text("2 Bilder ausgewählt")
    native_files("windows_drop.ps1", app.pid, neighbors[0], first, second)
    expect(selection).to_have_text("4 Bilder ausgewählt")
    paths = [*neighbors, first, second]
    if test_clipboard:
        copied = [second.with_name(name) for name in ("03 Ähre.png", "04 Ähre.png")]
        for path in copied:
            path.write_bytes(second.read_bytes())
        clipboard_paths = [first, *copied]
        native_files("windows_test_clipboard.ps1", *clipboard_paths)
        try:
            page.locator("#output").focus()
            page.keyboard.press("Control+v")
            expect(selection).to_have_text("6 Bilder ausgewählt")
            expect(page.locator("#output")).to_be_empty()
        finally:
            native_files("windows_test_clipboard.ps1", "-Clear", *clipboard_paths)
        paths.extend(copied)
    dest = root / "Mehrfachauswahl"
    if test_clipboard:
        native_files("windows_test_clipboard.ps1", "-TestText", dest)
        try:
            page.locator("#output").focus()
            page.keyboard.press("Control+v")
            expect(page.locator("#output")).to_have_value(str(dest))
        finally:
            native_files("windows_test_clipboard.ps1", "-Clear", "-TestText", dest)
    choose(page, recipe, dest)
    # Windows chooses the order *within* a dialog multiselection. Both dialog
    # items must precede the later OLE and clipboard additions in the export.
    rendered = page.locator("#rows tr")
    expect(rendered).to_have_count(len(paths))
    dialog_order = [Path(rendered.nth(i).locator("td").first.get_attribute("title").splitlines()[0])
                    for i in range(len(neighbors))]
    assert all(any(selected.samefile(path) for selected in dialog_order) for path in neighbors)
    compare([*dialog_order, *paths[len(neighbors):]], dest, export=True)
    page.locator("#reset").click()


def successful(page, app, cli, root, zipped):
    album = root / "Reise"
    photos(album)
    source = album
    if zipped:
        source = root / "Reise.zip"
        with zipfile.ZipFile(source, "w", zipfile.ZIP_DEFLATED) as archive:
            for photo in album.rglob("*.png"):
                archive.write(photo, photo.relative_to(album))
    recipe = root / "Varianten.json"
    write_json(recipe, {"schema_version": 1, "outputs": [
        {"folder": folder, "resize": {"size": {"mode": mode, "length": 32}}}
        for folder, mode in [("Kurz", "short_edge"), ("Lang", "long_edge")]]})
    dest, ref = root / "Fenster", root / "CLI"
    args = ["--recipe", recipe, "--input", source, "--output"]
    plan = invoke(cli, "plan", *args, dest)
    drop(page, app, source)
    choose(page, recipe, dest, app if not zipped else None)
    rows = check_preview(page, plan, dest)
    # Editing any path invalidates the complete reviewed plan.
    page.locator("#output").fill(str(ref))
    expect(page.locator("#run")).to_be_disabled()
    choose(page, recipe, dest)
    assert not dest.exists()
    if zipped:
        saved = root / "CLI-Plan.json"
        write_json(saved, invoke(cli, "plan", *args, ref))
        # The export must use precisely the reviewed plan even if the recipe file is edited.
        write_json(recipe, {"schema_version": 1, "outputs": [{"folder": "Neuer Ordner"}]})
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("Export abgeschlossen", timeout=30000)
    report = invoke(cli, "run", "--plan", saved) if zipped else invoke(cli, "run", *args, ref)
    assert len(rows) == len(report["outputs"]) == 4
    for i, row in enumerate(rows):
        target = Path(row["destination"])
        assert report["outputs"][i]["verified"]
        check_images(target, ref / target.relative_to(dest))
    expect(page.get_by_text("Geschrieben", exact=True)).to_have_count(4)
    # Removing the relative folders merges both DSC.png names into one target.
    write_json(recipe, {"schema_version": 1, "preserve_folders":False, "outputs":[{"folder":"Flach"}]})
    page.locator("#preview").click()
    expect(page.locator("#notice")).to_contain_text("dasselbe Ziel")
    expect(page.locator("#run")).to_be_disabled()
    assert not (dest / "Flach").exists()
    page.locator("#reset").click()


def partial(page, cli, root, screenshot):
    recipe = root / "Originale.json"
    write_json(recipe, {"schema_version": 1, "original_action": "delete", "outputs": [
        {"folder": name, "resize": {"size": {"mode": "width", "width": w}}}
        for name, w in [("Klein", 24), ("Web", 32)]]})
    for name in ("CLI", "Fenster"):
        source, dest = root / name / "Fotos", root / name / "Ausgabe"
        photos(source)
        args = ["--recipe", recipe, "--input", source, "--output", dest]
        if name == "CLI":
            saved = root / "plan.json"
            write_json(saved, invoke(cli, "plan", *args))
        else:
            page.locator("#source").fill(str(source))
            choose(page, recipe, dest)
            expect(page.locator("#notice")).to_contain_text("Dauerhaft löschen")
        # One planned source changes before export; the other source still succeeds.
        changed = source / "Quer/DSC.png"
        with Image.open(PHOTO) as original:
            original.crop((12, 8, 108, 72)).save(changed)
        before = changed.read_bytes()
        if name == "CLI":
            reference = invoke(cli, "run", "--plan", saved, code=1)
            assert reference["status"] == "partial"
            assert [r["status"] for r in reference["original_actions"]] == ["applied","retained"]
        else:
            page.locator("#run").click()
            expect(page.locator("#summary")).to_contain_text("Teilweise abgeschlossen", timeout=30000)
            expect(page.locator("#rows .bad")).to_have_count(2)
            expect(page.locator("#actions")).to_contain_text("Original behalten")
            expect(page.locator("#actions")).to_contain_text("Dauerhaft gelöscht")
            for i, result in enumerate(reference["outputs"]):
                cell = page.locator("#rows tr").nth(i).locator("td").last
                if result["status"] == "error":
                    expect(cell).to_contain_text(result["message"])
                else:
                    expect(cell).to_contain_text("Geschrieben")
            if screenshot:
                page.screenshot(path=screenshot)
        assert changed.read_bytes() == before and not (source / "Hoch/DSC.png").exists()
        assert not (dest / "Klein/Quer/DSC.png").exists() and not (dest / "Web/Quer/DSC.png").exists()
    for name in ("Web","Klein"):
        check_images(root / f"Fenster/Ausgabe/{name}/Hoch/DSC.png", root / f"CLI/Ausgabe/{name}/Hoch/DSC.png")


def check_live_log(page, log_file, root):
    def entries():
        return [json.loads(line) for line in log_file.read_text(encoding="utf-8").splitlines()]

    events = entries()
    assert events[0]["event"] == "session.start"
    finished = [e for e in events if e["event"] == "export.finished"][-1]
    assert finished["detail"]["status"] == "partial"
    errors = [e for e in events if e["job"] == finished["job"] and e["level"] == "error"]
    assert len(errors) == 2 and all("Quelle geändert" in e["detail"]["message"] for e in errors)
    assert any(e["event"] == "export.original" and e["detail"]["status"] == "retained" for e in events)
    assert events.index(errors[0]) < events.index(finished)

    page.locator("#reset").click()
    root.mkdir()
    photo = root / "Referenz.png"
    raw = PHOTO.read_bytes()
    density = struct.pack(">IIB", 3779, 3779, 1)
    photo.write_bytes(raw[:33] + chunk(b"pHYs", density[:-1] + bytes([9])) + raw[33:])
    page.locator("#source").fill(str(root))
    page.locator("#recipe").select_option("sizes")
    page.locator("#preview").click()
    expect(page.locator("#notice")).to_contain_text("4 blockierten Ausgaben")
    expect(page.locator("#run")).to_be_disabled()
    events = entries()
    blocked = [e for e in events if e["event"] == "preview.blocked" and e["job"] == events[-1]["job"]]
    assert len(blocked) == 4 and len({e["detail"]["destination"] for e in blocked}) == 4
    assert all(Path(e["detail"]["source"]).samefile(photo) and "pHYs-Einheit" in e["detail"]["message"] for e in blocked)
    assert events[-1]["event"] == "preview.failed"
    photo.write_bytes(raw[:33] + chunk(b"pHYs", density) + raw[33:])
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled()
    page.locator("#run").click()
    expect(page.locator("#summary")).to_contain_text("4 geschrieben", timeout=30000)
    assert entries()[-1]["event"] == "export.finished"
    assert entries()[-1]["job"] != blocked[0]["job"]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("desktop", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--screenshot", type=Path)
    parser.add_argument("--test-clipboard", action="store_true",
                        help="Also test Ctrl+V. Replaces the Windows clipboard; use an isolated test session.")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp, sync_playwright() as pw:
        # Hosted Windows can expose TEMP using a DOS alias such as RUNNER~1.
        root = Path(tmp).resolve()
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env = {**os.environ, "COMPRESSION_TOOL_LOG_DIR": str(root / "Protokolle"), "WEBVIEW2_USER_DATA_FOLDER": str(root / "WebView"),
               "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={port}"}
        process = subprocess.Popen([args.desktop.resolve()], env=env)
        try:
            browser = pw.chromium.connect_over_cdp(connect_url(port, process))
            page = next(page for ctx in browser.contexts for page in ctx.pages if "tauri.localhost" in page.url)
            page.on("pageerror", lambda error: print(f"WebView: {error}", flush=True))
            page.on("console", lambda msg: print(f"WebView: {msg.text}", flush=True) if msg.type == "error" else None)
            expect(page.locator("#preview")).to_be_disabled()
            selected_files(page, process, args.cli.resolve(), root / "Einzeldateien", args.test_clipboard)
            for name, zipped in [("Ordner", False), ("Archiv", True)]:
                successful(page, process, args.cli.resolve(), root / name, zipped)
            partial_root = root / "Teilfehler"
            partial_root.mkdir()
            partial(page, args.cli.resolve(), partial_root, args.screenshot)
            page.locator("details.diagnostics summary").click()
            expect(page.locator("#log-path")).to_contain_text(".jsonl")
            log_file = Path(page.locator("#log-path").inner_text())
            assert log_file.parent == root / "Protokolle"
            check_live_log(page, log_file, root / "Pixeldichte")
            browser.close()
        except Exception:
            if 'page' in locals() and not page.is_closed():
                print(page.locator("body").inner_text()[:2500], flush=True)
            raise
        finally:
            process.terminate()
            process.wait(timeout=15)
        final_entry = json.loads(log_file.read_text(encoding="utf-8").splitlines()[-1])
        assert final_entry["event"] == "export.finished" and final_entry["detail"]["status"] == "completed"
    methods = "Dialog, Drag-and-drop und Strg+V" if args.test_clipboard else "Dialog und Drag-and-drop"
    print(f"Windows-Fenster: Einzeldateien ({methods}), Ordner und ZIP, Vorschau, Export, Teilfehler, "
          "Originalaktionen und Live-Protokoll geprüft.")


if __name__ == "__main__":
    main()
