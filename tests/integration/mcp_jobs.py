"""Check the local MCP job lifecycle, folder restrictions and independent PNG hashes."""
import hashlib
import json
import struct
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

import png
from PIL import Image

from mcp_client import McpClient


def rejected(client, name, args):
    try:
        client.call(name, args)
    except RuntimeError:
        return
    raise AssertionError(f"{name} unexpectedly accepted {args}")


def finished(client, job_id):
    until = time.monotonic() + 120
    while time.monotonic() < until:
        state = client.call("get_job_status", {"job_id": job_id})
        if state["status"] not in ("running", "cancelling"):
            return state
        time.sleep(0.05)
    raise AssertionError("MCP job timed out")


def check_saved(output, response):
    artifact = response["report_file"]
    raw = (output / artifact["path"]).read_bytes()
    assert len(raw) == artifact["bytes"]
    assert hashlib.sha256(raw).hexdigest() == artifact["sha256"]
    assert json.loads(raw) == response["report"]


def run(server, source, output):
    image = source / "A.png"
    pixels = [(0x1234, 0x4321, 0x1111, 0), (0x1235, 0x4321, 0x1111, 0), (0xabcd, 1, 0xfffe, 65535)]
    with image.open("wb") as stream:
        png.Writer(3, 1, greyscale=False, alpha=True, bitdepth=16).write(stream, [[c for p in pixels for c in p]])
    png_bytes = image.read_bytes()
    paletted = Image.frombytes("P", (3, 1), bytes([0, 1, 2]))
    paletted.putpalette([1, 3, 5, 6, 8, 201, 111, 121, 32])
    paletted.info["transparency"] = bytes([0, 0, 127])
    paletted.save(source / "palette.png", bits=2)
    rgba = paletted.convert("RGBA")
    rgba.save(source / "rgba.png")
    (source / "invalid.png").write_bytes(png_bytes[:-8])
    with zipfile.ZipFile(source / "pack.zip", "w") as archive:
        archive.write(image, "Kategorie/A.png")
    recipe = {"schema_version": 1, "outputs": [{}]}
    selected = {"recipe": recipe, "files": ["A.png"], "output": "lieferung"}
    def fingerprint(data):
        return hashlib.sha256(data).hexdigest()

    tool = Path(__file__).resolve().parents[2] / "tools/version.py"
    version = subprocess.check_output([sys.executable, tool], text=True).strip()
    with McpClient([server, "--source-root", source, "--output-root", output]) as client:
        assert client.initialized["serverInfo"]["version"] == version
        names = {tool["name"] for tool in client.tools()}
        assert {"get_capabilities", "check_images", "plan_job", "run_job", "get_job_status", "get_report", "cancel_job"} <= names
        info, = client.call("check_images", {"files": ["A.png"]})["images"]
        assert (info["width"], info["height"], info["bit_depth"], info["color_type"]) == (3, 1, 16, "Rgba")
        assert info["sha256"] == fingerprint(png_bytes)
        assert info["rgba16_sha256"] == fingerprint(b"".join(struct.pack(">4H", *pixel) for pixel in pixels))
        pair = client.call("check_images", {"files": ["palette.png", "rgba.png"]})["images"]
        independent = fingerprint(b"".join(bytes([sample, sample]) for sample in rgba.tobytes()))
        assert [p["rgba16_sha256"] for p in pair] == [independent, independent]
        assert pair[0]["sha256"] != pair[1]["sha256"]
        rejected(client, "check_images", {"files": ["invalid.png"]})
        invalid = client.request("tools/call", {"name": "plan_job", "arguments": {
            **selected, "files": ["invalid.png"]}})
        assert invalid["isError"] and invalid["structuredContent"]["blocked_outputs"]
        rejected(client, "check_images", {"files": ["../extern.png"]})
        rejected(client, "plan_job", {**selected, "output": "../extern"})
        rejected(client, "plan_job", {**selected, "input": "."})
        rejected(client, "plan_job", {**selected, "threads": 0})
        rejected(client, "plan_job", {**selected, "ram_mib": 0})
        rejected(client, "plan_job", {**selected, "recipe": {**recipe, "original_action": "delete"}})
        rejected(client, "run_job", {"plan_id": "unbekannt"})
        assert not list(output.iterdir())

        mixed = {"schema_version": 1, "outputs": [
            {"folder": preset, "preset": preset}
            for preset in ("fast", "fast_rgba", "adaptive", "thorough", "smallest_pixel_exact", "smallest_pixel_exact_rgba")
        ]}
        existing = output / "aufwand/smallest_pixel_exact_rgba/A.png"
        existing.parent.mkdir(parents=True)
        existing.write_bytes(png_bytes)
        preview = client.call("plan_job", {"recipe": mixed, "files": ["A.png", "rgba.png"], "output": "aufwand"})
        work = preview["workload"]
        assert (work["total_outputs"], work["existing_outputs"]) == (12, 1)
        assert work["pending_png"] == {"fast": 2, "fast_rgba": 2, "adaptive": 2, "thorough": 2, "smallest_pixel_exact": 2,
                                       "smallest_pixel_exact_rgba": 1}
        assert work["hint"] and list(existing.parent.iterdir()) == [existing]
        Image.new("RGB", (4, 4), "red").save(source / "foto.jpg")
        jpg = client.call("plan_job", {**selected, "files": ["foto.jpg"]})["workload"]
        assert jpg["total_outputs"] == 1 and sum(jpg["pending_png"].values()) == 0
        assert "hint" not in jpg

        # A saved plan is rechecked against the file the user actually previewed.
        stale = client.call("plan_job", selected)
        assert stale["workload"]["pending_png"]["fast"] == 1 and "hint" not in stale["workload"]
        Image.new("RGB", (4, 4), "red").save(image)
        try:
            job = client.call("run_job", {"plan_id": stale["plan_id"]})
        except RuntimeError:
            pass
        else:
            assert finished(client, job["job_id"])["status"] != "completed"
        assert not (output / "lieferung/A.png").exists()
        image.write_bytes(png_bytes)

        assert "adaptive" in client.call("get_capabilities", {})["core"]["png"]["lossless_search_presets"]
        adaptive = {"schema_version": 1, "outputs": [{"preset": "adaptive"}]}
        plan = client.call("plan_job", {"input": "pack.zip", "recipe": adaptive, "output": "zip",
                                        "threads": 1, "ram_mib": 256})
        limits = plan["plan"]["performance"]
        assert limits["max_threads"] == limits["estimated_parallel_inputs"] == 1
        assert 0 < plan["plan"]["inputs"][0]["estimated_ram_bytes"] <= limits["ram_budget_bytes"] <= 256 * 1024**2
        assert plan["workload"]["pending_png"]["adaptive"] == 1 and "adaptive" in plan["workload"]["hint"]
        reference = client.call("run_job", {"plan_id": plan["plan_id"]})
        key = reference["job_id"]
        assert finished(client, key)["status"] == "completed"
        again = client.call("run_job", {"plan_id": plan["plan_id"]})
        assert again["job_id"] == key
        response = client.call("get_report", {"job_id": key})
        report = response["report"]
        assert response["mode"] == "full"
        check_saved(output, response)
        assert report["outputs"][0]["verified"]
        assert report["performance"]["max_threads"] == report["performance"]["peak_active_inputs"] == 1
        assert 0 < report["performance"]["peak_reserved_bytes"] <= limits["ram_budget_bytes"]
        stored = Path(report["outputs"][0]["plan"]["destination"]).relative_to(output)
        exported, = client.call("check_images", {"root": "output", "files": [stored.as_posix()]})["images"]
        assert exported["sha256"] == fingerprint((output / stored).read_bytes())
        assert exported["rgba16_sha256"] == info["rgba16_sha256"]

        preset = "webp_max_lossless"
        assert preset in client.call("get_capabilities", {})["core"]["presets"]
        variant = {"format": "webp", "preset": preset}
        request = {"files": ["rgba.png"], "output": "webp", "recipe": {"schema_version": 1, "outputs": [variant]}}
        for invalid in ({"quality": 100}, {"max_bytes": 1000}, {"format": "png"}, {"copy_original": True}):
            rejected(client, "plan_job", {**request, "recipe": {
                "schema_version": 1, "outputs": [{**variant, **invalid}]}})
        trial = client.call("plan_job", {**request, "delivery_mode": "record"})
        assert not any(trial["workload"]["pending_png"].values())
        variant["preset"] = "thorough"
        baseline = client.call("plan_job", request)
        assert trial["plan"]["inputs"][0]["estimated_ram_bytes"] > baseline["plan"]["inputs"][0]["estimated_ram_bytes"]
        key = client.call("run_job", {"plan_id": trial["plan_id"]})["job_id"]
        assert finished(client, key)["status"] == "completed"
        response = client.call("get_report", {"job_id": key})
        check_saved(output, response)
        row, = response["report"]["outputs"]
        assert row["verified"] and row["webp_selection"]["attempts"] == 2
        with Image.open(row["plan"]["destination"]) as result:
            assert result.convert("RGBA").tobytes() == rgba.tobytes()

        checked = client.call("plan_job", {**request, "delivery_mode": "check"})
        assert checked["counts"]["outdated"] == 1
        variant["preset"] = preset
        checked = client.call("plan_job", {**request, "delivery_mode": "check"})
        assert checked["counts"]["valid"] == 1

        # A cancellation request reaches the worker between outputs.
        Image.effect_noise((320, 320), 80).convert("RGBA").save(source / "stapel.png")
        variants = [{"folder": f"v{i}", "preset": "thorough"} for i in range(40)]
        plan = client.call("plan_job", {"files": ["stapel.png"], "output": "abbruch",
                                         "recipe": {"schema_version": 1, "outputs": variants}})
        key = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
        client.call("cancel_job", {"job_id": key})
        assert finished(client, key)["status"] == "cancelled"
        response = client.call("get_report", {"job_id": key})
        report = response["report"]
        check_saved(output, response)
        assert report["status"] == "cancelled" and len(report["outputs"]) == 40
        assert all(not Path(row["plan"]["destination"]).exists() for row in report["outputs"] if row["status"] == "cancelled")
        assert image.read_bytes() == png_bytes

        mixed = client.call("plan_job", {"recipe": recipe, "files": ["rgba.png", "A.png"], "output": "teilweise"})
        Image.new("RGB", (4, 4), "red").save(image)
        key = client.call("run_job", {"plan_id": mixed["plan_id"]})["job_id"]
        assert finished(client, key)["status"] == "partial"
        response = client.call("get_report", {"job_id": key})
        assert response["summary"]["written"] == 1 and response["summary"]["failed"] == 1
        check_saved(output, response)
        image.write_bytes(png_bytes)

    # Image delivery can succeed while the report directory is unavailable.
    blocked = output / "blocked"
    blocked.mkdir()
    (blocked / ".bildkompression-berichte").write_bytes(b"occupied")
    with McpClient([server, "--source-root", source, "--output-root", blocked]) as client:
        plan = client.call("plan_job", selected)
        key = client.call("run_job", {"plan_id": plan["plan_id"]})["job_id"]
        state = finished(client, key)
        assert state["status"] == "completed" and state["report_file_error"] and "report_file" not in state
        response = client.call("get_report", {"job_id": key})
        assert response["report_file_error"] and response["report"]["outputs"][0]["verified"]
        assert client.call("get_report", {"job_id": key, "view": "page"})["outputs"] == response["report"]["outputs"]
        assert (blocked / ".bildkompression-berichte").read_bytes() == b"occupied"


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        source, output = root / "quelle", root / "ziel"
        source.mkdir()
        output.mkdir()
        (root / "extern.png").write_bytes(b"outside test scope")
        run(Path(sys.argv[1]).resolve(), source, output)
    print("MCP folder scope, verified hashes, stale plans, ZIP export, idempotency and cancellation passed.")
