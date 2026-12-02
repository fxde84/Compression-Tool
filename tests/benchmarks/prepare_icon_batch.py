"""Reproduce the 1,000-icon Soft Pastell r002 benchmark from a local catalog."""

import argparse
import csv
import hashlib
import json
import struct
import tempfile
from collections import defaultdict
from pathlib import Path, PurePosixPath


MANIFEST = Path("06_entwicklung/auftraege/soft-pastell/button-radius-r002-export.csv")
SOURCE = PurePosixPath("03_export/soft-pastell/PNG-512")
COUNT = 1000
FINGERPRINT = "a234c1ddedc364704ea009ee05c53f44fb1386ec45d42ccf2f96fbcf01f745dd"


def select(catalog):
    groups = defaultdict(list)
    with (catalog / MANIFEST).open(encoding="utf-8-sig", newline="") as stream:
        for row in csv.DictReader(stream, delimiter=";"):
            relative = PurePosixPath(row["dateipfad"]).relative_to(SOURCE)
            if (len(relative.parts) != 2 or ".." in relative.parts or relative.suffix != ".png"
                    or "\\" in str(relative) or ":" in str(relative)):
                raise ValueError(f"Unexpected icon path: {relative}")
            groups[relative.parts[0]].append((relative.as_posix(), row["sha256"]))
    total = sum(map(len, groups.values()))
    if total != 1296:
        raise ValueError(f"Expected 1,296 r002 entries, found {total}")
    # Allocate whole seats first, then assign the remainder by category name on ties.
    quotas = {name: COUNT * len(items) // total for name, items in groups.items()}
    priority = sorted(groups, key=lambda name: (-(COUNT * len(groups[name]) % total), name))
    for name in priority[:COUNT - sum(quotas.values())]:
        quotas[name] += 1
    files = []
    for name, items in groups.items():
        ranked = sorted(items, key=lambda item: (hashlib.sha256(item[0].encode("utf-8")).digest(), item[0]))
        files.extend(ranked[:quotas[name]])
    return sorted(files)


def prepare(catalog, output):
    files = select(catalog)
    if len(files) != COUNT or len({digest for _, digest in files}) != COUNT:
        raise ValueError("Expected 1,000 distinct icon hashes")
    manifest = "".join(f"{digest}  {name}\n" for name, digest in files)
    fingerprint = hashlib.sha256(manifest.encode("utf-8")).hexdigest()
    if fingerprint != FINGERPRINT:
        raise ValueError(f"Unexpected r002 selection: {fingerprint}")
    if output.exists():
        raise FileExistsError(f"Choose a fresh output directory: {output}")
    output.parent.mkdir(exist_ok=True, parents=True)
    total_bytes = 0
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        staged = Path(temp) / "icons"
        for name, expected in files:
            data = (catalog / SOURCE / name).read_bytes()
            if hashlib.sha256(data).hexdigest() != expected:
                raise ValueError(f"Source SHA-256 mismatch: {name}")
            if (data[:16] != b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" or len(data) < 26
                    or struct.unpack_from(">IIBB", data, 16) != (512, 512, 8, 6)):
                raise ValueError(f"Expected a 512 x 512 RGBA8 PNG: {name}")
            dest = staged / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
            if hashlib.sha256(dest.read_bytes()).hexdigest() != expected:
                raise ValueError(f"Copied SHA-256 mismatch: {name}")
            total_bytes += len(data)
        staged.rename(output)
    print(json.dumps({"input_count": len(files), "input_bytes": total_bytes, "file_set_sha256": fingerprint}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("catalog", type=Path, help="Local Icon Katalog root containing the r002 manifest")
    parser.add_argument("output", type=Path, help="New directory for the 1,000 PNG inputs")
    args = parser.parse_args()
    prepare(args.catalog, args.output)
