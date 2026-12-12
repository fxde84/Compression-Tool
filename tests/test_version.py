"""Exercise build numbering in disposable Git repositories."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOL = Path("tools/version.py")


class BuildVersion(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        for file in (
            TOOL, "Cargo.toml", "Cargo.lock", "crates/core/Cargo.toml",
            "apps/cli/Cargo.toml", "apps/mcp/Cargo.toml", "apps/desktop/src-tauri/Cargo.toml",
            "apps/desktop/src-tauri/tauri.conf.json", "apps/desktop/package.json",
            "apps/desktop/package-lock.json",
        ):
            (self.root / file).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / file, self.root / file)

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True, stderr=subprocess.STDOUT).strip()

    def commit(self, message):
        self.git("add", ".")
        self.git("commit", "--allow-empty", "-m", message)

    def version(self, *args, fail=False):
        result = subprocess.run([sys.executable, TOOL, *args], cwd=self.root, text=True, capture_output=True)
        self.assertEqual(result.returncode == 0, not fail, result.stderr)
        return result.stdout.strip()

    def init(self):
        self.git("init", "-b", "main")
        self.git("config", "user.name", "Version test")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.commit("Initial")
        self.version("--check")
        self.version("--set", "15.0.0-dev.1")
        self.commit("Start development")

    def test_merge_and_squash(self):
        self.init()
        self.assertEqual(self.version("--check"), "15.0.0-dev.1")
        self.git("switch", "-c", "feature")
        self.commit("One")
        self.commit("Two")
        self.git("switch", "main")
        self.git("merge", "--no-ff", "feature", "-m", "Merge feature")
        self.assertEqual(self.version("--check"), "15.0.0-dev.2")
        self.git("switch", "-c", "fix")
        (self.root / "example").write_text("one")
        self.commit("First change")
        (self.root / "example").write_text("two")
        self.commit("Second change")
        self.git("switch", "main")
        self.git("merge", "--squash", "fix")
        self.commit("Squashed fix")
        self.assertEqual(self.version("--check"), "15.0.0-dev.3")
        self.assertFalse(self.git("status", "--porcelain"))

    def test_release_cycle(self):
        self.init()
        self.git("switch", "-c", "candidate")
        self.version("--set", "15.0.0-rc.1")
        self.commit("Prepare candidate")
        self.git("switch", "main")
        self.git("merge", "--no-ff", "candidate", "-m", "Release candidate")
        self.assertEqual(self.version("--check"), "15.0.0-rc.1")
        self.commit("Fix")
        self.assertEqual(self.version("--check"), "15.0.0-rc.2")
        self.version("--set", "15.0.0")
        self.commit("Stable")
        self.assertEqual(self.version("--check"), "15.0.0")
        self.commit("Next fix")
        self.assertEqual(self.version("--check"), "15.0.1-dev.1")
        self.version("--set", "15.1.0-dev.1")
        self.commit("Next feature")
        self.assertEqual(self.version("--check"), "15.1.0-dev.1")

    def test_invalid_changes(self):
        self.init()
        for value in ("15.0.0-dev.1", "14.1.0", "16.0.0-dev.2", "v16.0.0", "016.0.0"):
            self.version("--set", value, fail=True)
        self.assertFalse(self.git("status", "--porcelain"))
        path = self.root / "apps/desktop/package-lock.json"
        path.write_text(path.read_text().replace("15.0.0-dev.1", "14.0.0", 1))
        self.version("--check", fail=True)
        self.version("--set", "15.0.0", fail=True)
        self.assertEqual(self.git("diff", "--name-only"), "apps/desktop/package-lock.json")

    def test_manual_rollback(self):
        self.init()
        self.version("--set", "15.0.0-rc.1")
        self.commit("Candidate")
        for file in self.git("diff", "--name-only", "HEAD^", "HEAD").splitlines():
            old = self.git("show", f"HEAD^:{file}")
            (self.root / file).write_text(old + "\n", encoding="utf-8")
        self.commit("Drop version")
        self.version("--check", fail=True)

    def test_unversioned_sources(self):
        self.assertTrue(self.version().endswith("-dev.0+local"))
        self.version("--check", fail=True)
        self.init()
        with tempfile.TemporaryDirectory() as clone:
            self.git("clone", "--depth", "1", self.root.as_uri(), clone)
            self.root = Path(clone)
            self.assertEqual(self.version(), "15.0.0-dev.0+local")
            self.version("--check", fail=True)


if __name__ == "__main__":
    unittest.main()
