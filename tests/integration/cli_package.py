"""Verify the extracted CLI/MCP artifact against its build and locked dependencies."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[2]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def compare(original, packaged):
    if not original.stat().st_size or digest(original) != digest(packaged):
        raise ValueError(f"Package file differs from {original}: {packaged}")


def check(package):
    suffix = ".exe" if os.name == "nt" else ""
    for binary in ("compression-tool", "compression-mcp"):
        compare(ROOT / "target/release" / (binary + suffix), package / (binary + suffix))
    for relative in (
        "LICENSE", "tools/install_mcp.py", "docs/mcp.md", "docs/en/mcp.md",
        "docs/mcp-bericht-comic-look.md", "docs/rgba-stapel.md",
    ):
        compare(ROOT / relative, package / relative)
    for recipe in (ROOT / "examples").glob("icon-katalog*.json"):
        compare(recipe, package / "examples" / recipe.name)

    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version=1"], cwd=ROOT))
    crates = {p["name"]: Path(p["manifest_path"]).parent for p in metadata["packages"]}
    for crate, filename in (
        ("kamadak-exif", "LICENSE"), ("mutate_once", "LICENSE"),
        ("mp4ameta", "LICENSE-APACHE"), ("mp4ameta", "LICENSE-MIT"),
    ):
        compare(crates[crate] / filename, package / "licenses" / crate / filename)

    server = package / ("compression-mcp" + suffix)
    with tempfile.TemporaryDirectory() as temp:
        subprocess.run(
            [sys.executable, "tools/install_mcp.py", "--directory", temp,
             "--binary", server.name, "--sha256", digest(server)],
            cwd=package, check=True,
        )
        compare(server, Path(temp) / server.name)
    print("CLI/MCP package files and standalone installation verified.")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve())
