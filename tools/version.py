"""Resolve the build version or change the shared release target (Python 3.11+)."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = Path("apps/desktop")
PACKAGES = {"compression-core", "compression-desktop", "compression-mcp", "compression-tool"}
NUMBER = r"(?:0|[1-9][0-9]*)"
TARGET = rf"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-(?:dev|rc)\.1)?"
VERSION_LINE = r'^version = "([^"]+)"$'


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, encoding="utf-8").strip()


def target(manifest):
    version = tomllib.loads(manifest)["workspace"]["package"]["version"]
    if not re.fullmatch(TARGET, version) or re.findall(VERSION_LINE, manifest, re.M) != [version]:
        raise ValueError("Expected a workspace version like 0.2.0-dev.1, 0.2.0-rc.1 or 0.2.0")
    return version


def advance(seed, steps):
    base, _, stage = seed.partition("-")
    if stage:
        return f"{base}-{stage.split('.')[0]}.{steps + 1}"
    if not steps:
        return base
    major, minor, patch = base.split(".")
    return f"{major}.{minor}.{int(patch) + 1}-dev.{steps}"


def resolve(seed, ref="HEAD"):
    # A merge or squash adds exactly one first-parent commit, regardless of branch length.
    start = git("log", "--first-parent", "-1", "--format=%H",
                f'-Sversion = "{seed}"', ref, "--", "Cargo.toml")
    if not start:
        raise ValueError(f"Cannot find the start of {seed}")
    steps = int(git("rev-list", "--first-parent", "--count", f"{start}..{ref}"))
    return advance(seed, steps)


def validate_transition(old, new):
    def order(version):
        base, _, stage = version.partition("-")
        return (*map(int, base.split(".")), {"dev": 0, "rc": 1, "": 2}[stage.split(".")[0]])

    if order(new) <= order(old):
        raise ValueError(f"Version must advance from {old} to a new stage or target, got {new}")


def manifests(seed, new):
    """Validate all copies before writing. Preserve formatting and dependency versions."""
    files = {}

    def replace(path, pattern, count=1):
        content = (ROOT / path).read_text(encoding="utf-8")
        updated, matches = re.subn(pattern, lambda m: m[1] + new + '"', content, flags=re.M)
        if matches != count:
            raise ValueError(f"{path}: expected {count} version field(s) matching {seed}")
        files[path] = updated

    literal = re.escape(seed) + '"'
    replace("Cargo.toml", r'^(version = ")' + literal + '$')
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    packages = [p for p in lock["package"] if "source" not in p]
    if {p["name"] for p in packages} != PACKAGES or any(p["version"] != seed for p in packages):
        raise ValueError(f"Cargo.lock: inconsistent workspace packages for {seed}")
    names = "|".join(sorted(PACKAGES))
    replace("Cargo.lock", rf'^(name = "(?:{names})"\nversion = ")' + literal + '$', len(PACKAGES))
    for member in tomllib.loads(files["Cargo.toml"])["workspace"]["members"]:
        path = ROOT / member / "Cargo.toml"
        if tomllib.loads(path.read_text(encoding="utf-8"))["package"]["version"] != {"workspace": True}:
            raise ValueError(f"{member} must inherit the workspace version")

    for name in ("package.json", "package-lock.json", "src-tauri/tauri.conf.json"):
        path = DESKTOP / name
        data = json.loads((ROOT / path).read_text(encoding="utf-8"))
        if data["version"] != seed or (name == "package-lock.json" and data["packages"][""]["version"] != seed):
            raise ValueError(f"{path}: expected {seed}")
        replace(path, r'^(  "version": ")' + literal)
        if name == "package-lock.json":
            pattern = r'(^    "": \{\n(?:      .*\n)*?      "version": ")' + literal
            files[path], count = re.subn(pattern, lambda m: m[1] + new + '"', files[path], flags=re.M)
            if count != 1:
                raise ValueError(f"{path}: missing root package version")
    return files


def watch_git():
    branch = git("rev-parse", "--symbolic-full-name", "HEAD")
    for name in sorted({"HEAD", branch, "logs/HEAD", "packed-refs", "shallow"}):
        path = Path(git("rev-parse", "--path-format=absolute", "--git-path", name))
        if path.is_file():
            print(f"cargo:rerun-if-changed={path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--set", metavar="VERSION", help="set a new target or stage in all manifests")
    mode.add_argument("--check", action="store_true", help="check the version and complete Git history")
    mode.add_argument("--cargo", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    seed = target((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    new = args.set or seed
    if not re.fullmatch(TARGET, new):
        parser.error("Use X.Y.Z-dev.1, X.Y.Z-rc.1 or X.Y.Z")
    files = manifests(seed, new)

    checkout = (ROOT / ".git").exists()
    if args.cargo and checkout:
        sys.stdout.reconfigure(encoding="utf-8")
        watch_git()
    if not checkout or git("rev-parse", "--is-shallow-repository") == "true":
        if args.check or args.set:
            parser.error("A complete Git checkout is required for numbered builds")
        version = seed.split("-")[0] + "-dev.0+local"
    else:
        committed = target(git("show", "HEAD:Cargo.toml"))
        if seed != committed:
            validate_transition(resolve(committed), seed)
            version = seed
        else:
            version = resolve(seed)
            if args.check and git("log", "-1", "--format=%P"):
                previous = target(git("show", "HEAD^1:Cargo.toml"))
                if previous != seed:
                    validate_transition(resolve(previous, "HEAD^1"), seed)
        if args.set:
            validate_transition(version, new)
            for path, content in files.items():
                (ROOT / path).write_text(content, encoding="utf-8", newline="\n")
            version = new

    if args.cargo:
        print(f"cargo:rustc-env=FX_VERSION={version}")
        print(f"cargo:version={version}")
    else:
        print(version)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"Version check failed: {error}")
