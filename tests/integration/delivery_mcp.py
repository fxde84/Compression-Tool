"""Verify persistent MCP delivery checking, paged review and selective repair."""
import hashlib
import os
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image
from mcp_client import McpClient
from mcp_jobs import finished


def digest(path):
    return hashlib.sha256(path.read_bytes()).digest()


def execute(client, plan):
    job = client.call("run_job", {"plan_id": plan["plan_id"]})
    state = finished(client, job["job_id"])
    assert state["status"] == "completed", state
    return client.call("get_report", {"job_id": job["job_id"]})


def exercise(server, root, zipped):
    source, output = root / "sources", root / "output"
    album = source / "album"
    album.mkdir(parents=True)
    output.mkdir()
    original = album / "Icon.png"
    image = Image.new("RGBA", (48, 48))
    image.putdata([(x * 5, y * 3, 100, (x + y) * 2) for y in range(48) for x in range(48)])
    image.save(original)
    archive = source / "album.zip"
    if zipped:
        with zipfile.ZipFile(archive, "w") as bundle:
            bundle.write(original, "Icon.png")
    inputs = {"input": "album.zip" if zipped else "album"}
    recipe = {"schema_version": 1, "outputs": [
        {"folder": f"v{i:02}", "format": "png", "resize": {"size": {"mode": "width", "width": 10+i}}}
        for i in range(16)]}
    request = {**inputs, "recipe": recipe, "output": "lieferung"}
    command = [server, "--source-root", source, "--output-root", output]
    with McpClient(command) as client:
        plan = client.call("plan_job", {**request, "delivery_mode": "record"})
        report = execute(client, plan)
        manifest = output / report["delivery_manifest"]
        assert manifest.is_file()
    target = manifest.parent
    files = sorted(target.rglob("*.png"))
    assert len(files) == 16
    for f in files:
        stamp = 1_600_000_000_000_000_000
        os.utime(f, ns=(stamp, stamp))
    original_hash = digest(original)
    state = {f: (digest(f), f.stat().st_mtime_ns) for f in files}
    files[0].unlink()
    files[1].write_bytes(b"damaged")
    recipe["outputs"][2]["resize"]["size"]["width"] = 33
    with McpClient(command) as client:
        assert "get_delivery_page" in {tool["name"] for tool in client.tools()}
        args = {**request, "delivery_mode": "check"}
        review = client.call("plan_job", args)
        expected = {"valid":13, "missing":1, "damaged":1, "outdated":1}
        assert review["counts"] == expected and review["repairable"] == 3, review
        paged = client.call("get_delivery_page", {"plan_id":review["plan_id"], "offset":1, "limit":2})
        assert paged["entries"] == review["entries"][1:3] and paged["next_offset"] == 3
        assert not files[0].exists() and files[1].read_bytes() == b"damaged"
        repaired = execute(client, review)
        assert repaired["summary"]["written"] == 3
        assert {target / f for f in repaired["report"]["repaired"]} == set(files[:3])
        assert all((digest(f), f.stat().st_mtime_ns) == state[f] for f in files[3:])
        assert all(digest(f) == state[f][0] for f in files[:2])
        with Image.open(files[2]) as changed:
            assert changed.width == 33 and digest(files[2]) != state[files[2]][0]
        again = client.call("plan_job", args)
        assert again["counts"] == {"valid":16} and again["repairable"] == 0
        assert execute(client, again)["summary"]["written"] == 0
        assert digest(original) == original_hash
    print(("ZIP" if zipped else "Ordner") + ": 16 Lieferdateien, 3 gezielt repariert, 13 unberührt, Folgeprüfung vollständig.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        for zipped in (False, True):
            exercise(Path(sys.argv[1]).resolve(), Path(temp) / str(zipped), zipped)
