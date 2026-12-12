"""Exercise release interruption boundaries with real frozen files and an in-memory GitHub draft."""
import importlib.util
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
from deploy.common import DeployError, canonical, release_asset_names

VERSION = "0.3.3"
TAG = "v" + VERSION
COMMIT = "a" * 40
RUN = "701"
FREEZE = f"release-freeze-{RUN}-{COMMIT}"


def load_script(name):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / (name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class DraftServer:
    def __init__(self):
        self.created = False
        self.rows = {}
        self.contents = {}
        self.uploads = []
        self.deleted = []
        self.interrupt = None
        self.next_id = 100

    def put(self, name, data, state="uploaded"):
        assert name not in self.rows, "must not overwrite"
        self.next_id += 1
        self.rows[name] = dict(name=name, size=len(data), state=state, id=self.next_id)
        self.contents[name] = data

    def view(self, tag):
        assert tag == TAG
        if self.created:
            return dict(tagName=tag, isDraft=True, isPrerelease=False, databaseId=719, assets=list(self.rows.values()))
        return None

    def gh(self, *args):
        if args[:3] == ("api", "--method", "DELETE"):
            asset_id = int(args[3].split("/")[-1])
            name = next(name for name, item in self.rows.items() if item["id"] == asset_id)
            assert self.rows.pop(name)["state"] == "starter"
            assert self.contents.pop(name) == b""
            self.deleted.append(asset_id)
            return
        assert args[0] == "release" and args[2] == TAG
        if args[1] == "create":
            assert not self.created
            self.created = True
        elif args[1] == "download":
            directory = Path(args[args.index("--dir") + 1])
            for i, arg in enumerate(args):
                if arg == "--pattern":
                    name = args[i + 1]
                    (directory / name).write_bytes(self.contents[name])
        elif args[1] == "upload":
            path = Path(args[3])
            if self.interrupt == (path.name, "starter"):
                self.put(path.name, b"", "starter")
                raise DeployError("CONNECTION_LOST")
            if self.interrupt == (path.name, "missing"):
                raise DeployError("CONNECTION_LOST")
            self.put(path.name, path.read_bytes())
            self.uploads.append(path.name)
            if self.interrupt == (path.name, "ack"):
                raise DeployError("CONNECTION_LOST")
        else:
            raise AssertionError(args)


class ReleaseFreeze(unittest.TestCase):
    def setUp(self):
        self.ci = load_script("release-ci")
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (self.root / "config").mkdir()
        (self.root / "config/release.json").write_bytes(canonical({"version": VERSION}))
        migrations = self.root / "server/migrations"
        migrations.mkdir(parents=True)
        (migrations / "one.sql").write_bytes(b"SELECT 1;")
        (self.root / "server/store.go").write_bytes(b'var migrationNames = [...]string{"migrations/one.sql"}')
        self.enterContext(patch.object(self.ci, "ROOT", self.root))
        self.enterContext(patch("sys.stdout", new_callable=io.StringIO))
        self.sealed = self.root / "sealed"
        self.sealed.mkdir()
        self.names = release_asset_names(VERSION)
        for name in self.names - {"SHA256SUMS", "djhx-memo-linux-amd64.deb"}:
            (self.sealed / name).write_bytes(("original signed bytes for " + name).encode())
        self.ci.seal(self.sealed, COMMIT, RUN)
        self.files = {p.name: p.read_bytes() for p in self.sealed.iterdir()}

    def draft(self):
        self.ci.draft(self.sealed, COMMIT, RUN)

    def test_every_upload_boundary_recovers_from_frozen_bytes(self):
        marker = self.ci.MANIFEST
        for mode in ("missing", "starter", "ack"):
            for name in self.files:
                with self.subTest(mode=mode, asset=name):
                    remote = DraftServer()
                    remote.interrupt = (name, mode)
                    with patch.object(self.ci, "release", side_effect=remote.view), patch.object(self.ci, "gh", side_effect=remote.gh):
                        with self.assertRaisesRegex(DeployError, "CONNECTION_LOST"):
                            self.draft()
                        if name != marker:
                            self.assertNotIn(marker, remote.contents)
                        remote.interrupt = None
                        self.draft()
                        self.draft()  # Includes lost ACK after the last manifest was accepted.
                    self.assertEqual(remote.contents, self.files)
                    self.assertEqual(remote.uploads, sorted(self.names) + [marker])
                    self.assertEqual(len(remote.deleted), int(mode == "starter"))

    def test_conflicting_or_unknown_draft_assets_never_change(self):
        for name, content, state in (("install.sh", b"other", "uploaded"), ("install.sh", b"", "uploaded"),
                                     ("unexpected", b"", "starter"), ("install.sh", b"partial", "starter"),
                                     ("unexpected", b"foreign", "uploaded"), (self.ci.MANIFEST, b"other", "uploaded")):
            with self.subTest(name=name, content=content, state=state):
                remote = DraftServer()
                remote.created = True
                remote.put(name, content, state)
                with patch.object(self.ci, "release", side_effect=remote.view), patch.object(self.ci, "gh", side_effect=remote.gh):
                    with self.assertRaises(DeployError):
                        self.draft()
                self.assertEqual(remote.contents, {name: content})
                self.assertEqual(remote.deleted, [])
                self.assertEqual(remote.uploads, [])

    def test_replaced_or_public_starter_id_is_never_deleted(self):
        remote = DraftServer()
        remote.created = True
        remote.put("install.sh", b"", "starter")
        row = remote.rows["install.sh"]
        for release_id, asset_id, public in ((42, row["id"], False), (719, 42, False), (719, row["id"], True)):
            with self.subTest(release_id=release_id, asset_id=asset_id, public=public):
                info = dict(remote.view(TAG), isDraft=not public)
                with patch.object(self.ci, "release", return_value=info), patch.object(self.ci, "gh") as gh:
                    with self.assertRaisesRegex(DeployError, "STARTER_ASSET_CHANGED"):
                        self.ci.attach(TAG, self.sealed / "install.sh", self.root, starter=(release_id, asset_id))
                    gh.assert_not_called()

    def test_damaged_or_foreign_snapshot_fails_before_contacting_release(self):
        name = "mxm-current.json"
        original = self.files[name]
        with patch.object(self.ci, "release") as release:
            (self.sealed / name).unlink()
            with self.assertRaisesRegex(DeployError, "INCOMPLETE_ASSETS"):
                self.draft()
            (self.sealed / name).write_bytes(b"new catalog with different issued_at")
            with self.assertRaisesRegex(DeployError, "RELEASE_CHECKSUMS_MISMATCH"):
                self.draft()
            (self.sealed / name).write_bytes(original)
            for commit, run in ((COMMIT, "702"), ("b" * 40, RUN)):
                with self.assertRaisesRegex(DeployError, "FROZEN_RELEASE_MISMATCH"):
                    self.ci.draft(self.sealed, commit, run)
            release.assert_not_called()

    def test_freeze_selection_across_attempts_and_failed_lookup(self):
        item = dict(name=FREEZE, id=991, expired=False, workflow_run={"head_sha": COMMIT, "id": int(RUN)})
        previous = dict(isDraft=True, tagName=TAG, isPrerelease=False)
        for artifacts, release, result in (([], None, ""), ([item], None, "991"), ([item], previous, "991"),
                                          ([], previous, "FROZEN_RELEASE_UNAVAILABLE"),
                                          ([dict(item, expired=True)], previous, "FROZEN_RELEASE_UNAVAILABLE"),
                                          ([item, item], None, "AMBIGUOUS_FROZEN_RELEASE"),
                                          ([dict(item, workflow_run={"id": 702, "head_sha": COMMIT})], previous, "FROZEN_RELEASE_IDENTITY_MISMATCH"),
                                          ([dict(item, workflow_run={"id": 701, "head_sha": "b" * 40})], None, "FROZEN_RELEASE_IDENTITY_MISMATCH")):
            with self.subTest(result=result):
                response = canonical(dict(artifacts=artifacts, total_count=len(artifacts)))
                with patch.object(self.ci, "release", return_value=release), patch.object(self.ci, "gh", return_value=response) as gh:
                    if result.isupper():
                        with self.assertRaisesRegex(DeployError, result):
                            self.ci.find_freeze(TAG, COMMIT, RUN, 23, 2)
                    else:
                        self.assertEqual(self.ci.find_freeze(TAG, COMMIT, RUN, 23, 2),
                                         (FREEZE, result, "" if result else str(23 * 65536 + 2)))
                    self.assertIn(f"/actions/runs/{RUN}/artifacts?name={FREEZE}&", gh.call_args.args[1])
        with patch.object(self.ci, "gh", side_effect=DeployError("CI_COMMAND_FAILED_GH_API")), patch.object(self.ci, "release") as release:
            with self.assertRaisesRegex(DeployError, "CI_COMMAND_FAILED_GH_API"):
                self.ci.find_freeze(TAG, COMMIT, RUN, 23, 2)
            release.assert_not_called()

    def test_signature_lost_before_freeze_burns_sequence_and_frozen_retry_cannot_sign(self):
        item = dict(name=FREEZE, id=991, expired=False, workflow_run={"head_sha": COMMIT, "id": int(RUN)})
        records = {"artifacts": [], "total_count": 0}
        with patch.object(self.ci, "release", return_value=None), patch.object(self.ci, "gh", side_effect=lambda *args: canonical(records)):
            def plan(number, attempt):
                return self.ci.find_freeze(TAG, COMMIT, RUN, number, attempt)
            first, retry = plan(9, 1), plan(9, 2)
            self.assertEqual((first[1], retry[1]), ("", ""))
            self.assertEqual((int(first[2]), int(retry[2])), (9 * 65536 + 1, 9 * 65536 + 2))
            self.assertLess(int(plan(9, 65535)[2]), int(plan(10, 1)[2]))
            self.assertEqual(int(plan(2**48 - 1, 65535)[2]), 2**64 - 1)
            for values in ((9, 65536), (9, 0), (0, 1), (2**48, 1)):
                with self.assertRaisesRegex(DeployError, "CLI_CATALOG_SEQUENCE_EXHAUSTED"):
                    plan(*values)
            records.update(artifacts=[item], total_count=1)
            self.assertEqual(plan(9, 3), (FREEZE, "991", ""))

    def test_release_lookup_requires_affirmative_absence(self):
        with patch.object(self.ci, "gh", return_value=canonical({"data": {"repository": {"release": None}}})):
            self.assertIsNone(self.ci.release(TAG))
        for reply in ({"data": {"repository": None}}, {"data": {"repository": {"release": None}}, "errors": ["interrupted"]}):
            with patch.object(self.ci, "gh", return_value=canonical(reply)), self.assertRaisesRegex(DeployError, "RELEASE_METADATA_UNAVAILABLE"):
                self.ci.release(TAG)

    def test_release_resolves_graphql_database_id_then_rest_numeric_asset_id(self):
        gql = {"data": {"repository": {"release": {"databaseId": 719}}}}
        rest = {"id": 719, "tag_name": TAG, "draft": True, "prerelease": False,
                "assets": [{"name": "install.sh", "node_id": "RA_kwDOexample", "id": 451, "size": 0, "state": "starter"}]}
        with patch.object(self.ci, "gh", side_effect=[canonical(gql), canonical(rest)]) as gh:
            info = self.ci.release(TAG)
            self.assertEqual((info["databaseId"], info["assets"][0]["id"]), (719, 451))
            gh.assert_called_with("api", f"repos/{self.ci.REPO}/releases/719")

    def test_reserved_bundle_starter_renews_unpinned_sequence_and_recovers(self):
        server = DraftServer()
        server.created = True
        for name, content in self.files.items():
            server.put(name, content)
        manifest = json.loads(self.files[self.ci.MANIFEST])
        release_id = TAG + "-" + COMMIT
        bundle = "deployment-bundle-" + release_id + ".tar.gz"
        server.put(bundle, b"", "starter")
        asset_id = server.rows[bundle]["id"]
        # Full rerun revisits the already-finished draft job before the failed production job.
        with patch.object(self.ci, "release", side_effect=server.view), patch.object(self.ci, "gh", side_effect=server.gh):
            self.draft()
        self.assertEqual(server.deleted, [])
        self.assertEqual(server.uploads, [])
        previous = dict(release=release_id, phase="RESERVED", sequence=18, bundle_sha256=None,
                        busy=False, source_run=RUN, manifest_sha256=hashlib.sha256(canonical(manifest)).hexdigest())
        (self.root / "config/deploy-production.json").write_bytes(b"{}")
        lease = Mock()
        lease.reserve.return_value = dict(previous, sequence=19)
        lease.wait.return_value = dict(previous, phase="COMPLETE", sequence=19)
        with patch.object(self.ci, "command", return_value=COMMIT.encode()), patch.object(self.ci, "gh", side_effect=server.gh), \
                patch.object(self.ci, "release", side_effect=server.view), patch.object(self.ci, "Remote", return_value=lease), \
                patch.object(self.ci, "verify_cli_catalog"), patch.object(self.ci, "frozen_bundle") as sign:
            sign.side_effect = lambda root, assets, m, state, output, source: output.write_bytes(f"signed {state['sequence']}".encode())
            blocked = [dict(previous, **change) for change in ({"bundle_sha256": "b" * 64}, {"busy": True}, {"source_run": "777"},
                                                               {"manifest_sha256": "c" * 64}, {"phase": "SERVICE_READY"})]
            blocked.extend({k: v for k, v in previous.items() if k != missing} for missing in ("busy", "bundle_sha256", "source_run", "sequence"))
            for i, state in enumerate(blocked):
                lease.status.return_value = state
                with self.assertRaisesRegex(DeployError, "BUNDLE_STARTER_CONFLICT"):
                    self.ci.deploy(TAG, self.root / f"blocked-{i}", self.root, RUN)
                lease.reserve.assert_not_called()
                sign.assert_not_called()
                self.assertEqual(server.deleted, [])
            lease.status.return_value = previous
            lease.reserve.return_value = previous
            with self.assertRaisesRegex(DeployError, "BUNDLE_STARTER_CONFLICT"):
                self.ci.deploy(TAG, self.root / "stale-renewal", self.root, RUN)
            sign.assert_not_called()
            self.assertEqual(server.deleted, [])
            lease.reserve.reset_mock()
            lease.reserve.return_value = dict(previous, sequence=19)
            self.ci.deploy(TAG, self.root / "recovered", self.root, RUN)
        lease.reserve.assert_called_once_with(manifest, renew=True)
        self.assertEqual(server.contents[bundle], b"signed 19")
        self.assertEqual(server.deleted, [asset_id])
        self.assertEqual(server.uploads, [bundle])

    def test_owner_resume_recognizes_empty_starter_manifest(self):
        owner = load_script("release")
        data = dict(isDraft=True, assets=[dict(name=self.ci.MANIFEST, size=0, state="starter")])
        result = subprocess.CompletedProcess([], 0, json.dumps(data), "")
        with patch.object(owner.subprocess, "run", return_value=result), patch.object(owner, "gh") as gh:
            self.assertIsNone(owner.release_manifest(TAG))
            gh.assert_not_called()

    def test_workflow_reads_by_id_and_keeps_staging_separate_from_frozen_files(self):
        workflow = (SCRIPTS.parent / ".github/workflows/release.yml").read_text(encoding="utf-8")
        build, release = workflow.split("\n  release:\n")
        self.assertIn("bash scripts/validate-local.sh cli", build)
        self.assertIn("cli/tests/completion_workflow.py", build)
        self.assertIn("pattern: build-*", release)
        locator = release.index("release-ci.py find-freeze")
        signing = release.index("Sign both tested standalone CLI archives")
        freezing = release.index("id: freeze\n")
        download = release.index("artifact-ids: ${{ steps.frozen.outputs.id || steps.freeze.outputs.artifact-id")
        self.assertLess(locator, signing)
        self.assertLess(signing, freezing)
        self.assertLess(freezing, download)
        self.assertNotIn("overwrite: true", release)
        self.assertIn("merge-multiple: true", release[download:release.index("path: sealed", download)])
        self.assertIn('--run-number "$GITHUB_RUN_NUMBER" --run-attempt "$GITHUB_RUN_ATTEMPT"', release[locator:signing])
        self.assertIn("if: steps.frozen.outputs.id == ''", release[signing:release.index("env:", signing)])
        catalog = release.index("Sign the CLI catalog", signing)
        self.assertIn("if: steps.frozen.outputs.id == ''", release[catalog:release.index("env:", catalog)])
        self.assertIn('CLI_CATALOG_SEQUENCE: ${{ steps.frozen.outputs.sequence }}', release[catalog:freezing])


if __name__ == "__main__":
    unittest.main()
