"""Stage the checked Windows executable with its codec and desktop licenses."""
import json
import shutil
import subprocess
from pathlib import Path


desktop = Path(__file__).resolve().parent
root = desktop.parents[1]


def copy_notices(package, source, licenses):
    target = licenses / package
    for item in source.iterdir():
        if item.name.lower().startswith(("license", "licence", "copying", "notice", "copyright", "unlicense")):
            target.mkdir(parents=True, exist_ok=True)
            if item.is_dir():
                shutil.copytree(item, target / item.name, dirs_exist_ok=True)
            else:
                shutil.copy2(item, target / item.name)


def stage_desktop(release, codec_licenses, dest):
    licenses = dest / "licenses"
    shutil.copytree(codec_licenses, licenses, dirs_exist_ok=True)
    shutil.copy2(release / "compression-desktop.exe", dest)
    shutil.copyfile(root / "LICENSE", dest / "LICENSE")

    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version=1", "--locked", "--features", "compression-desktop/desktop",
         "--filter-platform", "x86_64-pc-windows-msvc"], cwd=root))
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    pending = [next(p["id"] for p in packages.values() if p["name"] == "compression-desktop")]
    visited = set()
    while pending:
        key = pending.pop()
        if key in visited:
            continue
        visited.add(key)
        p = packages[key]
        if p["source"]:
            copy_notices(f'{p["name"]}-{p["version"]}', Path(p["manifest_path"]).parent, licenses)
        pending.extend(dep["pkg"] for dep in nodes[key]["deps"]
                       if any(k["kind"] != "dev" for k in dep["dep_kinds"]))
    for name in ("@tauri-apps/api", "@tauri-apps/plugin-dialog", "@fontsource-variable/inter", "vite"):
        copy_notices(name.replace("/", "-"), desktop / "node_modules" / name, licenses)


if __name__ == "__main__":
    release = root / "target/release"
    stage_desktop(release, release / "licenses", root / "target/desktop-windows")
