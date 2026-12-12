#!/usr/bin/env python3
"""Owner entry: publish reviewed main once, or query/resume the same release."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import uuid

from deploy.client import Remote
from deploy.common import DeployError, VERSION, identity, loads, require, valid_id

ROOT = Path(__file__).resolve().parents[1]
CONFIG = loads((ROOT / "config/deploy-production.json").read_bytes())


def run(args, timeout=None):
    try:
        result = subprocess.run(args, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        raise DeployError("COMMAND_TIMEOUT: " + args[0]) from exc
    require(result.returncode == 0, "COMMAND_FAILED: " + args[0])
    return result.stdout.strip()


def git(*args):
    return run(["git", *args])


def gh(*args, timeout=None):
    return run(["gh", *args] + ([] if args[0] == "api" else ["--repo", CONFIG["repository"]]), timeout=timeout)


def valid_run_row(row, fields):
    if not isinstance(row, dict) or not fields <= row.keys():
        return False
    for name in fields:
        value = row[name]
        if name in {"attempt", "databaseId"}:
            if type(value) is not int or value < 1:
                return False
        elif name == "headBranch" and value is None:
            continue  # GitHub can report a detached run.
        elif not isinstance(value, str):
            return False
    return True


def gh_status_query(*args, fields):
    """Return the requested run metadata, or stop with the remote state unknown."""
    require(args[:2] in {("run", "list"), ("run", "view")}, "STATUS_QUERY_ONLY")
    required = set(fields.split(","))
    for attempt in range(3):
        try:
            data = json.loads(gh(*args, "--json", fields, timeout=30))
            rows = data if args[1] == "list" else [data]
            if isinstance(rows, list) and all(valid_run_row(row, required) for row in rows):
                return data
        except (json.JSONDecodeError, UnicodeDecodeError):
            # A partial response is inconclusive even when gh returned success.
            pass
        except DeployError as exc:
            if exc.code not in {"COMMAND_FAILED: gh", "COMMAND_TIMEOUT: gh"}:
                raise
        if attempt < 2:
            print("Status query unavailable; retrying. The remote workflow is not cancelled.", file=sys.stderr)
            time.sleep(attempt + 1)
    raise DeployError("STATUS_QUERY_UNAVAILABLE_QUERY_STATUS")


def remote():
    # The workstation copy is ignored by Git; ordinary owner SSH keys stay intact.
    key = ROOT / ".local/production-deploy/id_ed25519"
    hosts = key.with_name("known_hosts")
    if key.exists():
        os.environ.setdefault("DJHX_DEPLOY_KEY_FILE", str(key))
        os.environ.setdefault("DJHX_DEPLOY_KNOWN_HOSTS_FILE", str(hosts))
    return Remote(CONFIG)


def version_tuple(value):
    require(re.fullmatch(VERSION, value), "INVALID_VERSION")
    return tuple(map(int, value.split(".")))


def check_outstanding_runs(head):
    # A release is already outstanding while its packages are still building,
    # before the production controller can grant a server lease.
    # Listing all runs also works before the new workflow reaches GitHub main.
    rows = gh_status_query("run", "list", "--limit", "100", fields="headSha,headBranch,status,workflowName")
    for row in rows:
        if row["workflowName"] not in {"release", "production-release"}:
            continue
        formal = re.fullmatch("v" + VERSION, row.get("headBranch") or "")
        require(not (formal and row["status"] != "completed" and row["headSha"] != head), "BUSY")


def sync_reviewed_main():
    require(not git("status", "--porcelain"), "WORKTREE_NOT_CLEAN")
    require(git("branch", "--show-current") == "main", "REVIEWED_MAIN_REQUIRED")
    head = git("rev-parse", "HEAD")
    git("fetch", "--no-tags", "origin", "main")
    require(git("rev-parse", "FETCH_HEAD") == head, "ORIGIN_MAIN_MISMATCH")
    current = git("ls-remote", "github", "refs/heads/main").split()[0]
    git("fetch", "--no-tags", "github", "main")
    git("merge-base", "--is-ancestor", current, head)
    git("push", "github", "HEAD:refs/heads/main")
    return head


def release_manifest(tag):
    result = subprocess.run(["gh", "release", "view", tag, "--repo", CONFIG["repository"], "--json", "assets,isDraft"],
                            capture_output=True, text=True, encoding="utf-8")
    if result.returncode:
        require("release not found" in result.stderr.lower() or "HTTP 404" in result.stderr, "RELEASE_METADATA_UNAVAILABLE")
        return None
    info = json.loads(result.stdout)
    marker = next((asset for asset in info["assets"] if asset["name"] == "deployment-manifest.json"), None)
    if marker is None or (info["isDraft"] and marker["state"] == "starter" and marker["size"] == 0):
        return None
    with tempfile.TemporaryDirectory(prefix="release-identity-") as directory:
        gh("release", "download", tag, "--pattern", "deployment-manifest.json", "--dir", directory)
        manifest = loads((Path(directory) / "deployment-manifest.json").read_bytes())
        identity(manifest)
        return manifest


def preflight():
    require(not git("status", "--porcelain"), "WORKTREE_NOT_CLEAN")
    require(git("branch", "--show-current") == "main", "REVIEWED_MAIN_REQUIRED")
    head = git("rev-parse", "HEAD")
    git("fetch", "--no-tags", "origin", "main")
    require(git("rev-parse", "FETCH_HEAD") == head, "ORIGIN_MAIN_MISMATCH")
    check_outstanding_runs(head)
    run([sys.executable, "scripts/manage-version.py", "check"])
    source = loads((ROOT / "config/release.json").read_bytes())
    previous = json.loads(gh("release", "view", "--json", "tagName"))["tagName"]
    require(version_tuple(source["version"]) > version_tuple(previous.removeprefix("v")), "RELEASE_VERSION_NOT_INCREASING")
    git("fetch", "--no-tags", "github", "refs/tags/" + previous)
    try:
        old = json.loads(git("show", "FETCH_HEAD:config/release.json"))
    except DeployError:
        # Pre-governance release baseline, read the actual Gradle constant.
        gradle = git("show", "FETCH_HEAD:android/app/build.gradle.kts")
        match = re.search(r'versionCode\s*=.*?else\s+(\d+)', gradle)
        require(match, "PREVIOUS_ANDROID_CODE_UNCONFIRMED")
        old = {"android_version_code": int(match[1])}
    require(source["android_version_code"] > old["android_version_code"], "ANDROID_CODE_NOT_INCREASING")
    line = git("ls-remote", "github", "refs/heads/main")
    require(line, "GITHUB_MAIN_UNAVAILABLE")
    github_main = line.split()[0]
    git("fetch", "--no-tags", "github", "main")
    git("merge-base", "--is-ancestor", github_main, head)
    tag = "v" + source["version"]
    for target in ["origin", "github"]:
        values = git("ls-remote", target, "refs/tags/" + tag, "refs/tags/" + tag + "^{}")
        if values:
            rows = [line.split() for line in values.splitlines()]
            resolved = next((sha for sha, ref in rows if ref.endswith("^{}")), rows[0][0])
            require(resolved == head, "TAG_CONFLICT_" + target.upper())
    state = remote().status()
    release_id = tag + "-" + head
    require(state["release"] in {None, release_id}, "BUSY")
    return source, head, tag


def watch(release_id, commit, workflow, no_wait=False, run_id=None, exclude=None, event="push", min_attempt=1, automation_commit=None, request_id=None):
    run_url = None
    fields = "databaseId,headSha,url,event"
    if request_id is not None:
        fields += ",displayTitle"
    for _ in range(60):
        rows = gh_status_query("run", "list", "--workflow", workflow, "--limit", "30", fields=fields)
        found = next((row for row in rows if (request_id is not None or row["headSha"] == (automation_commit or commit)) and row["event"] == event
                      and row["databaseId"] not in (exclude or set())
                      and (request_id is None or row.get("displayTitle", "").endswith(" request:" + request_id))
                      and (run_id is None or str(row["databaseId"]) == str(run_id))), None)
        if found:
            run_id, run_url = found["databaseId"], found["url"]
            print(run_url, flush=True)
            break
        time.sleep(3)
    require(run_url, "DISPATCH_STATE_UNKNOWN_QUERY_STATUS")
    if no_wait:
        print("Dispatched only; deployment has not completed. Use status/resume.")
        return
    while True:
        info = gh_status_query("run", "view", str(run_id), fields="status,conclusion,attempt")
        if info["attempt"] < min_attempt:
            time.sleep(3)
            continue
        if info["status"] == "completed":
            require(info["conclusion"] == "success", "WORKFLOW_FAILED_QUERY_STATUS")
            state = remote().status(release_id)
            print(json.dumps(state))
            require(state["phase"] == "COMPLETE", "DEPLOYMENT_INCOMPLETE")
            return
        time.sleep(15)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("publish")
    p.add_argument("--dry-run", action="store_true")
    p.add_argument("--no-wait", action="store_true")
    for name in ["status", "resume"]:
        p = sub.add_parser(name)
        p.add_argument("--release", required=True, type=valid_id)
        if name == "resume":
            p.add_argument("--no-wait", action="store_true")
    args = parser.parse_args()
    try:
        if args.cmd == "status":
            print(json.dumps(remote().status(args.release), indent=2))
        elif args.cmd == "publish":
            source, commit, tag = preflight()
            print(f"Reviewed source {commit}; release {tag}; Android code {source['android_version_code']}")
            if args.dry_run:
                print("Read-only checks passed. Nothing dispatched.")
                return
            git("push", "github", "HEAD:refs/heads/main")
            if not git("ls-remote", "origin", "refs/tags/" + tag):
                git("tag", "-a", tag, "-m", "Release " + tag)
                git("push", "origin", "refs/tags/" + tag)
            else:
                git("fetch", "origin", "refs/tags/" + tag + ":refs/tags/" + tag)
            git("push", "github", "refs/tags/" + tag)
            require(git("ls-remote", "origin", "refs/tags/" + tag) == git("ls-remote", "github", "refs/tags/" + tag), "REMOTE_TAG_MISMATCH")
            watch(tag + "-" + commit, commit, "release.yml", args.no_wait)
        else:
            tag, commit = args.release.rsplit("-", 1)
            ref = json.loads(gh("api", "repos/" + CONFIG["repository"] + "/git/ref/tags/" + tag))
            obj = ref["object"]
            if obj["type"] == "tag":
                obj = json.loads(gh("api", "repos/" + CONFIG["repository"] + "/git/tags/" + obj["sha"]))["object"]
            require(obj["sha"] == commit, "RESUME_TAG_IDENTITY_MISMATCH")
            try:
                state = remote().status(args.release)
            except DeployError as exc:
                require(exc.code == "UNKNOWN_RELEASE", exc.code)
                state = None
            if state:
                if state["phase"] == "COMPLETE":
                    print(json.dumps(state))
                    return
            manifest = release_manifest(tag)
            if manifest:
                require(identity(manifest) == args.release, "RESUME_MANIFEST_IDENTITY_MISMATCH")
                if state:
                    require(state["source_run"] == manifest["source_run"], "RESUME_SOURCE_RUN_MISMATCH")
            else:
                require(state is None, "ORIGINAL_MANIFEST_UNAVAILABLE")
                # No server lease yet: retry only the original failed build run.
                rows = gh_status_query("run", "list", "--workflow", "release.yml", "--limit", "50",
                                       fields="databaseId,headSha,event,status")
                original = next((r for r in reversed(rows) if r["headSha"] == commit and r["event"] == "push"), None)
                require(original and original["status"] == "completed", "ORIGINAL_BUILD_RUN_UNCONFIRMED")
                attempt = gh_status_query("run", "view", str(original["databaseId"]), fields="attempt")["attempt"]
                gh("run", "rerun", str(original["databaseId"]), "--failed")
                watch(args.release, commit, "release.yml", args.no_wait, original["databaseId"], min_attempt=attempt + 1)
                return
            # Recovery automation may advance, while product source/assets stay frozen.
            automation_commit = sync_reviewed_main()
            if state:
                remote().step("reconcile", state)
            runs = gh_status_query("run", "list", "--workflow", CONFIG["workflow"], "--limit", "50",
                                   fields="databaseId")
            before = {r["databaseId"] for r in runs}
            request_id = uuid.uuid4().hex
            gh("workflow", "run", CONFIG["workflow"], "--ref", "main", "-f", "tag=" + tag, "-f", "request_id=" + request_id,
               "-f", "source_run=" + manifest["source_run"], "-f", "expected_automation_commit=" + automation_commit)
            watch(args.release, commit, CONFIG["workflow"], args.no_wait, exclude=before, event="workflow_dispatch", automation_commit=automation_commit, request_id=request_id)
    except DeployError as exc:
        print("Release stopped: " + exc.code, file=sys.stderr)
        code = 3 if exc.code == "BUSY" else 4 if exc.code == "MIGRATION_APPROVAL_REQUIRED" else 5 if any(x in exc.code for x in ["UNKNOWN", "INCOMPLETE", "QUERY_STATUS", "RECONCILE"]) else 2 if any(x in exc.code for x in ["REQUIRED", "MISMATCH", "CONFLICT", "INCREASING", "WORKTREE"]) else 1
        raise SystemExit(code) from None


if __name__ == "__main__":
    main()
