"""Exercise Comic Look's 5,408 report rows over one real MCP STDIO session."""
import hashlib
import io
import json
import sys
import tempfile
import time
import zipfile
from pathlib import Path

from PIL import Image

from mcp_client import McpClient


COUNT = 1352
SIZES = (16, 12, 8, 4)
TOTAL = COUNT * len(SIZES)


def prepare(source, output):
    buffer = io.BytesIO()
    Image.new("RGBA", (16, 16), (198, 111, 54, 220)).save(buffer, "PNG")
    png = buffer.getvalue()
    names = [f"motiv-{i:04d}.png" for i in range(COUNT)]
    with zipfile.ZipFile(source / "Serie.zip", "w", zipfile.ZIP_DEFLATED) as z:
        for name in names:
            z.writestr(name, png)
    existing = output / "Lieferung" / "16"
    existing.mkdir(parents=True)
    for name in names[:13]:
        (existing / name).write_bytes(png)
    return {"schema_version": 1, "outputs": [
        {"folder": str(size), "format": "png", "preset": "fast_rgba",
         "resize": {"size": {"mode": "width", "width": size}, "resampling": "smooth"}}
        for size in SIZES
    ]}


def expect_tool_error(client, job, **options):
    try:
        client.call("get_report", {"job_id": job, **options})
    except RuntimeError as err:
        assert "stdout closed" not in str(err), err
        return
    raise AssertionError(f"get_report unexpectedly accepted {options}")


def wait_for_report(client, job):
    deadline = time.monotonic() + 180
    while time.monotonic() < deadline:
        status = client.call("get_job_status", {"job_id": job})
        if status["status"] not in ("running", "cancelling"):
            return status
        time.sleep(0.1)
    raise AssertionError("MCP job did not finish in time")


def check(server, root):
    source, output = root / "Quelle", root / "Export"
    source.mkdir()
    output.mkdir()
    recipe = prepare(source, output)
    argv = [server, "--source-root", source, "--output-root", output]
    with McpClient(argv, timeout=180) as client:
        plan = client.call("plan_job", {"recipe": recipe, "input": "Serie.zip", "output": "Lieferung"})
        assert plan["workload"]["total_outputs"] == TOTAL
        assert plan["workload"]["existing_outputs"] == 13
        plan_id = plan["plan_id"]
        del plan
        job = client.call("run_job", {"plan_id": plan_id})["job_id"]
        status = wait_for_report(client, job)
        assert status["status"] == "completed" and status["completed_outputs"] == TOTAL
        default = client.call("get_report", {"job_id": job})
        summary_bytes = client.last_response_bytes
        assert default["mode"] == "summary" and "report" not in default and "outputs" not in default
        assert summary_bytes < 16 * 1024, summary_bytes
        summary = default["summary"]
        assert (summary["total_outputs"], summary["written"], summary["skipped"]) == (TOTAL, TOTAL - 13, 13)
        artifact = default["report_file"]
        assert status["report_file"] == artifact
        file = output / artifact["path"]
        assert file.resolve().is_relative_to(output.resolve()) and not file.is_relative_to(output / "Lieferung")
        raw = file.read_bytes()
        assert len(raw) == artifact["bytes"] and hashlib.sha256(raw).hexdigest() == artifact["sha256"]
        report = json.loads(raw)
        assert report["status"] == "completed" and len(report["outputs"]) == TOTAL

        # A rejected request must leave both the connection and the finished job usable.
        expect_tool_error(client, job, view="page", limit=0)
        expect_tool_error(client, job, view="page", offset=TOTAL + 1)
        assert client.call("get_job_status", {"job_id": job}) == status
        offset, largest, pages = 0, 0, 0
        while offset < TOTAL:
            page = client.call("get_report", {"job_id": job, "view": "page", "offset": offset, "limit": 100})
            largest = max(largest, client.last_response_bytes)
            rows = page["outputs"]
            assert page["mode"] == "page" and page["offset"] == offset and 0 < len(rows) <= 100
            assert rows == report["outputs"][offset:offset + len(rows)]
            offset += len(rows)
            assert page["next_offset"] == (offset if offset < TOTAL else None)
            pages += 1
        assert largest < 512 * 1024, largest
        assert client.call("get_job_status", {"job_id": job}) == status
    with McpClient(argv) as fresh:
        assert fresh.call("get_capabilities", {})
        assert hashlib.sha256(file.read_bytes()).hexdigest() == artifact["sha256"]
    print(f"{TOTAL} rows, {pages} pages. STDIO summary {summary_bytes} B, largest page {largest} B, "
          f"native report {len(raw)} B. Status and SHA-256 verified.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        check(Path(sys.argv[1]).resolve(), Path(temp))
