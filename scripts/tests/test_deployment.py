"""Deployment trust, state/recovery and CLI regression tests. No production writes."""
import base64
import copy
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
from deploy.common import DeployError, atomic_json, canonical, digest, extract, identity, loads
from deploy.manifest import build
from deploy.client import Remote
if os.name == "posix":
    import pwd
    from deploy import migration
    from deploy.controller import Controller


def load_script(name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), SCRIPTS / (name + ".py"))
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


class OwnerCLI(unittest.TestCase):
    def setUp(self):
        self.cli = load_script("release")

    def test_status_query_transient_failure_recovers_without_dispatch(self):
        with patch.object(self.cli, "gh", side_effect=[DeployError("COMMAND_FAILED: gh"), '{"status":"in_progress"}']) as gh, patch.object(self.cli.time, "sleep"):
            self.assertEqual(self.cli.gh_status_query("run", "view", "123", fields="status")["status"], "in_progress")
        self.assertEqual(gh.call_count, 2)
        self.assertTrue(all(call.args[:2] == ("run", "view") for call in gh.call_args_list))

    def test_status_query_timeout_is_bounded_and_reports_unknown_state(self):
        with patch.object(self.cli, "gh", side_effect=DeployError("COMMAND_TIMEOUT: gh")) as gh, patch.object(self.cli.time, "sleep"), self.assertRaisesRegex(DeployError, "STATUS_QUERY_UNAVAILABLE_QUERY_STATUS"):
            self.cli.gh_status_query("run", "view", "123", fields="status")
        self.assertEqual(gh.call_count, 3)
        self.assertTrue(all(call.kwargs["timeout"] == 30 for call in gh.call_args_list))

    def test_bad_status_output_retries_without_treating_it_as_an_empty_list(self):
        responses = ['[{"databaseId":', '[{}]', '[{"databaseId":42}]']
        with patch.object(self.cli, "gh", side_effect=responses), patch.object(self.cli.time, "sleep") as sleep:
            self.assertEqual(self.cli.gh_status_query("run", "list", fields="databaseId"), [{"databaseId": 42}])
        self.assertEqual(sleep.call_args_list, [unittest.mock.call(1), unittest.mock.call(2)])

    def test_preflight_missing_fields_stops_before_publish(self):
        with patch.object(self.cli, "gh", return_value='[{}]') as query, patch.object(self.cli.time, "sleep"):
            with self.assertRaisesRegex(DeployError, "STATUS_QUERY_UNAVAILABLE_QUERY_STATUS"):
                self.cli.check_outstanding_runs("a" * 40)
            self.assertEqual(query.call_count, 3)
            self.assertTrue(all(c.args[:2] == ("run", "list") for c in query.call_args_list))

    def test_invalid_attempt_does_not_select_a_previous_run(self):
        with patch.object(self.cli, "gh", side_effect=['{"attempt":null}', '{"attempt":2}']), patch.object(self.cli.time, "sleep"):
            self.assertEqual(self.cli.gh_status_query("run", "view", "123", fields="attempt"), {"attempt": 2})

    def test_status_retry_cannot_be_used_for_dispatch(self):
        with patch.object(self.cli, "gh") as gh, self.assertRaisesRegex(DeployError, "STATUS_QUERY_ONLY"):
            self.cli.gh_status_query("workflow", "run", "production-release.yml", fields="status")
        gh.assert_not_called()

    def test_dirty_tree_fails_before_remote_mutation(self):
        with patch.object(self.cli, "git", return_value=" M changed") as git:
            with self.assertRaisesRegex(DeployError, "WORKTREE_NOT_CLEAN"):
                self.cli.preflight()
            self.assertEqual(git.call_args_list[0].args, ("status", "--porcelain"))
            self.assertEqual(git.call_count, 1)

    def test_another_tag_build_is_busy_before_server_reservation(self):
        with patch.object(self.cli, "gh", return_value=json.dumps([{"headSha": "b" * 40, "headBranch": "v0.2.14", "status": "in_progress", "event": "push", "workflowName": "release"}])):
            with self.assertRaisesRegex(DeployError, "BUSY"):
                self.cli.check_outstanding_runs("a" * 40)

    def test_publish_dry_run_never_tags_or_pushes(self):
        with patch.object(sys, "argv", ["release.py", "publish", "--dry-run"]), patch.object(self.cli, "preflight", return_value=({"android_version_code": 30}, "a" * 40, "v0.2.15")), patch.object(self.cli, "git") as git:
            self.cli.main()
            git.assert_not_called()

    def test_resume_watch_excludes_older_run_and_wrong_source(self):
        rows = [{"databaseId": 1, "headSha": "a" * 40, "event": "workflow_dispatch", "url": "old"}, {"databaseId": 2, "headSha": "b" * 40, "event": "workflow_dispatch", "url": "wrong"}]
        valid = {"databaseId": 3, "headSha": "a" * 40, "event": "workflow_dispatch", "url": "new"}
        with patch.object(self.cli, "gh", side_effect=[json.dumps(rows), json.dumps(rows + [valid])]) as gh, patch.object(self.cli.time, "sleep"), patch("sys.stdout", new_callable=io.StringIO) as out:
            self.cli.watch("v0.2.15-" + "a" * 40, "a" * 40, "production-release.yml", no_wait=True, exclude={1}, event="workflow_dispatch")
            self.assertIn("new", out.getvalue())
            self.assertNotIn("old", out.getvalue())
            self.assertEqual(gh.call_count, 2)

    def test_resume_before_reservation_reruns_original_build(self):
        cli = self.cli
        def gh(*args, timeout=None):
            self.assertEqual(timeout, 30 if args[:2] in {("run", "list"), ("run", "view")} else None)
            if args[0] == "api":
                return json.dumps({"object": {"type": "commit", "sha": "a" * 40}})
            if args[:2] == ("run", "list"):
                return json.dumps([{"databaseId": 7, "headSha": "a" * 40, "event": "push", "status": "completed"}])
            if args[:2] == ("run", "view"):
                return '{"attempt":1}'
            return ""
        fake_remote = unittest.mock.Mock()
        fake_remote.status.side_effect = DeployError("UNKNOWN_RELEASE")
        with patch.object(sys, "argv", ["release.py", "resume", "--release", "v0.2.15-" + "a" * 40]), patch.object(cli, "remote", return_value=fake_remote), patch.object(cli, "release_manifest", return_value=None), patch.object(cli, "gh", side_effect=gh) as calls, patch.object(cli, "watch") as watch:
            cli.main()
            self.assertIn(unittest.mock.call("run", "rerun", "7", "--failed"), calls.call_args_list)
            self.assertEqual(watch.call_args.args[2], "release.yml")
            self.assertEqual(watch.call_args.kwargs["min_attempt"], 2)

    def test_resume_complete_is_success_without_dispatch(self):
        fake = unittest.mock.Mock()
        fake.status.return_value = {"release": "v0.2.15-" + "a" * 40, "phase": "COMPLETE"}
        with patch.object(sys, "argv", ["release.py", "resume", "--release", "v0.2.15-" + "a" * 40]), patch.object(self.cli, "remote", return_value=fake), patch.object(self.cli, "gh", return_value=json.dumps({"object": {"type": "commit", "sha": "a" * 40}})) as gh:
            self.cli.main()
            self.assertEqual(gh.call_count, 1)
            fake.step.assert_not_called()

    def test_resume_existing_draft_without_lease_uses_main_and_old_product(self):
        cli = self.cli
        fake = unittest.mock.Mock()
        fake.status.side_effect = DeployError("UNKNOWN_RELEASE")
        def gh(*args, timeout=None):
            self.assertEqual(timeout, 30 if args[:2] == ("run", "list") else None)
            if args[0] == "api":
                return json.dumps({"object": {"type": "commit", "sha": "a" * 40}})
            if args[:2] == ("run", "list"):
                return '[{"databaseId":7}]'
            return ""
        with patch.object(sys, "argv", ["release.py", "resume", "--release", "v0.2.15-" + "a" * 40]), patch.object(cli, "remote", return_value=fake), patch.object(cli, "release_manifest", return_value=manifest()), patch.object(cli, "sync_reviewed_main", return_value="b" * 40), patch.object(cli, "gh", side_effect=gh) as calls, patch.object(cli, "watch") as watch:
            cli.main()
        dispatch = next(call for call in calls.call_args_list if call.args[:2] == ("workflow", "run"))
        self.assertEqual(dispatch.args[:7], ("workflow", "run", "production-release.yml", "--ref", "main", "-f", "tag=v0.2.15"))
        self.assertIn("request_id=" + watch.call_args.kwargs["request_id"], dispatch.args)
        self.assertIn("source_run=123", dispatch.args)
        self.assertIn("expected_automation_commit=" + "b" * 40, dispatch.args)
        self.assertFalse(any(call.args[:2] == ("run", "rerun") for call in calls.call_args_list))
        self.assertEqual(watch.call_args.args[:2], ("v0.2.15-" + "a" * 40, "a" * 40))
        self.assertEqual(watch.call_args.kwargs["automation_commit"], "b" * 40)

    def test_resume_manifest_mismatch_prevents_sync_and_dispatch(self):
        cli = self.cli
        fake = unittest.mock.Mock()
        fake.status.side_effect = DeployError("UNKNOWN_RELEASE")
        with patch.object(sys, "argv", ["release.py", "resume", "--release", "v0.2.15-" + "a" * 40]), patch.object(cli, "remote", return_value=fake), patch.object(cli, "gh", return_value=json.dumps({"object": {"type": "commit", "sha": "a" * 40}})), patch.object(cli, "release_manifest", return_value=manifest("b" * 40)), patch.object(cli, "sync_reviewed_main") as sync, self.assertRaises(SystemExit):
            cli.main()
        sync.assert_not_called()

    def test_manifest_network_error_does_not_look_like_missing_draft(self):
        result = subprocess.CompletedProcess([], 1, "", "connection timed out")
        with patch.object(self.cli.subprocess, "run", return_value=result), self.assertRaisesRegex(DeployError, "RELEASE_METADATA_UNAVAILABLE"):
            self.cli.release_manifest("v0.2.15")

    def test_watch_recovery_run_uses_automation_sha_and_original_release_status(self):
        cli = self.cli
        rows = [{"databaseId": 8, "headSha": "b" * 40, "event": "workflow_dispatch", "url": "recovery"}]
        fake = unittest.mock.Mock()
        fake.status.return_value = {"phase": "COMPLETE"}
        with patch.object(cli, "gh", side_effect=[json.dumps(rows), '{"status":"completed","conclusion":"success","attempt":1}']), patch.object(cli, "remote", return_value=fake):
            cli.watch("v0.2.15-" + "a" * 40, "a" * 40, "production-release.yml", automation_commit="b" * 40, event="workflow_dispatch")
        fake.status.assert_called_once_with("v0.2.15-" + "a" * 40)

    def test_watch_nonce_does_not_follow_another_release_on_same_main(self):
        cli = self.cli
        rows = [{"databaseId": 8, "headSha": "b" * 40, "event": "workflow_dispatch", "url": "wrong", "displayTitle": "Deploy v0.2.16 request:other"}, {"databaseId": 9, "headSha": "c" * 40, "event": "workflow_dispatch", "url": "correct", "displayTitle": "Deploy v0.2.15 request:own"}]
        with patch.object(cli, "gh", return_value=json.dumps(rows)), patch("sys.stdout", new_callable=io.StringIO) as out:
            cli.watch("v0.2.15-" + "a" * 40, "a" * 40, "production-release.yml", no_wait=True, automation_commit="b" * 40, event="workflow_dispatch", request_id="own")
        self.assertIn("correct", out.getvalue())
        self.assertNotIn("wrong", out.getvalue())


class RecoverySource(unittest.TestCase):
    def setUp(self):
        self.ci = load_script("release-ci")

    def simulate(self, event, ref, read_only=False, original_commit="a" * 40, expected_automation=None):
        ci = self.ci
        m = manifest()
        def command(args, **kwargs):
            if args[:3] == ["git", "rev-parse", "HEAD"]:
                return ("b" * 40).encode()
            if args[:2] == ["git", "rev-parse"]:
                return ("a" * 40).encode()
            return b""
        def gh(*args):
            if args[:2] == ("release", "download"):
                (Path(args[args.index("--dir") + 1]) / "deployment-manifest.json").write_bytes(canonical(m))
                return b""
            return canonical({"head_sha": original_commit, "event": "push", "path": ".github/workflows/release.yml"})
        with patch.dict(os.environ, {"GITHUB_EVENT_NAME": event, "GITHUB_REF": ref}), patch.object(ci, "command", side_effect=command), patch.object(ci, "gh", side_effect=gh), patch.dict(os.environ, {"GITHUB_OUTPUT": ""}):
            return ci.check_source("v0.2.15", read_only, "123", expected_automation)

    def test_reviewed_main_preserves_original_product_identity(self):
        result = self.simulate("workflow_dispatch", "refs/heads/main")
        self.assertEqual(result["source_commit"], "a" * 40)
        self.assertEqual(result["automation_commit"], "b" * 40)

    def test_unreviewed_branch_cannot_deploy(self):
        with self.assertRaisesRegex(DeployError, "REVIEWED_AUTOMATION_REF_REQUIRED"):
            self.simulate("workflow_dispatch", "refs/heads/topic")

    def test_branch_read_only_rehearsal_retains_original_identity(self):
        self.assertEqual(self.simulate("workflow_dispatch", "refs/heads/topic", True)["source_commit"], "a" * 40)

    def test_original_build_run_mismatch_rejected(self):
        with self.assertRaisesRegex(DeployError, "ORIGINAL_BUILD_RUN_MISMATCH"):
            self.simulate("workflow_dispatch", "refs/heads/main", original_commit="c" * 40)

    def test_main_advancing_before_dispatch_is_explicitly_rejected(self):
        with self.assertRaisesRegex(DeployError, "AUTOMATION_COMMIT_CHANGED"):
            self.simulate("workflow_dispatch", "refs/heads/main", expected_automation="c" * 40)

    def test_draft_manifest_source_run_must_match_before_ssh_access(self):
        ci = self.ci
        def gh(*args):
            (Path(args[args.index("--dir") + 1]) / "deployment-manifest.json").write_bytes(canonical(manifest()))
            return b""
        with patch.object(ci, "gh", side_effect=gh), patch.object(ci, "command", return_value=("a" * 40).encode()), self.assertRaisesRegex(DeployError, "ORIGINAL_BUILD_RUN_MISMATCH"):
            ci.verified_manifest("v0.2.15", SCRIPTS.parent, "456")

    def test_tag_with_shell_metacharacters_rejected(self):
        with self.assertRaisesRegex(DeployError, "INVALID_RELEASE_TAG"):
            self.ci.check_source("v0.2.15;id")

    def test_deploy_checks_product_checkout_instead_of_automation_head(self):
        ci = self.ci
        m = manifest()
        fake = unittest.mock.Mock()
        fake.status.return_value = {"release": None, "phase": "IDLE"}
        fake.reserve.return_value = {"release": identity(m), "phase": "COMPLETE"}
        def gh(*args):
            if args[:2] == ("release", "download"):
                (Path(args[args.index("--dir") + 1]) / "deployment-manifest.json").write_bytes(canonical(m))
            return b""
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "product"
            source.mkdir()
            with patch.object(ci, "gh", side_effect=gh), patch.object(ci, "command", return_value=("a" * 40).encode()) as git, patch.object(ci, "build", return_value=m) as build, patch.object(ci, "Remote", return_value=fake), patch.object(ci, "release", return_value={"assets": []}), patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}):
                ci.deploy("v0.2.15", Path(directory) / "work", source)
            self.assertEqual(git.call_args.kwargs["cwd"], source.resolve())
            self.assertEqual(build.call_args.args[0], source.resolve())

    def test_frozen_bundle_uses_original_website_and_tools(self):
        ci = self.ci
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            product, automation = root / "product", root / "automation"
            for path, content in [(product, b"original website"), (automation, b"new main website")]:
                (path / "website/dist").mkdir(parents=True)
                (path / "website/dist/index.html").write_bytes(content)
            assets = root / "assets"
            assets.mkdir()
            (assets / "fixture.bin").write_bytes(b"original artifact")
            work = root / "work"
            work.mkdir()
            def command(args, **kwargs):
                if "--output" in args:
                    destination = Path(args[args.index("--output") + 1])
                    if destination.suffix == ".json":
                        destination.write_bytes(b"{}")
                    else:
                        destination.mkdir(parents=True)
                return b""
            output = work / "bundle.tar.gz"
            with patch.object(ci, "ROOT", automation), patch.object(ci, "command", side_effect=command) as commands:
                ci.frozen_bundle(work, assets, manifest(), {"sequence": 26}, output, product)
            with tarfile.open(output) as archive:
                self.assertEqual(archive.extractfile("site/index.html").read(), b"original website")
                self.assertEqual(archive.extractfile("assets/fixture.bin").read(), b"original artifact")
            self.assertTrue(all(Path(call.args[0][1]).is_relative_to(product) for call in commands.call_args_list))


class ReleaseAssets(unittest.TestCase):
    def test_existing_different_attachment_never_overwritten(self):
        ci = load_script("release-ci")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            asset = root / "asset.bin"
            asset.write_bytes(b"expected")
            def download(*args):
                directory = Path(args[args.index("--dir") + 1])
                (directory / asset.name).write_bytes(b"different")
            with patch.object(ci, "release", return_value={"assets": [{"name": asset.name}]}), patch.object(ci, "gh", side_effect=download) as gh:
                with self.assertRaisesRegex(DeployError, "RELEASE_ASSET_CONFLICT"):
                    ci.attach("v0.2.15", asset, root)
                self.assertFalse(any("upload" in call.args for call in gh.call_args_list))

    def test_existing_same_attachment_is_reused(self):
        ci = load_script("release-ci")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            asset = root / "asset.bin"
            asset.write_bytes(b"expected")
            def download(*args):
                directory = Path(args[args.index("--dir") + 1])
                (directory / asset.name).write_bytes(asset.read_bytes())
            with patch.object(ci, "release", return_value={"assets": [{"name": asset.name}]}), patch.object(ci, "gh", side_effect=download) as gh:
                ci.attach("v0.2.15", asset, root)
                self.assertEqual(gh.call_count, 1)


def manifest(commit="a" * 40):
    version = "0.2.15"
    names = [f"djhx-memo-{version}-{s}" for s in ["windows-x64-setup.exe", "windows-x64-setup.exe.sig", "android.apk", "linux-amd64.deb", "web.tar.gz"]]
    names += [f"djhx-memo-server-{version}-linux-amd64.tar.gz"]
    return {"version": version, "tag": "v" + version, "commit": commit, "source_run": "123",
            "files": {n: {"size": 1, "sha256": "b" * 64} for n in names},
            "server_migrations": [{"version": 1, "sha256": "c" * 64}], "protocols": [2]}


def reserve_request(m, **extra):
    return {"op": "reserve", "manifest": m, "manifest_sha256": hashlib.sha256(canonical(m)).hexdigest(), "expected_phase": "DRAFT_READY", **extra}


class Primitives(unittest.TestCase):
    def test_identity_complete_and_strict(self):
        self.assertEqual(identity(manifest()), "v0.2.15-" + "a" * 40)
        for change in [dict(tag="v0.1.1"), dict(commit="../x"), dict(source_run="0"), dict(protocols=[3]), dict(server_migrations=[]), dict(version="00.2.15"), dict(files={})]:
            m = manifest()
            m.update(change)
            with self.subTest(change=change), self.assertRaises(DeployError):
                identity(m)

    def test_json_duplicate_and_bound(self):
        for raw in [b'{"op":1,"op":2}', b"[" * 65537, b"not json"]:
            with self.assertRaises(DeployError):
                loads(raw)

    def test_atomic_replacement(self):
        with tempfile.TemporaryDirectory() as temp:
            p = Path(temp) / "state.json"
            atomic_json(p, {"phase": "BEFORE"})
            atomic_json(p, {"phase": "AFTER"})
            self.assertEqual(loads(p.read_bytes()), {"phase": "AFTER"})
            self.assertEqual(len(list(Path(temp).iterdir())), 1)

    def archive_case(self, names, types=None, size=1):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        archive = root / "file.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            for i, name in enumerate(names):
                item = tarfile.TarInfo(name)
                item.type = (types or [tarfile.REGTYPE] * len(names))[i]
                item.linkname = "/etc/shadow"
                item.size = size if item.isfile() else 0
                tar.addfile(item, io.BytesIO(b"x" * size) if item.isfile() else None)
        return archive, root / "result"

    def test_archive_valid(self):
        src, out = self.archive_case(["a/b", "c"])
        extract(src, out)
        self.assertEqual((out / "a/b").read_bytes(), b"x")

    def test_archive_reject_paths_links_duplicates(self):
        cases = [(["../escape"], None), (["/etc/passwd"], None), (["a\\b"], None), (["C:/x"], None), (["a", "a"], None), (["a"], [tarfile.SYMTYPE]), (["a"], [tarfile.LNKTYPE]), (["a"], [tarfile.FIFOTYPE])]
        for names, types in cases:
            with self.subTest(names=names, types=types), self.assertRaises(DeployError):
                src, out = self.archive_case(names, types)
                extract(src, out)
                self.assertFalse(out.exists())

    def test_archive_total_bound(self):
        src, out = self.archive_case(["a", "b"], size=3)
        with self.assertRaisesRegex(DeployError, "ARCHIVE_TOO_LARGE"):
            extract(src, out, max_size=5)

    def test_manifest_derives_actual_ordered_migrations(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "config").mkdir()
            (root / "server/migrations").mkdir(parents=True)
            atomic_json(root / "config/release.json", {"version": "0.2.15"})
            (root / "server/store.go").write_text('var migrationNames = [...]string{"migrations/one.sql", "migrations/two.sql"}')
            for name in ["one", "two", "ignored"]:
                (root / f"server/migrations/{name}.sql").write_bytes(name.encode())
            assets = root / "assets"
            assets.mkdir()
            for name in manifest()["files"]:
                (assets / name).write_bytes(b"x")
            result = build(root, assets, "a" * 40, 123)
            self.assertEqual([v["sha256"] for v in result["server_migrations"]], [hashlib.sha256(v).hexdigest() for v in [b"one", b"two"]])

    def test_status_can_return_failure_state(self):
        c = {"ssh_host": "example.com", "ssh_port": 22, "ssh_user": "deploy"}
        result = subprocess.CompletedProcess([], 0, b'{"phase":"RESERVED","error":"FAILED"}', b"")
        with patch("deploy.client.subprocess.run", return_value=result):
            self.assertEqual(Remote(c).status()["error"], "FAILED")


@unittest.skipUnless(os.name == "posix", "POSIX root controller primitives")
class StateMachine(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.database = self.root / "db.sqlite"
        with sqlite3.connect(self.database) as db:
            db.execute("PRAGMA user_version=1")
            db.execute("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,checksum TEXT)")
            db.execute("INSERT INTO schema_migrations VALUES(1,?)", ("c" * 64,))
        feed = self.root / "feed/stable"
        feed.mkdir(parents=True)
        atomic_json(feed / "current.json", {"payload_base64": base64.b64encode(b'{"sequence":"25","targets":{"windows":{"version":"0.2.14"}}}').decode()})
        self.c = {"state_root": str(self.root / "state"), "releases_root": str(self.root / "releases"), "upload_root": str(self.root / "uploads"), "upload_user": pwd.getpwuid(os.getuid()).pw_name, "lock": str(self.root / "lock"), "database": str(self.database), "feed_root": str(self.root / "feed"), "controller_entry": "/fixed-controller", "public_origin": "https://example.com"}
        self.ctrl = Controller(self.c)
        self.m = manifest()

    def reserve(self):
        return self.ctrl.reserve(reserve_request(self.m))

    def req(self, op, state, **extra):
        return {"op": op, "release": state["release"], "manifest_sha256": state["manifest_sha256"], "source_run": "123", "expected_phase": state["phase"], **extra}

    def test_catalog_requires_every_asset_for_its_frozen_release(self):
        self.ctrl.c["validator"] = "/test/validator"
        stable = self.root / "updates/stable"
        stable.mkdir(parents=True)
        for version, needs_deb in [("0.3.1", False), ("0.3.2", True), ("0.10.0", True)]:
            targets = dict.fromkeys(["windows-x86_64-nsis", "android-universal-apk"],
                                    {"version": version, "commit": "a" * 40})
            if needs_deb:
                targets["linux-x86_64-deb"] = targets["windows-x86_64-nsis"]
            state = {"sequence": 28, "manifest": {"version": version, "commit": "a" * 40}}
            def write_catalog(withdrawn=()):
                payload = canonical({"sequence": "28", "targets": targets, "withdrawn": withdrawn})
                for name in ("current.json", "catalog-28.json"):
                    atomic_json(stable / name, {"payload_base64": base64.b64encode(payload).decode()})
            write_catalog()
            with self.subTest(version=version), patch.object(self.ctrl, "tree", return_value=self.root), patch("deploy.controller.run") as validate:
                self.ctrl.validate_catalog(state)
                args = validate.call_args.args[0]
                self.assertEqual(args.count("--asset"), len(targets))
                if needs_deb:
                    self.assertIn(self.root / "assets" / f"djhx-memo-{version}-linux-amd64.deb", args)
                    write_catalog([f"{target}@0.2.15" for target in targets])
                    self.ctrl.validate_catalog(state)
                    for target in targets:
                        with self.subTest(withdrawn=target):
                            write_catalog([f"{target}@{version}"])
                            with self.assertRaisesRegex(DeployError, "CATALOG_TARGET_WITHDRAWN"):
                                self.ctrl.validate_catalog(state)
                    del targets["linux-x86_64-deb"]
                    write_catalog()
                    with self.assertRaisesRegex(DeployError, "CATALOG_TARGET_MISMATCH"):
                        self.ctrl.validate_catalog(state)

    def test_reservation_idempotent_and_renew_burns_sequence(self):
        first = self.reserve()
        self.assertEqual(first["sequence"], 26)
        self.assertEqual(self.reserve()["sequence"], 26)
        self.assertEqual(self.ctrl.reserve(reserve_request(self.m, renew_unfrozen=True))["sequence"], 27)
        self.assertEqual(self.ctrl.live_sequence(), 25)

    def test_reservation_repairs_interrupted_lease_and_upload_directory(self):
        state = self.reserve()
        (self.ctrl.root / "lease.json").unlink()
        (self.ctrl.uploads / state["release"]).rmdir()
        self.assertEqual(self.ctrl.status()["release"], state["release"])
        self.reserve()
        self.assertTrue((self.ctrl.root / "lease.json").is_file())
        self.assertTrue((self.ctrl.uploads / state["release"]).is_dir())

    def test_interrupted_pending_link_is_completed_for_same_target(self):
        destination = self.root / "current"
        target = self.root / "next"
        pending = destination.with_name(".current.deploy-link-" + hashlib.sha256(str(target).encode()).hexdigest()[:16])
        pending.symlink_to(target)
        self.ctrl.link(destination, target)
        self.assertEqual(os.readlink(destination), str(target))
        self.assertFalse(pending.is_symlink())

    def test_other_release_busy(self):
        self.reserve()
        with self.assertRaisesRegex(DeployError, "BUSY"):
            self.ctrl.reserve(reserve_request(manifest("d" * 40)))

    def test_older_release_cannot_reserve_after_higher_live_version(self):
        atomic_json(self.root / "feed/stable/current.json", {"payload_base64": base64.b64encode(b'{"sequence":"26","targets":{"windows":{"version":"0.2.16"}}}').decode()})
        with self.assertRaisesRegex(DeployError, "RELEASE_VERSION_NOT_INCREASING"):
            self.reserve()

    def test_identity_conflict_same_release(self):
        self.reserve()
        m = copy.deepcopy(self.m)
        m["source_run"] = "124"
        with self.assertRaisesRegex(DeployError, "IDENTITY_CONFLICT"):
            self.ctrl.reserve(reserve_request(m))

    def test_schema_and_checksum_gate_before_reservation(self):
        for migrations, error in [([{"version": 1, "sha256": "f" * 64}], "PREFIX"), (self.m["server_migrations"] + [{"version": 2, "sha256": "e" * 64}], "APPROVAL")]:
            m = copy.deepcopy(self.m)
            m["server_migrations"] = migrations
            with self.assertRaisesRegex(DeployError, error):
                self.ctrl.reserve(reserve_request(m))
        self.assertIsNone(self.ctrl.active())

    def migration_fixture(self):
        binary = self.root / "server"
        binary.write_bytes(b"old")
        self.c["binary"] = str(binary)
        self.m["server_migrations"].extend([{"version": 2, "sha256": "d" * 64},
                                           {"version": 3, "sha256": "e" * 64}])
        migration.authorize(self.ctrl, self.m, 1, digest(binary), 1)
        return binary

    def test_host_approval_binds_source_run_artifacts_binary_and_prefix(self):
        binary = self.migration_fixture()
        for name in ("source_run", "files", "server_migrations"):
            m = copy.deepcopy(self.m)
            if name == "source_run":
                m[name] = "124"
            elif name == "files":
                next(iter(m[name].values()))["size"] += 1
            else:
                m[name][-1]["sha256"] = "f" * 64
            with self.assertRaisesRegex(DeployError, "APPROVAL_MISMATCH"):
                self.ctrl.reserve(reserve_request(m))
        binary.write_bytes(b"changed")
        with self.assertRaisesRegex(DeployError, "APPROVAL_MISMATCH"):
            self.reserve()
        self.assertIsNone(self.ctrl.active())
        with self.assertRaisesRegex(DeployError, "REQUEST_FIELDS"):
            self.ctrl.reserve(reserve_request(self.m, approve=True))
        with self.assertRaisesRegex(DeployError, "UNKNOWN_OPERATION"):
            self.ctrl.request({"op": "authorize"})

    def test_approval_expires_or_is_revoked_before_maintenance(self):
        binary = self.migration_fixture()
        state = self.ctrl.read(self.reserve()["release"])
        with patch("deploy.migration.time.time", return_value=1e11):
            with self.assertRaisesRegex(DeployError, "EXPIRED"):
                self.ctrl.check_source(state)
        migration.permit_path(self.ctrl, state["release"]).unlink()
        with self.assertRaisesRegex(DeployError, "APPROVAL_REQUIRED"):
            self.ctrl.check_source(state)
        migration.authorize(self.ctrl, self.m, 1, digest(binary), 1)
        self.ctrl.check_source(state)
        with sqlite3.connect(self.database) as db:
            db.execute("PRAGMA user_version=2")
        with self.assertRaisesRegex(DeployError, "PREFIX"):
            self.ctrl.check_source(state)

    def test_interrupted_migration_requires_verified_local_forward_confirmation(self):
        self.migration_fixture()
        state = self.ctrl.read(self.reserve()["release"])
        state.update(phase="CATALOG_READY", switch_started=True, backup_complete=True,
                     backup_generation=1, maintenance=True)
        self.ctrl.save(state)
        migration.consume(self.ctrl, state)
        with patch.object(self.ctrl, "validate_catalog"), patch("deploy.controller.run") as command:
            with self.assertRaisesRegex(DeployError, "RECOVERY_REQUIRED"):
                self.ctrl.upgrade_service(state)
            command.assert_not_called()
            with self.assertRaisesRegex(DeployError, "NOT_PENDING"):
                migration.confirm_forward(self.ctrl, state["release"], "different")
            with patch.object(self.ctrl, "verify_recovery", side_effect=DeployError("BAD_RECEIPT")):
                with self.assertRaisesRegex(DeployError, "BAD_RECEIPT"):
                    migration.confirm_forward(self.ctrl, state["release"], state["manifest_sha256"])
            with patch.object(self.ctrl, "verify_recovery"), patch.object(self.ctrl, "health") as health:
                migration.confirm_forward(self.ctrl, state["release"], state["manifest_sha256"])
                health.assert_called_once()
                with self.assertRaisesRegex(DeployError, "NOT_PENDING"):
                    migration.confirm_forward(self.ctrl, state["release"], state["manifest_sha256"])
        result = self.ctrl.read(state["release"])
        self.assertTrue(result["service_installed"])
        self.assertFalse(result["maintenance"])

    def test_failed_cross_schema_switch_keeps_new_binary_and_maintenance(self):
        for failure in ("partial", "health", "receipt"):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                # Reset the isolated deployment state for each injected cut point.
                self.c.update(state_root=tmp, releases_root=tmp + "/releases", upload_root=tmp + "/stage")
                self.ctrl = Controller(self.c)
                self.m = manifest()
                with sqlite3.connect(self.database) as db:
                    db.execute("PRAGMA user_version=1")
                    db.execute("DELETE FROM schema_migrations WHERE version>1")
                binary = self.migration_fixture()
                state = self.ctrl.read(self.reserve()["release"])
                state.update(phase="CATALOG_READY", maintenance=True, backup_complete=True,
                             original_binary_sha256=digest(binary), runtime_sha256="oldargs", timer_active=True)
                recovery = self.ctrl.root / "recovery" / state["release"]
                (recovery / "attempt-000001").mkdir(parents=True)
                epoch = Path(tmp) / "epoch"
                epoch.write_bytes(b"identity")
                state["epoch_sha256"] = digest(epoch)
                web = Path(tmp) / "web"
                web.symlink_to(self.ctrl.releases / "old-web")
                self.c.update(service="test.service", backup_service="backup.service", backup_timer="backup.timer",
                              web=str(web), backup_script="snapshot", backup_export=tmp,
                              epoch=str(epoch), recovery_paths=[str(epoch)], recipient="test", service_user="test")
                candidate = self.ctrl.candidate(state)
                candidate.parent.mkdir(parents=True)
                candidate.write_bytes(b"candidate")
                calls = []
                def execute(args, **kwargs):
                    calls.append(args)
                    if args[0] == "runuser":
                        from datetime import datetime, timezone
                        day = datetime.now(timezone.utc).strftime("%Y-%m-%d")
                        (Path(tmp) / f"memo-paired-daily-{day}.cms").write_bytes(b"fresh")
                    if args == ["systemctl", "start", "test.service"]:
                        end = 2 if failure == "partial" else 3
                        with sqlite3.connect(self.database) as db:
                            db.execute(f"PRAGMA user_version={end}")
                            db.executemany("INSERT INTO schema_migrations VALUES(:version,:sha256)",
                                           self.m["server_migrations"][1:end])
                    return b"encrypted fixture"
                original = self.ctrl.save
                def save(s, event=None):
                    if failure == "receipt" and event == "SERVICE_INSTALLED":
                        raise OSError("injected state write failure")
                    original(s, event)
                with patch.object(self.ctrl, "validate_catalog"), patch.object(self.ctrl, "save", side_effect=save), \
                        patch.object(self.ctrl, "active_unit", return_value=False), \
                        patch.object(self.ctrl, "wait_health", side_effect=None if failure == "receipt" else DeployError("UNHEALTHY")), \
                        patch("deploy.controller.run", side_effect=execute):
                    with self.assertRaisesRegex(DeployError, "RECOVERY_REQUIRED"):
                        self.ctrl.upgrade_service(state)
                self.assertEqual(calls[-1], ["systemctl", "stop", "test.service"])
                self.assertEqual(binary.read_bytes(), b"candidate")
                self.assertTrue((self.ctrl.root / "maintenance.json").exists())
                self.assertFalse(state.get("service_installed"))
                self.assertEqual(state["backup_generation"], 2)
                self.ctrl.verify_recovery(state)
                (recovery / "attempt-000002/paired.cms").write_bytes(b"tampered")
                with self.assertRaisesRegex(DeployError, "RECOVERY_DIGEST_MISMATCH"):
                    self.ctrl.verify_recovery(state)

    def test_unknown_operation_and_extra_fields(self):
        with self.assertRaisesRegex(DeployError, "UNKNOWN_OPERATION"):
            self.ctrl.request({"op": "shell"})
        with self.assertRaisesRegex(DeployError, "REQUEST_FIELDS"):
            self.ctrl.reserve(reserve_request(self.m, command="sh"))

    def test_phase_cas_and_no_skip(self):
        state = self.reserve()
        with self.assertRaisesRegex(DeployError, "PHASE_CONFLICT"):
            self.ctrl.request(self.req("commit-feed", state))
        self.assertEqual(self.ctrl.read(state["release"])["phase"], "RESERVED")

    def test_pre_publication_verification_is_never_skipped(self):
        state = self.reserve()
        full = self.ctrl.read(state["release"])
        full["phase"] = "SERVICE_READY"
        self.ctrl.save(full)
        state = self.ctrl.status(state["release"])
        with patch("deploy.controller.run", return_value=b""):
            self.ctrl.request(self.req("verify-service", state))
        self.assertTrue(self.ctrl.status(state["release"])["busy"])
        with patch.object(self.ctrl, "health", side_effect=DeployError("SERVICE_NOT_ACTIVE")), self.assertRaisesRegex(DeployError, "SERVICE_NOT_ACTIVE"):
            self.ctrl.worker(state["release"])
        self.assertEqual(self.ctrl.status(state["release"])["phase"], "SERVICE_READY")
        self.assertEqual(self.ctrl.status(state["release"])["error"], "SERVICE_NOT_ACTIVE")

    def test_frozen_sequence_cannot_renew(self):
        state = self.reserve()
        full = self.ctrl.read(state["release"])
        full["bundle_sha256"] = "f" * 64
        self.ctrl.save(full)
        with self.assertRaisesRegex(DeployError, "CANNOT_RENEW"):
            self.ctrl.reserve(reserve_request(self.m, renew_unfrozen=True))

    def test_detached_worker_and_failure_ledger(self):
        state = self.reserve()
        with patch("deploy.controller.run", return_value=b"") as launch:
            self.ctrl.request(self.req("prepare", state, bundle_size=10, bundle_sha256="f" * 64))
            self.assertIn("systemd-run", launch.call_args.args[0])
        with patch.object(self.ctrl, "prepare", side_effect=DeployError("ASSET_MISMATCH")):
            with self.assertRaisesRegex(DeployError, "ASSET_MISMATCH"):
                self.ctrl.worker(state["release"])
        result = self.ctrl.status(state["release"])
        self.assertFalse(result["busy"])
        self.assertEqual(result["phase"], "RESERVED")
        self.assertEqual(result["error"], "ASSET_MISMATCH")

    def test_interrupted_worker_needs_explicit_reconcile(self):
        state = self.reserve()
        full = self.ctrl.read(state["release"])
        full.update(busy=True, operation="prepare")
        self.ctrl.save(full)
        with patch.object(self.ctrl, "active_unit", return_value=False):
            result = self.ctrl.request(self.req("reconcile", state))
        self.assertFalse(result["busy"])
        self.assertEqual(result["error"], "WORKER_INTERRUPTED_RETRY_SAME_OPERATION")

    def test_phase_progression_exact_order_and_release_lease(self):
        state = self.reserve()
        operations = ["prepare", "upgrade-service", "confirm-public-release", "promote-mirror", "promote-site", "commit-feed", "finish"]
        seen = []
        for op in operations:
            state = self.ctrl.status(state["release"])
            full = self.ctrl.read(state["release"])
            full.update(busy=True, operation=op)
            self.ctrl.save(full)
            with patch.object(self.ctrl, op.replace("-", "_"), side_effect=lambda op=op: seen.append(op)) as unused:
                # Bound methods receive the state; record it explicitly.
                unused.side_effect = lambda st, op=op: seen.append(op)
                self.ctrl.worker(state["release"])
        self.assertEqual(seen, operations)
        self.assertEqual(self.ctrl.status(state["release"])["phase"], "COMPLETE")
        self.assertIsNone(self.ctrl.active())

    def test_status_does_not_block_behind_mutation(self):
        state = self.reserve()
        with self.ctrl.lock():
            self.assertEqual(self.ctrl.status(state["release"])["phase"], "RESERVED")

    def test_feed_lost_ack_is_forward_only_and_retry_same_bytes(self):
        state = self.reserve()
        full = self.ctrl.read(state["release"])
        tree = self.ctrl.tree(full)
        (tree / "updates/stable").mkdir(parents=True)
        data = canonical({"payload_base64": base64.b64encode(b'{"sequence":"26"}').decode()})
        (tree / "updates/stable/current.json").write_bytes(data)
        with patch.object(self.ctrl, "validate_catalog"), patch("deploy.controller.fetch", side_effect=DeployError("NETWORK_LOST")):
            with self.assertRaisesRegex(DeployError, "NETWORK_LOST"):
                self.ctrl.commit_feed(full)
        self.assertTrue(self.ctrl.read(full["release"])["feed_started"])
        self.assertEqual(self.ctrl.live_sequence(), 26)
        with patch.object(self.ctrl, "validate_catalog"), patch("deploy.controller.fetch", return_value=data):
            self.ctrl.commit_feed(full)
        self.assertEqual(self.ctrl.live_sequence(), 26)
        full["sequence"] = 25
        (tree / "updates/stable/current.json").write_bytes(canonical({"payload_base64": base64.b64encode(b'{"sequence":"25"}').decode()}))
        with patch.object(self.ctrl, "validate_catalog"), self.assertRaisesRegex(DeployError, "FORWARD_ONLY"):
            self.ctrl.commit_feed(full)

    def test_upload_symlink_refused_without_copying_target(self):
        state = self.reserve()
        full = self.ctrl.read(state["release"])
        full.update(bundle_size=1, bundle_sha256="b" * 64)
        (self.ctrl.uploads / state["release"] / "bundle.tar.gz").symlink_to(self.database)
        with self.assertRaises(OSError):
            self.ctrl.prepare(full)
        self.assertFalse((self.ctrl.root / (state["release"] + ".tar.gz")).exists())


if __name__ == "__main__":
    unittest.main()
