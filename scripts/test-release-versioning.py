#!/usr/bin/env python3
"""Release-governance regressions using disposable files/Git repos, no SDK or keys."""
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent.parent
FILES = [
    "config/release.json", "scripts/manage-version.py",
    "desktop/package.json", "desktop/package-lock.json", "web/package.json", "web/package-lock.json",
    "cli/Cargo.toml", "cli/Cargo.lock", "core/Cargo.toml", "core/Cargo.lock", "desktop/src-tauri/Cargo.toml", "desktop/src-tauri/Cargo.lock",
    "desktop/src-tauri/tauri.conf.json", "android/app/build.gradle.kts",
    "spec/openapi.yaml", "spec/web-openapi.yaml", "server/cmd/memo-server/version_generated.go",
]
spec = importlib.util.spec_from_file_location("release_artifacts", ROOT / "scripts/release-artifacts.py")
artifacts = importlib.util.module_from_spec(spec)
spec.loader.exec_module(artifacts)


class VersionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="djhx-version-test-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for name in FILES:
            dest = self.root / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, dest)
        for name in ["core/migrations/untouched.sql", "website/package.json", "history.md"]:
            dest = self.root / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text("unmanaged 0.2.15\n", encoding="utf-8")
        self.release = json.loads((self.root / "config/release.json").read_text())
        self.version = self.release["version"]
        self.code = self.release["android_version_code"]
        parts = self.version.split(".")
        self.next = ".".join(parts[:2] + [str(int(parts[2]) + 1)])

    def command(self, *args, success=True):
        result = subprocess.run([sys.executable, str(self.root / "scripts/manage-version.py"), *args],
                                cwd=self.root, capture_output=True, text=True, encoding="utf-8")
        self.assertEqual(result.returncode, 0 if success else 1, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def snapshot(self):
        return {p.relative_to(self.root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                for p in self.root.rglob("*") if p.is_file() and ".git" not in p.relative_to(self.root).parts}

    def git(self, *args):
        return subprocess.check_output(["git", "-c", "commit.gpgsign=false", *args], cwd=self.root,
                                       text=True, encoding="utf-8", stderr=subprocess.DEVNULL).strip()

    def init_git(self):
        self.git("init", "-b", "main")
        self.git("config", "user.name", "Version Fixture")
        self.git("config", "user.email", "version-fixture@example.invalid")
        self.git("add", ".")
        self.git("commit", "-m", "test: synthetic baseline")

    def test_check_and_show_are_read_only(self):
        before = self.snapshot()
        self.command("check")
        self.assertEqual(self.command("show", "--field", "version").strip(), self.version)
        self.assertEqual(self.command("show", "--field", "android_version_code").strip(), str(self.code))
        self.assertEqual(before, self.snapshot())

    def test_set_updates_every_identity_and_preserves_dependencies(self):
        before = self.snapshot()
        npm = json.loads((self.root / "desktop/package-lock.json").read_text())
        cargo = tomllib.loads((self.root / "desktop/src-tauri/Cargo.lock").read_text())
        self.command("set", self.next, "--android-code", str(self.code + 1))
        self.command("check")
        for folder in ["desktop", "web"]:
            package = json.loads((self.root / folder / "package.json").read_text())
            lock = json.loads((self.root / folder / "package-lock.json").read_text())
            self.assertEqual(package["version"], self.next)
            self.assertEqual(lock["version"], self.next)
            self.assertEqual(lock["packages"][""]["version"], self.next)
        after_npm = json.loads((self.root / "desktop/package-lock.json").read_text())
        for name, entry in npm["packages"].items():
            if name:
                self.assertEqual(entry, after_npm["packages"][name])
        after_cargo = tomllib.loads((self.root / "desktop/src-tauri/Cargo.lock").read_text())
        self.assertEqual([p for p in cargo["package"] if "source" in p],
                         [p for p in after_cargo["package"] if "source" in p])
        after = self.snapshot()
        for name in ["core/migrations/untouched.sql", "website/package.json", "history.md"]:
            self.assertEqual(before[name], after[name])
        self.assertIn(f'"{self.next}-dev"', (self.root / "server/cmd/memo-server/version_generated.go").read_text())

    def test_same_input_is_idempotent(self):
        self.command("set", self.version, "--android-code", str(self.code))
        before = self.snapshot()
        self.command("set", self.version, "--android-code", str(self.code))
        self.assertEqual(before, self.snapshot())

    def test_rejects_invalid_versions_without_writes(self):
        before = self.snapshot()
        for version in ["v1.2.3", "01.2.3", "1.2", "1.2.3-dev", "1.2.3+meta", "../outside"]:
            with self.subTest(version=version):
                self.command("set", version, "--android-code", str(self.code + 1), success=False)
                self.assertEqual(before, self.snapshot())

    def test_rejects_counter_and_version_regressions(self):
        before = self.snapshot()
        for version, code in [(self.version, self.code + 1), (self.next, self.code),
                              (self.next, self.code - 1), ("0.0.0", self.code + 1),
                              (self.next, 0), (self.next, 2100000001)]:
            with self.subTest(version=version, code=code):
                self.command("set", version, "--android-code", str(code), success=False)
                self.assertEqual(before, self.snapshot())

    def test_each_managed_copy_drift_is_detected(self):
        for name in FILES:
            if name in ["config/release.json", "scripts/manage-version.py"]:
                continue
            path = self.root / name
            original = path.read_text(encoding="utf-8")
            with self.subTest(path=name):
                self.assertIn(self.version, original)
                path.write_text(original.replace(self.version, "99.98.97"), encoding="utf-8")
                before = self.snapshot()
                self.assertIn(name, self.command("check", success=False))
                self.assertEqual(before, self.snapshot())
                path.write_text(original, encoding="utf-8")

    def test_android_code_drift_is_detected(self):
        path = self.root / "android/app/build.gradle.kts"
        text = path.read_text().replace(f"?: {self.code} else {self.code}", f"?: {self.code + 1} else {self.code}")
        path.write_text(text, encoding="utf-8")
        self.assertIn("android/app/build.gradle.kts", self.command("check", success=False))

    def test_bad_source_and_duplicate_keys_fail_without_writes(self):
        path = self.root / "config/release.json"
        for text in ['[]', '{"version":"1.2.3","version":"1.2.4","android_version_code":31}',
                     '{"version":"1.2.3","android_version_code":true}',
                     '{"version":"1.2.3","android_version_code":31,"extra":1}']:
            with self.subTest(source=text):
                path.write_text(text, encoding="utf-8")
                before = self.snapshot()
                self.command("check", success=False)
                self.assertEqual(before, self.snapshot())

    def test_missing_late_manifest_does_not_partially_write(self):
        (self.root / "spec/web-openapi.yaml").unlink()
        before = self.snapshot()
        self.command("set", self.next, "--android-code", str(self.code + 1), success=False)
        self.assertEqual(before, self.snapshot())

    def test_generated_default_can_be_restored(self):
        (self.root / "server/cmd/memo-server/version_generated.go").unlink()
        self.command("check", success=False)
        self.command("set", self.version, "--android-code", str(self.code))
        self.command("check")

    def test_tag_baseline_and_excluding_current_tag(self):
        self.init_git()
        self.git("tag", "v" + self.version)
        self.command("check", "--base", "main")
        self.command("check", "--previous-tag", "v" + self.version, success=False)
        self.command("set", self.next, "--android-code", str(self.code + 1))
        self.command("check", "--base", "main", "--tag", "v" + self.next,
                     "--previous-tag", "v" + self.version)
        self.command("check", "--tag", "v0.0.0", success=False)
        self.git("add", ".")
        self.git("commit", "-m", "test: synthetic next release")
        self.git("tag", "v" + self.next)
        self.assertEqual(self.command("previous-tag").strip(), "v" + self.version)

    def test_legacy_baseline_without_source_file(self):
        originals = {name: (self.root / name).read_bytes() for name in FILES}
        (self.root / "config/release.json").unlink()
        path = self.root / "desktop/package.json"
        value = json.loads(path.read_text())
        value["version"] = "0.0.1"
        path.write_text(json.dumps(value), encoding="utf-8")
        path = self.root / "android/app/build.gradle.kts"
        path.write_text(path.read_text().replace(f"?: {self.code} else {self.code}", "?: 1 else 1"), encoding="utf-8")
        self.init_git()
        self.git("tag", "v0.0.1")
        for name, data in originals.items():
            (self.root / name).write_bytes(data)
        self.command("check", "--base", "main", "--previous-tag", "v0.0.1")

    def test_internally_consistent_regression_is_rejected_against_git(self):
        self.init_git()
        source = self.root / "config/release.json"
        source.write_text(json.dumps({"version": "0.0.1", "android_version_code": 1}), encoding="utf-8")
        self.command("set", "0.0.1", "--android-code", "1")
        self.command("check")
        self.command("check", "--base", "main", success=False)

    def test_previous_tag_must_be_an_ancestor(self):
        self.init_git()
        self.git("checkout", "-b", "other")
        (self.root / "other.txt").write_text("synthetic other branch")
        self.git("add", ".")
        self.git("commit", "-m", "test: other ancestry")
        self.git("tag", "v" + self.version)
        self.git("checkout", "main")
        self.command("set", self.next, "--android-code", str(self.code + 1))
        self.command("check", "--previous-tag", "v" + self.version, success=False)


class ArtifactTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="djhx-artifact-test-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.expected = {"version": "1.2.3", "commit": "a" * 40, "android_version_code": 42}

    def archive(self, path, entries):
        with tarfile.open(path, "w:gz") as stream:
            for name, data in entries.items():
                member = tarfile.TarInfo(name)
                member.size = len(data)
                stream.addfile(member, io.BytesIO(data))

    def test_web_round_trip_and_real_metadata(self):
        dist = self.root / "dist"
        dist.mkdir()
        (dist / "index.html").write_text("<html>fixture</html>")
        (dist / "THIRD_PARTY_NPM_NOTICES.txt").write_text("fixture notice")
        output = self.root / "output"
        artifacts.package_web(dist, output, self.expected)
        path = output / "djhx-memo-1.2.3-web.tar.gz"
        with tarfile.open(path) as stream:
            value = json.load(stream.extractfile("release.json"))
        self.assertEqual(value, {"version": "1.2.3", "commit": "a" * 40})
        self.assertEqual((dist / "index.html").read_text(), "<html>fixture</html>")

    def test_web_missing_notices_is_rejected(self):
        dist = self.root / "dist"
        dist.mkdir()
        (dist / "index.html").write_text("fixture")
        with self.assertRaises(ValueError):
            artifacts.package_web(dist, self.root / "out", self.expected)

    def test_wrong_web_version_or_commit_is_rejected(self):
        path = self.root / "djhx-memo-1.2.3-web.tar.gz"
        for metadata in [{"version": "9.9.9", "commit": "a" * 40}, {"version": "1.2.3", "commit": "b" * 40}]:
            with self.subTest(metadata=metadata):
                self.archive(path, {"index.html": b"fixture", "THIRD_PARTY_NPM_NOTICES.txt": b"notice",
                                    "release.json": json.dumps(metadata).encode()})
                with self.assertRaises(ValueError):
                    artifacts.verify("web", path, self.expected)

    def test_archive_traversal_and_symlink_are_rejected(self):
        path = self.root / "fixture.tar.gz"
        for name in ["../outside", "/absolute", "a\\b"]:
            with self.subTest(name=name):
                self.archive(path, {name: b"fixture"})
                with tarfile.open(path) as stream, self.assertRaises(ValueError):
                    artifacts.archive_members(stream)
        with tarfile.open(path, "w:gz") as stream:
            entry = tarfile.TarInfo("link")
            entry.type = tarfile.SYMTYPE
            entry.linkname = "outside"
            stream.addfile(entry)
        with tarfile.open(path) as stream, self.assertRaises(ValueError):
            artifacts.archive_members(stream)

    def test_server_package_binds_metadata_and_executable(self):
        path = self.root / "djhx-memo-server-1.2.3-linux-amd64.tar.gz"
        binary = self.root / "server"
        binary.write_bytes(b"synthetic executable")
        base = "djhx-memo-server-1.2.3-linux-amd64/"
        entries = {base + "BUILD.txt": ("version=1.2.3\nsource_commit=" + "a" * 40 + "\n").encode(),
                   base + "memo-server-linux-amd64": binary.read_bytes()}
        self.archive(path, entries)
        with patch.object(artifacts, "run", return_value="djhx-memo-server 1.2.3 (" + "a" * 40 + ")"):
            artifacts.verify("server", path, self.expected, binary=binary)
            binary.write_bytes(b"different executable")
            with self.assertRaises(ValueError):
                artifacts.verify("server", path, self.expected, binary=binary)

    def test_platform_version_mismatches_are_rejected(self):
        deb = self.root / "djhx-memo-1.2.3-linux-amd64.deb"
        deb.write_bytes(b"fixture")
        with patch.object(artifacts, "run", return_value="1.2.4"), self.assertRaises(ValueError):
            artifacts.verify("linux", deb, self.expected)
        apk = self.root / "djhx-memo-1.2.3-android.apk"
        apk.write_bytes(b"fixture")
        for code, version in [(41, "1.2.3"), (42, "1.2.4")]:
            text = f"package: name='site.djhx.memo' versionCode='{code}' versionName='{version}'"
            with patch.object(artifacts, "run", return_value=text), self.assertRaises(ValueError):
                artifacts.verify("android", apk, self.expected, build_tools=self.root)

    def test_deb_protects_installed_updater_components_and_parent_directories(self):
        def member(name, mode, kind=tarfile.REGTYPE):
            entry = tarfile.TarInfo(name)
            entry.type, entry.mode = kind, mode
            return entry

        private = "usr/libexec/djhx-memo"
        files = [member("usr/bin/djhx-memo", 0o755), member(private + "/install-deb", 0o755),
                 member(private + "/check-apt-plan", 0o755),
                 member("usr/share/polkit-1/actions/site.djhx.memo.install-deb.policy", 0o644)]
        artifacts.check_deb_members([member(private, 0o755, tarfile.DIRTYPE), *files])
        for invalid in [files[:-1], [*files, files[1]], [*files, member(private, 0o775, tarfile.DIRTYPE)],
                        [*files, member(private, 0o755, tarfile.SYMTYPE)],
                        [*files[:1], member(files[1].name, 0o644), *files[2:]]]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                artifacts.check_deb_members(invalid)

    def test_windows_metadata_is_checked_without_path_interpolation(self):
        path = self.root / "djhx-memo-1.2.3-windows-x64-setup.exe"
        path.write_bytes(b"synthetic PE")
        for text in ["1.2.3", "1.2.3.0"]:
            value = {"file": text, "product": text,
                     "file_parts": [1, 2, 3, 0], "product_parts": [1, 2, 3, 0]}
            with self.subTest(text=text), patch.object(artifacts.subprocess, "check_output", return_value=json.dumps(value)) as process:
                artifacts.verify("windows", path, self.expected)
                args, kwargs = process.call_args
                self.assertNotIn(str(path), args[0])
                self.assertEqual(kwargs["env"]["DJHX_RELEASE_ARTIFACT_PATH"], str(path.resolve()))

    def test_windows_wrong_fixed_or_textual_version_is_rejected(self):
        path = self.root / "djhx-memo-1.2.3-windows-x64-setup.exe"
        path.write_bytes(b"synthetic PE")
        good = {"file": "1.2.3", "product": "1.2.3",
                "file_parts": [1, 2, 3, 0], "product_parts": [1, 2, 3, 0]}
        for key, wrong in [("file", "1.2.4"), ("product", "1.2.4"),
                           ("file_parts", [1, 2, 4, 0]), ("product_parts", [1, 2, 4, 0])]:
            with self.subTest(field=key), patch.object(artifacts.subprocess, "check_output", return_value=json.dumps({**good, key: wrong})):
                with self.assertRaises(ValueError):
                    artifacts.verify("windows", path, self.expected)


if __name__ == "__main__":
    unittest.main(verbosity=2)
