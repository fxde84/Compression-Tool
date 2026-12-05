"""Measure actual newline-delimited STDIO responses for a large finished job.

python tests/benchmarks/mcp_report_transport.py SERVER [--images 1352] [--json metrics.json]
Uses isolated temporary roots, synthetic RGBA images and a Python MCP client.
"""
import argparse
import hashlib
import json
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "integration"))
from mcp_client import McpClient


def compact_size(value):
    return len(json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode("utf-8"))


def make_fixture(root, count):
    source = root / "source"
    output = root / "output"
    output.mkdir()
    group = source / "Comic-Look" / "icons"
    group.mkdir(parents=True)
    sample = group / "symbol-0000.png"
    Image.new("RGBA", (32, 32), (65, 102, 122, 200)).save(sample)
    png = sample.read_bytes()
    for i in range(1, count):
        (group / f"symbol-{i:04d}.png").write_bytes(png)
    return source, output


def run(server, count, timeout):
    with server.open("rb") as stream:
        fingerprint = hashlib.file_digest(stream, "sha256").hexdigest()
    measurements = {"server_sha256": fingerprint, "images": count, "expected_rows": count * 4}

    def observe(method, params, wire_bytes, response):
        if method != "tools/call" or params["name"] not in ("plan_job", "get_report"):
            return
        result = response.get("result", {})
        data = result.get("structuredContent", {})
        content = result.get("content", [])
        sizes = {
            "stdout_bytes_including_line_ending": wire_bytes,
            "structured_compact_json_bytes": compact_size(data),
            "text_unescaped_utf8_bytes": sum(len(x["text"].encode("utf-8")) for x in content
                                            if x["type"] == "text"),
        }
        if params["arguments"].get("view") == "page":
            pages = measurements.setdefault("pages", {"count": 0, "max_stdout_bytes": 0})
            pages["count"] += 1
            pages["max_stdout_bytes"] = max(pages["max_stdout_bytes"], wire_bytes)
        else:
            measurements[params["name"]] = sizes

    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        source, output = make_fixture(root, count)
        recipe = {"schema_version": 1, "outputs": [
            {"folder": "Master-32", "preset": "fast_rgba"},
            *[{"folder": f"PNG-{size}", "preset": "fast_rgba", "format": "png",
               "resize": {"size": {"mode": "width", "width": size}, "resampling": "smooth"}}
              for size in (24, 16, 8)],
        ]}
        stderr_file = root / "server.stderr"
        with stderr_file.open("wb") as errors:
            client = McpClient([server, "--source-root", source, "--output-root", output],
                               timeout=timeout, stderr=errors, observe_response=observe)
            try:
                with client:
                    measurements["version"] = client.initialized["serverInfo"]
                    plan = client.call("plan_job", {"recipe": recipe, "input": "Comic-Look", "output": "lieferung"})
                    job = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
                    del plan
                    until = time.monotonic() + timeout
                    while True:
                        state = client.call("get_job_status", {"job_id": job})
                        if state["status"] not in ("running", "cancelling"):
                            break
                        if time.monotonic() >= until:
                            raise TimeoutError("Job did not finish in time")
                        time.sleep(0.25)
                    assert state["status"] == "completed" and state["completed_outputs"] == count * 4, state
                    measurements["completed_outputs"] = state["completed_outputs"]
                    result = None
                    try:
                        result = client.call("get_report", {"job_id": job})
                        if "report" in result:
                            rows = result["report"]["outputs"]
                            assert len(rows) == count * 4 and all(row["verified"] for row in rows)
                            measurements["inline_rows"] = len(rows)
                    except (TimeoutError, RuntimeError, OSError) as exc:
                        measurements["get_report_error"] = str(exc)
                    try:
                        after = client.call("get_job_status", {"job_id": job})
                        measurements["status_after_get_report"] = after["status"]
                        measurements["status_after_get_report_bytes"] = client.last_response_bytes
                    except (TimeoutError, RuntimeError, OSError) as exc:
                        measurements["status_after_get_report_error"] = str(exc)
                    if result is not None and "report" not in result:
                        check_paged_report(client, job, output, result, count * 4, measurements)
            except (TimeoutError, RuntimeError, OSError) as exc:
                measurements["transport_error"] = str(exc)
            finally:
                process = getattr(client, "process", None)
                measurements["process_exit_code"] = process.returncode if process else None
        stderr = stderr_file.read_bytes()
        measurements.update(stderr_bytes=len(stderr), stderr=stderr.decode("utf-8", "replace"))
    return measurements


def check_paged_report(client, job, output, result, expected_rows, measurements):
    assert result["mode"] == "summary" and result["summary"]["total_outputs"] == expected_rows
    pointer = result["report_file"]
    path = (output / pointer["path"]).resolve()
    assert path.is_relative_to(output.resolve())
    contents = path.read_bytes()
    digest = hashlib.sha256(contents).hexdigest()
    assert len(contents) == pointer["bytes"] and digest == pointer["sha256"]
    rows = json.loads(contents)["outputs"]
    assert len(rows) == expected_rows and all(row["verified"] for row in rows)
    measurements["stored_report_bytes"] = len(contents)
    measurements["stored_report_sha256"] = digest
    offset = 0
    while True:
        page = client.call("get_report", {"job_id": job, "view": "page", "limit": 100, "offset": offset})
        assert page["mode"] == "page" and page["offset"] == offset
        end = offset + len(page["outputs"])
        assert offset < end <= len(rows) and rows[offset:end] == page["outputs"]
        if page["next_offset"] is None:
            assert end == expected_rows
            measurements["paged_rows"] = end
            break
        assert page["next_offset"] == end
        offset = end
    status = client.call("get_job_status", {"job_id": job})
    assert status["status"] == "completed" and status["completed_outputs"] == expected_rows
    measurements["status_after_pages"] = status["status"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path)
    parser.add_argument("--images", type=int, default=1352)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if args.images < 1 or args.timeout < 1:
        parser.error("--images and --timeout must be positive")
    metrics = run(args.server.resolve(), args.images, args.timeout)
    encoded = json.dumps(metrics, ensure_ascii=False, indent=2)
    print(encoded, flush=True)
    if args.json:
        args.json.write_text(encoded + "\n", encoding="utf-8")
    sys.exit(0 if metrics.get("status_after_get_report") == "completed"
             and metrics["process_exit_code"] == 0 and "get_report_error" not in metrics else 1)
