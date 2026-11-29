"""Exercise original-file policies exclusively on disposable photo copies."""
import os
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image

from resize_cli import invoke, write_json


PHOTO = Path(__file__).resolve().parents[1] / "fixtures/avif-astronaut.png"


def resize(folder, width):
    return {"folder": folder, "resize": {"size": {"mode": "width", "width": width},
                                         "resampling": "nearest"}}


def check_recipe(binary, root, action, failure=None):
    album = root / "Fotos"
    album.mkdir()
    src = album / "DSC.png"
    with Image.open(PHOTO) as image:
        original = image.convert("RGB").crop((30, 20, 94, 68))
        original.save(src)
    before = src.read_bytes()
    recipe = {"schema_version": 1, "use_input_folder": True,
              "outputs": [resize("" if action == "replace" else "Klein", 16), resize("Web", 32)]}
    if action != "keep":
        recipe["original_action"] = action
    if failure in ("larger", "replacement_larger"):
        variant = recipe["outputs"][0 if failure == "replacement_larger" else 1]
        variant.update(skip_if_larger=True)
        variant["resize"] = {"size": {"mode": "width", "width": 256}, "allow_upscale": True}
    settings, saved = root / "rezept.json", root / "plan.json"
    write_json(settings, recipe)
    args = ["--recipe", settings, "--input", album]
    plan = invoke(binary, "plan", *args)
    assert plan["inputs"][0]["original_action"] == action
    assert list(album.iterdir()) == [src] and src.read_bytes() == before
    if failure == "missing_row":
        plan["inputs"][0]["outputs"].pop()
    elif failure == "invalid_plan":
        plan["inputs"][0]["outputs"][1]["input_bytes"] += 1
    write_json(saved, plan)
    web = album / "Web/DSC.png"
    if failure == "occupied":
        web.parent.mkdir()
        web.write_bytes(b"andere Datei")
    command = ["--plan", saved] if failure or action != "delete" else args
    report = invoke(binary, "run", *command, code=1 if failure else 0)
    if failure:
        assert src.read_bytes() == before
        if failure == "missing_row":
            assert "Varianten" in report["message"]
            return
        assert report["status"] == "partial"
        result, = report["original_actions"]
        assert result["status"] == "retained" and result["reason"] == "incomplete_outputs"
        first, second = report["outputs"]
        if failure == "replacement_larger":
            assert first["reason"] == "larger_than_original" and second["verified"] and web.is_file()
            return
        if action == "replace":
            assert first["reason"] == "original_retained" and not first["verified"]
            assert {p.name for p in album.iterdir()} <= {"Web", "DSC.png"}
        else:
            assert first["verified"] and (album / "Klein/DSC.png").is_file()
        if failure == "occupied":
            assert second["reason"] == "destination_exists" and web.read_bytes() == b"andere Datei"
        elif failure == "larger":
            assert second["reason"] == "larger_than_original" and not web.exists()
        else:
            assert second["status"] == "error" and not web.exists()
        return
    assert report["status"] == "completed" and all(o["verified"] for o in report["outputs"])
    if action == "keep":
        assert src.read_bytes() == before
    else:
        result, = report["original_actions"]
        assert result["action"] == action and result["status"] == "applied"
        if action == "delete":
            assert not src.exists()
    first = src if action == "replace" else album / "Klein/DSC.png"
    for path, dims in [(first, (16, 12)), (web, (32, 24))]:
        with Image.open(path) as output:
            assert output.size == dims
            assert output.convert("RGB").tobytes() == original.resize(dims, Image.Resampling.NEAREST).tobytes()


def check_invalid(binary, root):
    archive = root / "Album.zip"
    before = PHOTO.read_bytes()
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("Foto.png", before)
    archive_bytes = archive.read_bytes()
    settings = root / "rezept.json"
    for action in ("replace", "trash", "delete"):
        write_json(settings, {"schema_version": 1, "original_action": action, "outputs": [resize("Web", 16)]})
        report = invoke(binary, "run", "--recipe", settings, "--input", archive, "--output", root, code=1)
        assert "ZIP" in report["message"] and archive.read_bytes() == archive_bytes
    src = root / "Foto.png"
    src.write_bytes(before)
    for inputs in [
        [{"source": "Foto.png", "original_action": "replace", "outputs": [{"destination": "Web.png"}]}],
        [{"source": "Foto.png", "original_action": "delete", "outputs": [{"destination": "Web.png"}]},
         {"source": "Foto.png", "outputs": [{"destination": "Klein.png"}]}],
    ]:
        write_json(settings, {"schema_version": 1, "inputs": inputs})
        assert invoke(binary, "run", "--job", settings, code=1)["status"] == "error"
        assert src.read_bytes() == before and not (root / "Web.png").exists()


def check_job(binary, root):
    copies = [root / name for name in ("Fertig.PNG", "Offen.png")]
    data = PHOTO.read_bytes()
    for src in copies:
        src.write_bytes(data)
    # Windows must recognize an upper-case camera extension at the same path.
    replacement = copies[0].with_suffix(".png") if os.name == "nt" else copies[0]
    (root / "belegt.png").write_bytes(b"belegt")
    settings = root / "auftrag.json"
    write_json(settings, {"schema_version": 1, "inputs": [
        {"source": str(copies[0]), "original_action": "replace", "outputs": [
            {"destination": str(replacement), "resize": {"size": {"mode": "width", "width": 37}}}]},
        {"source": str(copies[1]), "original_action": "delete", "outputs": [{"destination": "belegt.png"}]},
    ]})
    report = invoke(binary, "run", "--job", settings, code=1)
    assert [r["status"] for r in report["original_actions"]] == ["applied", "retained"]
    with Image.open(copies[0]) as im:
        assert im.width == 37
    assert copies[1].read_bytes() == data and (root / "belegt.png").read_bytes() == b"belegt"


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    for action in ("keep", "replace", "delete", "trash"):
        cases = [None] if action == "keep" else ["occupied", "larger", "invalid_plan", "missing_row"]
        if action in ("replace", "delete"):
            cases.append(None)
        if action == "replace":
            cases.append("replacement_larger")
        for failure in cases:
            with tempfile.TemporaryDirectory() as temp:
                check_recipe(binary, Path(temp), action, failure)
    with tempfile.TemporaryDirectory() as temp:
        check_invalid(binary, Path(temp))
    with tempfile.TemporaryDirectory() as temp:
        check_job(binary, Path(temp))
    print("Originale, Varianten und Teilfehler mit entbehrlichen Fotokopien geprüft.")
