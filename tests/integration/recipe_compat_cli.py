"""Compare historical recipe outputs with the preview, report and files on disk."""
import argparse
import hashlib
import json
import shutil
import tempfile
import time
import zipfile
from datetime import datetime, timezone
from pathlib import Path

from PIL import Image

from recipe_cli import recipe
from resize_cli import invoke, write_json


FIXTURES = Path(__file__).resolve().parents[1] / "fixtures/recipe-compat"


def timestamp(second):
    return datetime.fromtimestamp(second, timezone.utc).strftime("%Y-%m-%d_%H-%M-%S")


def names(rows, dest, source):
    result = []
    for row in rows:
        member = row.get("archive_member")
        if member is None:
            member = source.name + "/" + Path(row["source"]).relative_to(source).as_posix()
        result.append((member, Path(row["destination"]).relative_to(dest).as_posix()))
    return result


def compare(actual, expected, clock, start, end):
    if clock is None:
        assert actual == expected, (actual, expected)
        return
    # CLI runs use the real UTC clock. Only the recorded export timestamp may
    # vary, and the same observed second must explain every output in a run.
    for second in range(start, end + 1):
        if actual == [(m, path.replace(clock, timestamp(second))) for m, path in expected]:
            return
    raise AssertionError((actual, expected, start, end))


def exported(report, dest, source):
    assert report["status"] == "completed" and all(row["verified"] for row in report["outputs"])
    written = names([row["plan"] for row in report["outputs"]], dest, source)
    files = sorted(p.relative_to(dest).as_posix() for p in dest.rglob("*") if p.is_file())
    assert files == sorted(path for _, path in written), files
    for name in files:
        with Image.open(dest / name) as picture:
            picture.verify()
    return written


def exercise(binary, settings, source, work, expected, clock):
    dest = work / "Geplant"
    start = int(time.time())
    plan = recipe(binary, "plan", settings, source, dest)
    end = int(time.time())
    preview = names([row for group in plan["inputs"] for row in group["outputs"]], dest, source)
    compare(preview, expected, clock, start, end)
    assert not dest.exists()
    work.mkdir(parents=True)
    saved = work / "Plan.json"
    write_json(saved, plan)
    assert exported(invoke(binary, "run", "--plan", saved), dest, source) == preview

    direct = work / "Direkt"
    start = int(time.time())
    report = recipe(binary, "run", settings, source, direct)
    end = int(time.time())
    compare(exported(report, direct, source), expected, clock, start, end)


def check(binary, history_dir):
    baseline = json.loads((FIXTURES / "referenz.json").read_bytes())
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        archive = root / "Sommerreise.zip"
        shutil.copyfile(FIXTURES / archive.name, archive)
        assert hashlib.sha256(archive.read_bytes()).hexdigest() == baseline["archive_sha256"]
        with zipfile.ZipFile(archive) as photos:
            photos.extractall(root)

        original = FIXTURES / "fotonamen.json"
        original_bytes = original.read_bytes()
        edited = json.loads(original_bytes)
        edited["name"] = edited["name"].replace("{capture_date}", "{size_bytes}_{capture_date}")
        copy = root / "Rezeptkopie.json"
        write_json(copy, edited)
        for key, case in baseline["cases"].items():
            settings = copy if key == "foto-mit-groesse" else FIXTURES / (key + ".json")
            expected = [(m, p) for m, paths in case["paths"].items() for p in paths]
            clock = timestamp(baseline["export_unix_seconds"]) if key == "masse-uhr" else None
            programs = [binary]
            if history_dir:
                programs.append(history_dir / case["revision"][:7] / binary.name)
            # Only the ZIP carries the historical filesystem creation/access dates.
            sources = [archive] if key == "dateiangaben" else [archive, archive.with_suffix("")]
            for i, program in enumerate(programs):
                for source in sources:
                    work = root / "Ergebnisse" / key / str(i) / ("ZIP" if source == archive else "Ordner")
                    exercise(program, settings, source, work, expected, clock)
        assert original.read_bytes() == original_bytes


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--history-dir", type=Path, help="Optional official binaries under <first seven commit digits>/")
    args = parser.parse_args()
    check(args.binary.resolve(), args.history_dir.resolve() if args.history_dir else None)
    print("Historische Rezeptnamen in Vorschau, gespeichertem Plan und direktem Export bestätigt.")
