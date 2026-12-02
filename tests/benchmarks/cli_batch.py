"""Measure a release CLI folder export on Windows or Linux using Python 3.11+."""

import argparse
from collections import Counter
import ctypes
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def windows_peak_bytes(process):
    from ctypes import wintypes

    class ProcessMemoryCounters(ctypes.Structure):
        _fields_ = [
            ("cb", wintypes.DWORD),
            ("PageFaultCount", wintypes.DWORD),
            ("PeakWorkingSetSize", ctypes.c_size_t),
            ("WorkingSetSize", ctypes.c_size_t),
            ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
            ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
            ("PagefileUsage", ctypes.c_size_t),
            ("PeakPagefileUsage", ctypes.c_size_t),
        ]

    query = ctypes.WinDLL("kernel32", use_last_error=True).K32GetProcessMemoryInfo
    query.argtypes = [wintypes.HANDLE, ctypes.POINTER(ProcessMemoryCounters), wintypes.DWORD]
    query.restype = wintypes.BOOL
    counters = ProcessMemoryCounters()
    counters.cb = ctypes.sizeof(counters)
    # CPython retains the Windows process handle until the Popen object is released.
    if not query(int(process._handle), ctypes.byref(counters), counters.cb):
        raise ctypes.WinError(ctypes.get_last_error())
    return counters.PeakWorkingSetSize


def measure(command, run_dir):
    report_path = run_dir / "cli-report.json"
    stderr_path = run_dir / "stderr.log"
    with report_path.open("xb") as report, stderr_path.open("xb") as errors:
        start = time.perf_counter()
        with subprocess.Popen(command, stdout=report, stderr=errors) as process:
            if os.name == "nt":
                process.wait()
                elapsed = time.perf_counter() - start
                peak = windows_peak_bytes(process)
                counter = "PeakWorkingSetSize"
            else:
                _, status, usage = os.wait4(process.pid, 0)
                elapsed = time.perf_counter() - start
                process.returncode = os.waitstatus_to_exitcode(status)
                peak = usage.ru_maxrss * 1024  # Linux reports KiB.
                counter = "ru_maxrss"
            if process.returncode:
                raise RuntimeError(f"CLI exit code {process.returncode}. See {stderr_path} and {report_path}.")
    if peak <= 0:
        raise RuntimeError(f"Invalid {counter}: {peak}")
    return elapsed, peak, counter


def verify(report, export, expected_inputs, outputs_per_input):
    if report["status"] != "completed":
        raise ValueError(f"Job status: {report['status']}")
    sources = Counter()
    destinations = set()
    source_hashes = set()
    for row in report["outputs"]:
        plan = row["plan"]
        destination = Path(plan["destination"])
        if destination in destinations or not destination.is_relative_to(export):
            raise ValueError(f"Unexpected destination: {destination}")
        if not row.get("verified") or destination.stat().st_size != row["output_bytes"]:
            raise ValueError(f"Unverified or incomplete output: {destination}")
        destinations.add(destination)
        sources[Path(plan["source"])] += 1
        source_hashes.add(plan["source_sha256"])
    if len(sources) != expected_inputs or set(sources.values()) != {outputs_per_input}:
        raise ValueError(f"Unexpected batch counts: {len(sources)} sources, {len(destinations)} outputs")
    batch_digest = hashlib.sha256()
    relative_paths = sorted(path.relative_to(export).as_posix() for path in destinations)
    for name in relative_paths:
        batch_digest.update(name.encode("utf-8") + b"\0")
        with (export / name).open("rb") as stream:
            batch_digest.update(hashlib.file_digest(stream, "sha256").digest())
    return len(sources), len(destinations), len(source_hashes), batch_digest.hexdigest()


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("cli", "recipe", "input", "run-dir"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--expected-inputs", type=int, required=True)
    parser.add_argument("--outputs-per-input", type=int, required=True)
    parser.add_argument("--threads", type=int, help="Upper bound on batch threads")
    parser.add_argument("--ram-mib", type=int, help="Memory budget for the batch in MiB")
    parser.add_argument("--expected-output-sha256", help="Require the same paths and bytes as a reference run")
    args = parser.parse_args()
    if os.name != "nt" and sys.platform != "linux":
        parser.error("Use CPython on Windows or Linux.")
    if args.expected_inputs < 1 or args.outputs_per_input < 1:
        parser.error("Expected counts must be positive.")
    source = args.input.resolve(strict=True)
    run_dir = args.run_dir.resolve()
    if not source.is_dir() or run_dir.is_relative_to(source):
        parser.error("Choose an input folder and a fresh run directory outside it.")
    cli = args.cli.resolve(strict=True)
    recipe = args.recipe.resolve(strict=True)
    run_dir.mkdir(parents=True, exist_ok=False)
    export = run_dir / "export"
    command = [cli, "run", "--recipe", recipe, "--input", source, "--output", export]
    for flag, limit in [("--threads", args.threads), ("--ram-mib", args.ram_mib)]:
        if limit is not None:
            command.extend([flag, str(limit)])
    elapsed, peak, counter = measure(command, run_dir)
    with (run_dir / "cli-report.json").open(encoding="utf-8") as stream:
        report = json.load(stream)
    inputs, outputs, unique, output_digest = verify(report, export, args.expected_inputs, args.outputs_per_input)
    if args.expected_output_sha256 and output_digest != args.expected_output_sha256.lower():
        raise ValueError(f"Different export set: expected {args.expected_output_sha256}, got {output_digest}")
    result = {
        "inputs": inputs,
        "distinct_source_sha256_count": unique,
        "verified_outputs": outputs,
        "output_set_sha256": output_digest,
        "elapsed_seconds": elapsed,
        "input_images_per_second": inputs / elapsed,
        "outputs_per_second": outputs / elapsed,
        "peak_resident_bytes": peak,
        "peak_resident_mib": peak / 1024**2,
        "peak_counter": counter,
        "input_bytes": report["size_totals"]["input_bytes"],
        "output_bytes": report["size_totals"]["output_bytes"],
        "cli_sha256": sha256(cli),
        "recipe_sha256": sha256(recipe),
    }
    if "performance" in report:
        result["performance"] = report["performance"]
    summary = json.dumps(result, indent=2)
    (run_dir / "metrics.json").write_text(summary + "\n", encoding="utf-8")
    print(summary)


if __name__ == "__main__":
    main()
