"""Install or roll back the standalone MCP executable without changing client settings."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import stat
import tempfile


def default_dir():
    if os.name == "nt":
        return Path(os.environ["LOCALAPPDATA"]) / "FX Compress Convert" / "MCP"
    return Path.home() / ".local" / "bin"


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def replace(source, target, expected):
    with tempfile.NamedTemporaryFile(dir=target.parent, delete=False) as copy:
        tmp = Path(copy.name)
    try:
        shutil.copyfile(source, tmp)
        tmp.chmod(stat.S_IRUSR | stat.S_IWUSR | stat.S_IXUSR)
        if sha(tmp) != expected:
            raise ValueError("SHA-256 stimmt nicht mit der gewählten Datei überein")
        tmp.replace(target)
    finally:
        tmp.unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--directory", type=Path, default=default_dir())
    select = parser.add_mutually_exclusive_group(required=True)
    select.add_argument("--binary", type=Path)
    select.add_argument("--rollback", action="store_true")
    parser.add_argument("--sha256", help="Expected SHA-256 of the selected executable")
    args = parser.parse_args()
    directory = args.directory.absolute()
    directory.mkdir(parents=True, exist_ok=True)
    target = directory / ("compression-mcp.exe" if os.name == "nt" else "compression-mcp")
    previous = target.with_name(target.name + ".previous")
    if target.is_symlink() or previous.is_symlink():
        parser.error("Keine verknüpften Programmdateien verwenden")
    source = previous if args.rollback else args.binary
    if not source.is_file():
        parser.error(f"Programmdatei fehlt: {source}")
    expected = sha(source)
    if args.sha256 and args.sha256.lower() != expected:
        parser.error("SHA-256 stimmt nicht mit der gewählten Datei überein")
    if not target.exists() or sha(target) != expected:
        if target.exists() and not args.rollback:
            replace(target, previous, sha(target))
        replace(source, target, expected)
    print(f"{target}\nSHA-256 {sha(target)}")


if __name__ == "__main__":
    main()
