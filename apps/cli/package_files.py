"""Collect the CLI documentation and bundled codec notices for local and CI packages."""
import argparse
import json
import shutil
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--release-dir", type=Path, default=Path("target/release"))
release = parser.parse_args().release_dir
notices = release / "licenses"

for relative in (
    Path("LICENSE"), Path("tools/install_mcp.py"),
    Path("docs/mcp.md"), Path("docs/en/mcp.md"),
    Path("docs/mcp-bericht-comic-look.md"), Path("docs/rgba-stapel.md"),
    *sorted(Path("examples").glob("icon-katalog*.json")),
):
    dest = release / relative
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(relative, dest)
packages = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version=1", "--locked"]))["packages"]
roots = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
for name in ("rmcp", "rmcp-macros", "schemars", "schemars_derive", "tokio", "tokio-macros",
             "tokio-util", "pastey", "serde_derive_internals", "unicode-general-category",
             "unicode-normalization", "tracing", "tracing-attributes", "tracing-core",
             "futures", "futures-channel", "futures-core", "futures-executor", "futures-io",
             "futures-macro", "futures-sink", "futures-task", "futures-util"):
    dest = notices / name
    for file in roots[name].iterdir():
        if file.is_file() and file.name.lower().startswith(("license", "copying", "notice")):
            dest.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(file, dest / file.name)
shutil.copytree("licenses/heifer", notices / "heifer", dirs_exist_ok=True)
shutil.copytree("licenses/gamut", notices / "gamut", dirs_exist_ok=True)
dest = notices / "zopfli"
dest.mkdir(parents=True, exist_ok=True)
shutil.copyfile(roots["zopfli"] / "COPYING", dest / "COPYING")
native = roots["jpegxl-src"] / "libjxl"
for sub in ("", "third_party/brotli", "third_party/highway", "third_party/skcms"):
    dest = notices / "libjxl" / sub
    dest.mkdir(parents=True, exist_ok=True)
    for name in ("LICENSE", "LICENSE-BSD3", "PATENTS", "AUTHORS"):
        if (native / sub / name).is_file():
            shutil.copyfile(native / sub / name, dest / name)
for pkg in roots:
    if pkg.startswith("jxl-") or pkg in ("bitstream-io", "no_std_io2", "brotli-decompressor", "alloc-no-stdlib", "alloc-stdlib"):
        dest = notices / pkg
        dest.mkdir(parents=True, exist_ok=True)
        for source in roots[pkg].glob("LICENSE*"):
            if source.is_file():
                shutil.copyfile(source, dest / source.name)
for package, native in (("libavif-sys", "libavif"), ("libaom-sys", "vendor")):
    dest = notices / package
    dest.mkdir(parents=True, exist_ok=True)
    for name in ("LICENSE", "PATENTS"):
        source = roots[package] / native / name
        if source.is_file():
            shutil.copyfile(source, dest / name)
for package in ("gif", "color_quant", "tiff", "weezl", "half", "zerocopy", "zerocopy-derive", "crunchy", "quick-error",
                  "zip", "time", "time-core", "deranged", "num-conv", "powerfmt", "constant_time_eq", "typed-path", "zeroize", "zeroize_derive",
                  "trash", "same-file", "winapi-util", "scopeguard", "percent-encoding", "urlencoding", "jiff", "jiff-core", "jiff-static",
                  "portable-atomic", "portable-atomic-util", "windows", "windows-collections", "windows-core", "windows-future", "windows-implement",
                  "windows-interface", "windows-numerics", "windows-result", "windows-strings", "windows-threading"):
    dest = notices / package
    for license_file in roots[package].glob("[Ll][Ii][Cc][Ee][Nn][Ss][Ee]*"):
        if license_file.is_file():
            dest.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(license_file, dest / license_file.name)
dest = notices / "lcms2"
dest.mkdir(parents=True, exist_ok=True)
shutil.copyfile(roots["lcms2"] / "LICENSE", dest / "rust-lcms2-LICENSE")
shutil.copyfile(roots["lcms2-sys"] / "vendor/LICENSE", dest / "LittleCMS-LICENSE")
dest = notices / "md5"
dest.mkdir(parents=True, exist_ok=True)
shutil.copyfile(roots["md5"] / "LICENSE.md", dest / "LICENSE.md")
native = roots["turbojpeg-sys"] / "libjpeg-turbo"
dest = notices / "jpeg"
dest.mkdir(parents=True, exist_ok=True)
for name in ("LICENSE.md", "README.ijg"):
    shutil.copyfile(native / name, dest / name)
shutil.copyfile(roots["turbojpeg"] / "LICENSE", dest / "rust-turbojpeg-LICENSE")
(dest / "NOTICE.txt").write_text("This software is based in part on the work of the Independent JPEG Group.\n", encoding="utf-8")
dest = notices / "webp"
dest.mkdir(parents=True, exist_ok=True)
native = roots["libwebp-sys"] / "vendor"
for name in ("COPYING", "PATENTS"):
    shutil.copyfile(native / name, dest / name)
for package in ("webp", "libwebp-sys"):
    for path in roots[package].glob("LICENSE*"):
        if path.is_file():
            shutil.copyfile(path, dest / f"{package}-{path.name}")
for package in ("fast_image_resize", "ctrlc", "nix", "roxmltree", "oxiri",
                "kamadak-exif", "mutate_once", "mp4ameta"):
    dest = notices / package
    dest.mkdir(parents=True, exist_ok=True)
    names = ("LICENSE",) if package in ("nix", "kamadak-exif", "mutate_once") else ("LICENSE-APACHE", "LICENSE-MIT")
    for name in names:
        shutil.copyfile(roots[package] / name, dest / name)
