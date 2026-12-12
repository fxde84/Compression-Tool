"""MCP image plan paging, access probes, interruption, recovery and grant checks."""
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import time

from PIL import Image

from mcp_client import McpClient
from mcp_jobs import finished


def reject(client, tool, args, message=None):
    reply = client.request("tools/call", {"name": tool, "arguments": args})
    assert reply["isError"], str(reply)[:300]
    if message:
        assert message in reply["structuredContent"]["message"], str(reply)[:300]
    return reply["structuredContent"]


def stamp(path):
    return path.stat().st_mtime_ns, hashlib.sha256(path.read_bytes()).hexdigest()


def access_checks(server, root):
    src, dest = root/"missing", root/"destination"
    dest.mkdir()
    cmd = [server, "--source-root", src, "--output-root", dest]
    def startup_failure(label):
        result = subprocess.run(cmd, input=b"", capture_output=True, timeout=15)
        assert result.returncode and label in result.stderr.decode(), result.stderr
    startup_failure("--source-root")
    src.mkdir()
    with McpClient(cmd) as client:
        assert client.call("check_access", {}) == {"source_readable": True, "output_writable": True}
    assert not list(dest.iterdir()) and not list(src.iterdir())

    def restrict(path, permission):
        if os.name == "nt":
            user = subprocess.check_output(["whoami"], text=True).strip()
            subprocess.run(["icacls", path, "/deny", f"{user}:({permission})"], check=True, capture_output=True)
            return lambda: subprocess.run(["icacls", path, "/remove:d", user], check=True, capture_output=True)
        mode = stat.S_IMODE(path.stat().st_mode)
        path.chmod(0 if permission == "RD" else 0o500)
        return lambda: path.chmod(mode)

    if os.name == "nt" or os.geteuid() != 0:
        undo = restrict(src, "RD")
        try:
            startup_failure("--source-root")
        finally:
            undo()
        Image.new("RGB", (4, 4), "red").save(src/"x.png")
        undo = restrict(dest, "WD")
        try:
            with McpClient(cmd) as client:
                reject(client, "check_access", {}, "--output-root")
                job = client.call("plan_job", {"recipe": {"schema_version": 1, "outputs": [{}]},
                                               "input": ".", "output": "result"})
                reject(client, "run_job", {"plan_id": job["plan_id"]}, "--output-root")
        finally:
            undo()
        assert not list(dest.iterdir())


def installation(server, root):
    directory = root / "installation"
    directory.mkdir()
    target = directory / server.name
    target.write_bytes(b"old")
    settings = directory / "settings.json"
    settings.write_bytes(b"{}")
    installer = Path(__file__).resolve().parents[2] / "tools" / "install_mcp.py"
    cmd = [sys.executable, installer, "--directory", directory]
    update = cmd + ["--binary", server, "--sha256"]
    assert subprocess.run(update + ["0" * 64], capture_output=True).returncode
    assert target.read_bytes() == b"old"
    for _ in range(2):
        subprocess.run(update + [stamp(server)[1]], check=True, capture_output=True)
        assert stamp(target)[1] == stamp(server)[1]
    subprocess.run(cmd + ["--rollback"], check=True, capture_output=True)
    assert target.read_bytes() == b"old" and settings.read_bytes() == b"{}"


def omitted_sources(cmd, request, path):
    options = json.loads(json.dumps(request))
    options["output"] = "conditional"
    options["recipe"]["outputs"] = [
        {"folder": "selected", "copy_original": True, "when": {"min_width": 32}}]
    original = path.read_bytes()
    try:
        Image.new("RGB", (4, 4), "red").save(path, compress_level=0)
        size = path.stat().st_size
        with McpClient(cmd) as client:
            plan = client.call("plan_job", options)
            assert plan["total_inputs"] == 150 and plan["workload"]["omitted_variants"] == 1
            job = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
            assert finished(client, job)["status"] == "completed"
            Image.new("RGB", (4, 4), "blue").save(path, compress_level=0)
            assert path.stat().st_size == size
            reject(client, "plan_job", dict(options, resume_job_id=job), "Konflikt")
    finally:
        path.write_bytes(original)


def disconnect(cmd, request):
    mixed = json.loads(json.dumps(request))
    mixed["recipe"]["outputs"][1]["when"] = {"min_width": 4000}
    mixed["output"] = "disconnect"
    with McpClient(cmd) as client:
        plan = client.call("plan_job", mixed)
        assert plan["total_rows"] == 300
        page = client.call("get_plan_page", {"plan_id": plan["plan_id"], "offset": 149, "limit": 2})
        assert [row["kind"] for row in page["rows"]] == ["output", "omitted"]
        job = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
    with McpClient(cmd) as client:
        state = client.call("get_job_status", {"job_id": job})
        assert state["status"] == "cancelled", state
        summary = client.call("get_report", {"job_id": job, "view": "summary"})
        assert summary["mode"] == "summary" and summary["report_file"], summary


def check(server, root):
    src, dest = root/"source", root/"delivery"
    src.mkdir()
    dest.mkdir()
    cmd = [server, "--source-root", src, "--output-root", dest]
    files = [src/f"{i:04}.png" for i in range(150)]
    for i, path in enumerate(files):
        Image.new("RGBA", (256, 256), (7, i, 5, 245)).save(path)
    recipe = {"schema_version": 1, "outputs": [
        {"folder": str(n), "format": "png", "preset": "fast_rgba",
         "resize": {"size": {"mode": "width", "width": n}}} for n in (128, 64)]}
    request = {"input": ".", "output": "job", "recipe": recipe, "threads": 1}
    omitted_sources(cmd, request, files[-1])
    disconnect(cmd, request)
    request["delivery_mode"] = "record"
    client = McpClient(cmd).__enter__()
    try:
        caps = client.call("get_capabilities", {})
        assert caps["server"]["sha256"] == stamp(server)[1]
        plan = client.call("plan_job", request)
        assert plan["mode"] == "summary" and plan["total_rows"] == 300
        assert client.last_response_bytes < 16384
        token = {"plan_id": plan["plan_id"]}
        for options in ({"offset": 301}, {"limit": 0}, {"limit": 101}):
            reject(client, "get_plan_page", {**token, "offset": 0, **options})
        first = client.call("get_plan_page", {**token, "offset": 0, "limit": 3})
        assert first["next_offset"] == 3 and first == client.call("get_plan_page", {**token, "offset": 0, "limit": 3})
        assert not (dest/"job").exists()
        job = client.call("run_job", token)["job_id"]
        end = time.monotonic() + 60
        while client.call("get_job_status", {"job_id": job})["completed_outputs"] < 4:
            assert time.monotonic() < end
    finally:
        client._close(force=True)
    again = dict(request, resume_job_id=job)
    with McpClient(cmd) as client:
        status = client.call("get_job_status", {"job_id": job})
        assert status["status"] == "interrupted" and status["completed_outputs"] >= 4
        assert client.call("list_jobs", {})["jobs"][0]["job_id"] == job
        reject(client, "get_report", {"job_id": job})
        reject(client, "run_job", token)
        reject(client, "cancel_job", {"job_id": job})
        original = files[0].read_bytes()
        Image.new("RGBA", (256, 256), "red").save(files[0])
        reject(client, "plan_job", again, "Konflikt")
        files[0].write_bytes(original)
        reject(client, "plan_job", dict(again, output="other"), "Konflikt")
        changed = json.loads(json.dumps(again))
        changed["recipe"]["outputs"][0]["preset"] = "thorough"
        reject(client, "plan_job", changed, "Konflikt")
        folder = dest/"job"
        written = sorted(folder.rglob("*.png"))
        assert 4 <= len(written) < 300
        written.pop().unlink()
        tracked = written[0]
        foreign = folder/"128"/files[-1].name
        assert not foreign.exists()
        foreign.write_bytes(original)
        reject(client, "plan_job", again, "Konflikt")
        assert foreign.read_bytes() == original
        foreign.unlink()
        data = tracked.read_bytes()
        tracked.write_bytes(b"changed")
        reject(client, "plan_job", again, "Konflikt")
        tracked.write_bytes(data)
        prior = {p: stamp(p) for p in written}
        resumed = client.call("plan_job", again)
        assert resumed["resume"]["reused"] == len(prior)
        job = client.call("run_job", {"plan_id": resumed["plan_id"]})["job_id"]
        assert finished(client, job)["status"] == "completed"
        summary = client.call("get_report", {"job_id": job})
        assert summary["summary"]["reused"] == len(prior)
        assert summary["delivery_manifest"]
        assert summary["summary"]["written"] + len(prior) == 300
        assert len(list(folder.rglob("*.png"))) == 300
        assert all(stamp(p) == before for p, before in prior.items())
        last = client.call("get_report", {"job_id": job, "offset": 299})
    with McpClient(cmd) as client:
        assert client.call("get_job_status", {"job_id": job})["status"] == "completed"
        assert client.call("get_report", {"job_id": job}) == summary
        assert client.call("get_report", {"job_id": job, "offset": 299}) == last
        report_path = dest / summary["report_file"]["path"]
        report_data = report_path.read_bytes()
        report_path.write_bytes(b"{}")
        with McpClient(cmd) as fresh:
            reject(fresh, "get_report", {"job_id": job, "offset": 0}, "Prüfsumme")
        report_path.write_bytes(report_data)
        for path in files:
            path.write_bytes(b"invalid")
        blocked = reject(client, "plan_job", request)
        assert blocked["mode"] == "blocked" and blocked["conflicts"] == 300
        assert client.last_response_bytes < 16384
        page = client.call("get_plan_page", {"plan_id": blocked["plan_id"], "offset": 299})
        assert len(page["rows"]) == 1 and page["next_offset"] is None
        reject(client, "run_job", {"plan_id": blocked["plan_id"]})
    other = root/"other"
    other.mkdir()
    with McpClient([server, "--source-root", other, "--output-root", dest]) as client:
        assert not client.call("list_jobs", {})["jobs"]
        reject(client, "get_job_status", {"job_id": job})
        reject(client, "get_report", {"job_id": job})


if __name__ == "__main__":
    exe = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        installation(exe, Path(folder))
        access_checks(exe, Path(folder))
        check(exe, Path(folder))
    print("MCP grants, bounded plans, process interruption, conflicts, verified reuse and saved reports passed.")
