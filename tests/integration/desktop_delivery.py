"""Check the delivery review in Windows for a folder and the same set of ZIP members."""
import hashlib
import os
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw
from playwright.sync_api import expect

from resize_cli import invoke, write_json


def files_at(folder):
    return {path.name: path for path in folder.rglob("*.png")}


def snapshot(paths):
    return {name: (hashlib.sha256(path.read_bytes()).digest(), path.stat().st_mtime_ns)
            for name, path in paths.items()}


def exercise(page, cli, root, *, choose, configure):
    inputs = root / "Originale"
    inputs.mkdir(parents=True)
    for i in range(16):
        image = Image.new("RGBA", (60, 42), (10 * i, 50, 180, 0 if i == 15 else 255))
        ImageDraw.Draw(image).rectangle((5, 6, 32, 29), fill=(40, 100, i * 10, 255))
        image.save(inputs / f"Motiv-{i:02}.png")
    source_before = snapshot(files_at(inputs))
    archive = root / "Lieferquellen.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        for path in sorted(inputs.iterdir()):
            package.write(path, path.name)
    archive_before = snapshot({"zip": archive})
    for source, label in [(inputs, "Ordner"), (archive, "ZIP")]:
        target = root / label
        recipe = root / (label + ".json")
        opaque = {"label": "Deckend", "format": "png", "when": {"transparency": "opaque"}}
        transparent = {"label": "Transparent", "format": "png", "when": {"transparency": "transparent"},
                       "resize": {"size": {"mode": "width", "width": 24}, "resampling": "nearest"}}
        settings = {"schema_version": 1, "preserve_folders": False, "outputs": [opaque, transparent]}
        write_json(recipe, settings)
        page.locator("#source").fill(str(source))
        choose(page, recipe, target)
        page.locator("#delivery-options summary").click()
        page.locator("#delivery-save").check()
        page.locator("#run").click()
        expect(page.locator("#delivery-saved")).to_contain_text("Prüfliste gespeichert", timeout=60000)
        assert (target / "bildlieferung.json").is_file()
        exported = files_at(target)
        assert sorted(exported) == sorted(source_before)
        for path in exported.values():
            os.utime(path, ns=(1_600_000_000_000_000_000, 1_600_000_000_000_000_000))
        baseline = snapshot(exported)
        missing, damaged, outdated = "Motiv-00.png", "Motiv-01.png", "Motiv-15.png"
        exported[missing].unlink()
        exported[damaged].write_bytes(b"damaged test output")
        transparent["resize"]["size"]["width"] = 12
        write_json(recipe, settings)
        # Reopen the frontend before selecting the updated recipe and existing delivery.
        page.reload()
        page.locator("#source").fill(str(source))
        configure(page, recipe, target)
        page.locator("#delivery-options summary").click()
        page.locator("#delivery-check").click()
        dialog = page.locator("#delivery-review")
        expect(dialog).to_be_visible(timeout=60000)
        repair = dialog.locator("#delivery-repair")
        expect(repair).to_have_text("3 Dateien neu erzeugen", timeout=60000)
        for name, state in [(missing, "missing"), (damaged, "damaged"), (outdated, "outdated")]:
            expect(dialog.locator(f'tbody tr[data-status="{state}"] td:first-child')).to_have_text(name)
        expect(dialog.locator('tbody tr[data-status="valid"]')).to_have_count(13)
        assert not exported[missing].exists()
        assert exported[damaged].read_bytes() == b"damaged test output"
        assert baseline[outdated] == snapshot({outdated: exported[outdated]})[outdated]
        # A checked destination is changed externally before confirmation. The stale approval
        # must fail before even the first (missing) file can be created.
        exported[damaged].write_bytes(b"changed again after review")
        repair.click()
        expect(dialog.locator("#delivery-summary")).to_contain_text("erneut prüfen", timeout=60000)
        assert not exported[missing].exists()
        assert exported[damaged].read_bytes() == b"changed again after review"
        assert baseline[outdated] == snapshot({outdated: exported[outdated]})[outdated]
        dialog.locator("#delivery-close").click()
        page.locator("#delivery-check").click()
        expect(repair).to_have_text("3 Dateien neu erzeugen", timeout=60000)
        repair.click()
        expect(dialog.locator("#delivery-summary")).to_contain_text("3 Dateien neu erzeugt", timeout=60000)
        dialog.locator("#delivery-close").click()
        after = snapshot(files_at(target))
        assert {k for k in baseline if baseline[k] != after[k]} == {missing, damaged, outdated}
        reference = root / ("Referenz-" + label)
        result = invoke(cli, "run", "--recipe", recipe, "--input", source, "--output", reference)
        assert result["status"] == "completed"
        assert {n: p.read_bytes() for n, p in exported.items()} == {
            n: p.read_bytes() for n, p in files_at(reference).items()}
        page.locator("#delivery-check").click()
        expect(dialog.locator("#delivery-summary")).to_contain_text("Keine Reparatur erforderlich", timeout=60000)
        expect(dialog.locator('tbody tr[data-status="valid"]')).to_have_count(16)
        expect(repair).to_be_hidden()
        dialog.locator("#delivery-close").click()
        page.reload()
        assert snapshot(files_at(inputs)) == source_before and snapshot({"zip": archive}) == archive_before
        print(f"{label}: 16 Lieferdateien, 3 repariert, 13 Prüfsummen und Zeitstempel unverändert.", flush=True)
