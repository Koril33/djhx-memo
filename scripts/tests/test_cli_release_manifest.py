"""CLI release integrity and interrupted deployment against a local GitHub fixture."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import Mock, patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
from deploy.common import DeployError, canonical, deployed_asset_names, digest, identity, release_asset_names
from deploy.manifest import build

spec = importlib.util.spec_from_file_location("cli_release_ci", SCRIPTS / "release-ci.py")
ci = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci)

VERSION = "0.3.3"
TAG = "v" + VERSION
COMMIT = "a" * 40
RUN = "4321"
CLI = {"mxm-0.3.3-windows-x64.zip", "mxm-0.3.3-linux-x64.tar.gz",
       "mxm-0.3.3-windows-x64.zip.sig", "mxm-0.3.3-linux-x64.tar.gz.sig",
       "install.ps1", "install.sh", "mxm-current.json"}
EXTRA = CLI | {"SHA256SUMS", "djhx-memo-linux-amd64.deb"}


class ReleaseManifest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.assets = self.root / "assets"
        self.assets.mkdir()
        (self.root / "config").mkdir()
        (self.root / "server/migrations").mkdir(parents=True)
        (self.root / "server/migrations/1.sql").write_bytes(b"fixture")
        (self.root / "server/store.go").write_bytes(b'var migrationNames = [...]string{"migrations/1.sql"}')
        self.set_version(VERSION)
        for name in deployed_asset_names(VERSION) | CLI:
            (self.assets / name).write_bytes(("fixture " + name).encode())
        shutil.copyfile(self.assets / "djhx-memo-0.3.3-linux-amd64.deb", self.assets / "djhx-memo-linux-amd64.deb")
        self.write_checksums()
        self.manifest = self.build()
        (self.assets / "deployment-manifest.json").write_bytes(canonical(self.manifest) + b"\n")
        self.bundle_name = "deployment-bundle-" + identity(self.manifest) + ".tar.gz"
        self.inventory = [{"name": p.name, "state": "uploaded", "size": p.stat().st_size} for p in self.assets.iterdir()]
        self.inventory.append({"name": self.bundle_name, "state": "uploaded", "size": 100})
        self.draft = {"tagName": TAG, "isDraft": True, "isPrerelease": False, "assets": self.inventory}

    def set_version(self, version):
        (self.root / "config/release.json").write_text(json.dumps({"version": version}), encoding="utf-8")

    def write_checksums(self):
        lines = [f"{digest(path)}  {path.name}\n" for path in sorted(self.assets.iterdir())
                 if path.name not in {"SHA256SUMS", "deployment-manifest.json"}]
        (self.assets / "SHA256SUMS").write_bytes("".join(lines).encode())

    def build(self):
        return build(self.root, self.assets, COMMIT, RUN)

    def test_all_fifteen_names_and_bytes_bound(self):
        files = self.manifest["files"]
        self.assertEqual(set(files), deployed_asset_names(VERSION) | EXTRA)
        self.assertEqual(len(files), 15)
        for name, item in files.items():
            path = self.assets / name
            self.assertEqual(item, {"sha256": digest(path), "size": path.stat().st_size})
        for name in EXTRA:
            with self.subTest(name=name):
                path = self.assets / name
                data = path.read_bytes()
                path.unlink()
                with self.assertRaisesRegex(DeployError, "INCOMPLETE_ASSETS"):
                    self.build()
                path.write_bytes(data)
                incomplete = {**self.manifest, "files": {k: v for k, v in files.items() if k != name}}
                with self.assertRaisesRegex(DeployError, "INCOMPLETE_ASSETS"):
                    identity(incomplete)

    def test_old_release_can_resume_with_original_six_asset_identity(self):
        self.set_version("0.3.2")
        for path in self.assets.iterdir():
            path.unlink()
        for name in deployed_asset_names("0.3.2"):
            (self.assets / name).write_bytes(b"older issued artifact")
        self.assertEqual(len(self.build()["files"]), 6)
        self.assertEqual(release_asset_names("0.3.2"), deployed_asset_names("0.3.2"))

    def test_checksum_file_rejects_changed_bytes_missing_and_duplicate_entries(self):
        path = self.assets / "install.sh"
        path.write_bytes(b"_" * path.stat().st_size)
        with self.assertRaisesRegex(DeployError, "RELEASE_CHECKSUMS_MISMATCH"):
            self.build()
        self.write_checksums()
        checksums = self.assets / "SHA256SUMS"
        lines = checksums.read_bytes().splitlines(keepends=True)
        for invalid in (lines[1:], lines + lines[:1], lines + [lines[0].replace(b"  ", b"  unexpected-")]):
            checksums.write_bytes(b"".join(invalid))
            with self.assertRaisesRegex(DeployError, "RELEASE_CHECKSUMS_MISMATCH"):
                self.build()
        (self.assets / "djhx-memo-linux-amd64.deb").write_bytes(b"other")
        self.write_checksums()
        with self.assertRaisesRegex(DeployError, "DEB_ALIAS_MISMATCH"):
            self.build()

    def fake_gh(self, *args):
        if args[:2] == ("release", "download"):
            destination = Path(args[args.index("--dir") + 1])
            # gh succeeds on a partial match for multiple --pattern arguments.
            for i, arg in enumerate(args):
                if arg == "--pattern":
                    path = self.assets / args[i + 1]
                    if path.is_file():
                        shutil.copyfile(path, destination / path.name)
        else:
            self.assertEqual(args, ("release", "edit", TAG, "--draft=false", "--latest"))

    def deploy(self, work, remote, gh, command=None):
        with patch.object(ci, "command", side_effect=command, return_value=COMMIT.encode()), patch.object(ci, "gh", gh), \
             patch.object(ci, "Remote", return_value=remote), patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}), \
             patch.object(ci, "release", return_value=self.draft):
            ci.deploy(TAG, self.root / work, self.root, RUN)

    def test_partial_draft_cannot_start_or_resume_a_frozen_deployment(self):
        remote = Mock()
        path = self.assets / "mxm-current.json"
        path.unlink()
        with self.assertRaisesRegex(DeployError, "INCOMPLETE_ASSETS"):
            self.deploy("missing", remote, self.fake_gh)
        remote.status.assert_not_called()
        path.write_bytes(b"new catalog")
        self.write_checksums()
        with self.assertRaisesRegex(DeployError, "REBUILT_MANIFEST_MISMATCH"):
            self.deploy("changed", remote, self.fake_gh)
        remote.status.assert_not_called()

    def test_interruption_at_service_ready_rechecks_before_publish_and_resumes(self):
        release = identity(self.manifest)
        ready = {"phase": "SERVICE_READY", "release": release, "sequence": 17}
        remote = Mock()
        remote.status.return_value = remote.reserve.return_value = ready
        remote.wait.return_value = ready
        installer = self.assets / "install.sh"
        original = installer.read_bytes()
        for damage in ("missing", "changed"):
            with self.subTest(damage=damage):
                def change_on_service_verify(op, state):
                    self.assertEqual(op, "verify-service")
                    if damage == "missing":
                        installer.unlink()
                    else:
                        installer.write_bytes(b"_" * len(original))
                remote.step.side_effect = change_on_service_verify
                gh = Mock(side_effect=self.fake_gh)
                with self.assertRaisesRegex(DeployError, "INCOMPLETE_ASSETS|ASSET_MISMATCH"):
                    self.deploy(damage, remote, gh)
                self.assertTrue(all(call.args[:2] == ("release", "download") for call in gh.call_args_list))
                installer.write_bytes(original)
        remote.reset_mock()
        remote.step.side_effect = None
        remote.wait.side_effect = [dict(ready, phase=phase) for phase in (
            "SERVICE_READY", "RELEASE_PUBLIC", "MIRROR_READY", "SITE_READY", "FEED_COMMITTED", "COMPLETE")]
        gh = Mock(side_effect=self.fake_gh)
        self.deploy("resume", remote, gh)
        self.assertEqual([call.args[0] for call in remote.step.call_args_list], [
            "verify-service", "confirm-public-release", "promote-mirror", "promote-site", "commit-feed", "finish"])
        gh.assert_any_call("release", "edit", TAG, "--draft=false", "--latest")
        remote.upload.assert_not_called()

    def test_expired_catalog_blocks_unpublished_draft_before_lease_or_publication(self):
        ready = {"phase": "SERVICE_READY", "release": identity(self.manifest), "sequence": 17}
        for expire_at in (1, 2):
            checked = []
            remote = Mock()
            remote.status.return_value = remote.reserve.return_value = remote.wait.return_value = ready
            gh = Mock(side_effect=self.fake_gh)
            def command(args, **kwargs):
                if args[0] == "git":
                    return COMMIT.encode()
                self.assertEqual(kwargs["cwd"], self.root.resolve())
                self.assertEqual(args[args.index("--manifest-path") + 1], self.root.resolve() / "core/Cargo.toml")
                self.assertIn("--offline", args)
                self.assertEqual(args[args.index("--bin") + 1:args.index("--cli") + 1], ["validate-update-catalog", "--", "--cli"])
                inputs = args[args.index("--cli") + 1:]
                self.assertEqual([str(v) if isinstance(v, str) else v.name for v in inputs], [
                    "mxm-current.json", "--asset", "windows-x86_64-zip", "mxm-0.3.3-windows-x64.zip",
                    "--asset", "linux-x86_64-tar-gz", "mxm-0.3.3-linux-x64.tar.gz"])
                checked.append(inputs[0].parent.name)
                if len(checked) == expire_at:
                    raise DeployError("FROZEN_CLI_CATALOG_EXPIRED")
            with self.subTest(expire_at=expire_at), self.assertRaisesRegex(DeployError, "FROZEN_CLI_CATALOG_EXPIRED"):
                self.deploy(f"expired-{expire_at}", remote, gh, command)
            self.assertEqual(checked, ["assets", "before-publish"][:expire_at])
            if expire_at == 1:
                remote.reserve.assert_not_called()
            else:
                remote.step.assert_called_once_with("verify-service", ready)
            self.assertFalse(any(call.args[:2] == ("release", "edit") for call in gh.call_args_list))

        # A completed public release remains verifiable after its catalog expires.
        self.draft["isDraft"] = False
        remote.reserve.return_value = dict(ready, phase="COMPLETE")
        with patch.object(ci, "verify_cli_catalog") as verifier:
            self.deploy("already-public", remote, gh)
        verifier.assert_not_called()

    def test_expiry_error_from_the_tag_validator_is_reported_without_subprocess_output(self):
        result = Mock(returncode=1, stderr=b"cargo output\nUPDATE_EXPIRED\n")
        with patch.object(ci.subprocess, "run", return_value=result):
            with self.assertRaisesRegex(DeployError, "^FROZEN_CLI_CATALOG_EXPIRED$"):
                ci.verify_cli_catalog(self.root, self.assets, self.manifest)

    def test_unexpected_draft_files_or_identity_stop_publication_after_service_upgrade(self):
        ready = {"phase": "SERVICE_READY", "release": identity(self.manifest), "sequence": 17}
        for i, changed in enumerate((
            {"assets": self.inventory + [{"name": "unexpected.zip"}]},
            {"assets": [item for item in self.inventory if item["name"] != self.bundle_name]},
            {"assets": self.inventory[:-1] + [{"name": "deployment-bundle-other.tar.gz"}]},
            {"assets": self.inventory[:-1] + self.inventory[:1]},
            {"assets": self.inventory[:-1] + [{"name": self.bundle_name, "state": "starter", "size": 0}]},
            {"tagName": "v0.3.2"}, {"isPrerelease": True},
        )):
            with self.subTest(changed=i):
                self.draft = {"isDraft": True, "tagName": TAG, "isPrerelease": False, "assets": self.inventory}
                remote = Mock()
                remote.status.return_value = remote.reserve.return_value = remote.wait.return_value = ready
                remote.step.side_effect = lambda op, state: self.draft.update(changed)
                gh = Mock(side_effect=self.fake_gh)
                with self.assertRaisesRegex(DeployError, "RELEASE_INVENTORY_MISMATCH|EXISTING_RELEASE_CONFLICT"):
                    self.deploy(f"wrong-{i}", remote, gh)
                self.assertTrue(all(call.args[:2] == ("release", "download") for call in gh.call_args_list))
                remote.step.assert_called_once_with("verify-service", ready)

    def test_frozen_bundle_excludes_github_only_cli_payload(self):
        site = self.root / "website/dist"
        site.mkdir(parents=True)
        (site / "index.html").write_bytes(b"website")
        bundle = self.root / "frozen.tar.gz"
        with patch.object(ci, "command"):
            ci.frozen_bundle(self.root, self.assets, self.manifest, {"sequence": 17}, bundle, self.root)
        with tarfile.open(bundle) as archive:
            self.assertEqual({name for name in archive.getnames() if name.startswith("assets/")},
                             {"assets/" + name for name in deployed_asset_names(VERSION)})
            self.assertEqual(json.load(archive.extractfile("manifest.json")), self.manifest)

    @unittest.skipUnless(os.name == "posix", "production controller runs on Linux")
    def test_public_confirmation_checks_cli_from_github_after_publication(self):
        from deploy import controller
        ctrl = Mock()
        ctrl.c = {"repository": ci.REPO}
        state = {"manifest": self.manifest}
        verified = {}

        def fetch(url, expected=None):
            if expected is None:
                return canonical({"draft": False, "prerelease": False, "tag_name": TAG, "assets": self.inventory})
            name = url.rsplit("/", 1)[-1]
            self.assertTrue(url.startswith(f"https://github.com/{ci.REPO}/releases/download/{TAG}/"))
            verified[name] = expected

        with patch.object(controller, "fetch", side_effect=fetch):
            controller.Controller.confirm_public_release(ctrl, state)
        self.assertEqual(verified, self.manifest["files"])
        verified.clear()
        self.inventory.append({"name": "unexpected.zip"})
        with patch.object(controller, "fetch", side_effect=fetch):
            with self.assertRaisesRegex(DeployError, "RELEASE_INVENTORY_MISMATCH"):
                controller.Controller.confirm_public_release(ctrl, state)
        self.assertFalse(verified)


if __name__ == "__main__":
    unittest.main()
