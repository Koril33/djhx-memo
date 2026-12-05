#!/usr/bin/env python3
"""GitHub draft creation and resumable production orchestration, stdlib only."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile

from deploy.client import Remote
from deploy.common import DeployError, canonical, digest, identity, loads, require
from deploy.common import VERSION
from deploy.manifest import build

ROOT = Path(__file__).resolve().parents[1]
REPO = "Koril33/djhx-memo"


def command(args, **kwargs):
    result = subprocess.run([str(x) for x in args], capture_output=True, **kwargs)
    labels = {("gh", "release", "download"): "GH_RELEASE_DOWNLOAD", ("gh", "api"): "GH_API",
              ("git", "fetch"): "GIT_FETCH", ("git", "rev-parse"): "GIT_REV_PARSE", ("git", "merge-base"): "GIT_ANCESTRY"}
    category = next((value for prefix, value in labels.items() if tuple(str(x) for x in args[:len(prefix)]) == prefix), "COMMAND")
    require(result.returncode == 0, "CI_COMMAND_FAILED_" + category)
    return result.stdout


def gh(*args):
    return command(["gh", *args] + ([] if args[0] == "api" else ["--repo", REPO]))


def release(tag):
    result = subprocess.run(["gh", "release", "view", tag, "--repo", REPO, "--json", "isDraft,isPrerelease,assets,tagName"], capture_output=True)
    return loads(result.stdout, 4 * 1024 * 1024) if result.returncode == 0 else None


def attach(tag, path, work):
    """Same-name/same-bytes only. Never use --clobber."""
    existing = release(tag)
    if any(a["name"] == path.name for a in existing["assets"]):
        check = work / ("check-" + path.name)
        check.mkdir()
        gh("release", "download", tag, "--pattern", path.name, "--dir", check)
        require(digest(check / path.name) == digest(path), "RELEASE_ASSET_CONFLICT")
    else:
        gh("release", "upload", tag, path)


def draft(assets, commit, source_run):
    manifest = build(ROOT, assets, commit, source_run)
    tag = manifest["tag"]
    (assets / "deployment-manifest.json").write_bytes(canonical(manifest) + b"\n")
    previous = release(tag)
    if previous is None:
        gh("release", "create", tag, "--draft", "--verify-tag", "--title", tag, "--generate-notes")
    else:
        require(previous["isDraft"], "EXISTING_PUBLIC_RELEASE_REBUILD_FORBIDDEN")
    import tempfile
    with tempfile.TemporaryDirectory() as temporary:
        for path in sorted(assets.iterdir()):
            if path.is_file():
                attach(tag, path, Path(temporary))
    print(f"DRAFT_READY {tag} {commit}")


def frozen_bundle(root, assets, manifest, state, output, source=None):
    """Called only after a fresh sequence reservation. Freeze before any live change."""
    version, tag = manifest["version"], manifest["tag"]
    source = Path(source) if source else ROOT
    env = dict(os.environ, DJHX_CATALOG_SEQUENCE=str(state["sequence"]))
    command([sys.executable, source / "scripts/build-catalog-manifest.py", "--tag", tag, "--commit", manifest["commit"], "--assets-dir", assets, "--output", root / "catalog-input.json"], env=env)
    command([sys.executable, source / "scripts/prepare-update-catalog.py", root / "catalog-input.json", "--output", root / "bundle/updates/stable"])
    command([sys.executable, source / "scripts/prepare-download-assets.py", "--tag", tag, "--assets", assets, "--output", root / "bundle/downloads"])
    shutil.copytree(source / "website/dist", root / "bundle/site")
    shutil.copytree(assets, root / "bundle/assets", ignore=shutil.ignore_patterns("deployment-bundle-*", "deployment-manifest.json"))
    (root / "bundle/manifest.json").write_bytes(canonical(manifest) + b"\n")
    with tarfile.open(output, "x:gz") as archive:
        for path in sorted((root / "bundle").rglob("*")):
            archive.add(path, arcname=path.relative_to(root / "bundle").as_posix(), recursive=False)


def check_source(tag, read_only=False, source_run=None, expected_automation_commit=None):
    """No SSH, signing or writes to Releases; safe in a read-only CI rehearsal."""
    import re
    require(re.fullmatch("v" + VERSION, tag), "INVALID_RELEASE_TAG")
    event, ref = os.environ.get("GITHUB_EVENT_NAME"), os.environ.get("GITHUB_REF")
    if read_only:
        require(event == "workflow_dispatch", "READ_ONLY_DISPATCH_REQUIRED")
    else:
        require(ref == "refs/tags/" + tag or (event == "workflow_dispatch" and ref == "refs/heads/main"), "REVIEWED_AUTOMATION_REF_REQUIRED")
    command(["git", "fetch", "--no-tags", "origin", "main"], cwd=ROOT)
    automation = command(["git", "rev-parse", "HEAD"], cwd=ROOT).decode().strip()
    if expected_automation_commit:
        require(re.fullmatch(r"[a-f0-9]{40}", expected_automation_commit) and automation == expected_automation_commit, "AUTOMATION_COMMIT_CHANGED")
    if not read_only:
        command(["git", "merge-base", "--is-ancestor", automation, "origin/main"], cwd=ROOT)
    commit = command(["git", "rev-parse", f"refs/tags/{tag}^{{commit}}"], cwd=ROOT).decode().strip()
    command(["git", "merge-base", "--is-ancestor", commit, "origin/main"], cwd=ROOT)
    require(isinstance(source_run, str) and re.fullmatch(r"[1-9][0-9]*", source_run), "ORIGINAL_BUILD_RUN_REQUIRED")
    original = loads(gh("api", f"repos/{REPO}/actions/runs/{source_run}"), 4 * 1024 * 1024)
    require(original["head_sha"] == commit and original["event"] == "push" and original["path"].split("@")[0] == ".github/workflows/release.yml", "ORIGINAL_BUILD_RUN_MISMATCH")
    result = {"source_commit": commit, "automation_commit": automation, "source_run": source_run}
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8") as out:
            for key, value in result.items():
                out.write(f"{key}={value}\n")
    print(json.dumps({**result, "read_only": read_only}))
    return result


def verified_manifest(tag, source, source_run=None):
    """Authenticate the draft identity before installing SSH credentials."""
    import tempfile
    source = Path(source).resolve()
    with tempfile.TemporaryDirectory(prefix="deployment-identity-") as directory:
        gh("release", "download", tag, "--pattern", "deployment-manifest.json", "--dir", directory)
        manifest = loads((Path(directory) / "deployment-manifest.json").read_bytes())
    commit = command(["git", "rev-parse", "HEAD"], cwd=source).decode().strip()
    require(identity(manifest) == tag + "-" + commit, "SOURCE_IDENTITY_MISMATCH")
    if source_run:
        require(manifest["source_run"] == source_run, "ORIGINAL_BUILD_RUN_MISMATCH")
    print(json.dumps({"verified_release": identity(manifest), "source_run": manifest["source_run"]}))
    return manifest


def deploy(tag, work, source=None, source_run=None):
    source = Path(source).resolve() if source else ROOT
    work.mkdir(parents=True, exist_ok=False)
    assets = work / "assets"
    assets.mkdir()
    gh("release", "download", tag, "--dir", assets, "--pattern", "djhx-memo-*", "--pattern", "SHA256SUMS", "--pattern", "deployment-manifest.json")
    manifest = loads((assets / "deployment-manifest.json").read_bytes())
    release_id = identity(manifest)
    if source_run:
        require(manifest["source_run"] == source_run, "ORIGINAL_BUILD_RUN_MISMATCH")
    commit = command(["git", "rev-parse", "HEAD"], cwd=source).decode().strip()
    require(commit == manifest["commit"] and tag == manifest["tag"], "SOURCE_IDENTITY_MISMATCH")
    require(build(source, assets, commit, manifest["source_run"]) == manifest, "REBUILT_MANIFEST_MISMATCH")
    remote = Remote(loads((ROOT / "config/deploy-production.json").read_bytes()))
    existing = release(tag)
    bundle_name = "deployment-bundle-" + release_id + ".tar.gz"
    frozen = any(a["name"] == bundle_name for a in existing["assets"])
    # A retry with no durably frozen bundle burns the old possibly-signed number.
    initial = remote.status()
    require(initial["release"] in {None, release_id}, "BUSY")
    state = remote.reserve(manifest, renew=initial["release"] == release_id and initial["phase"] == "RESERVED" and not frozen)
    print(json.dumps(state), flush=True)
    bundle = work / bundle_name
    if state["phase"] == "RESERVED":
        if frozen:
            gh("release", "download", tag, "--pattern", bundle_name, "--dir", work)
        else:
            frozen_bundle(work, assets, manifest, state, bundle, source)
            attach(tag, bundle, work)
            # Confirm the durable authenticated copy before service effects.
            verify = work / "durable-copy"
            verify.mkdir()
            gh("release", "download", tag, "--pattern", bundle_name, "--dir", verify)
            require(digest(bundle) == digest(verify / bundle_name), "FROZEN_BUNDLE_MISMATCH")
        remote.upload(release_id, bundle)
        remote.step("prepare", state, bundle_size=bundle.stat().st_size, bundle_sha256=digest(bundle))
        state = remote.wait(release_id)
    transitions = [("CATALOG_READY", "upgrade-service"), ("SERVICE_READY", "confirm-public-release"),
                   ("RELEASE_PUBLIC", "promote-mirror"), ("MIRROR_READY", "promote-site"),
                   ("SITE_READY", "commit-feed"), ("FEED_COMMITTED", "finish")]
    for phase, operation in transitions:
        if state["phase"] != phase:
            continue
        if phase == "SERVICE_READY":
            remote.step("verify-service", state)
            state = remote.wait(release_id)
            if release(tag)["isDraft"]:
                gh("release", "edit", tag, "--draft=false", "--latest")
        remote.step(operation, state)
        state = remote.wait(release_id)
        print(json.dumps(state), flush=True)
    require(state["phase"] == "COMPLETE", "DEPLOYMENT_INCOMPLETE")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as out:
            out.write(f"Release `{tag}` / `{manifest['commit']}`: **COMPLETE**. Catalog sequence {state['sequence']}. Automation `{os.environ.get('GITHUB_SHA', 'local')}`.\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("draft")
    p.add_argument("--assets", type=Path, required=True)
    p.add_argument("--commit", required=True)
    p.add_argument("--source-run", required=True)
    p = sub.add_parser("deploy")
    p.add_argument("--tag", required=True)
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--source", type=Path)
    p.add_argument("--source-run")
    p = sub.add_parser("check-source")
    p.add_argument("--tag", required=True)
    p.add_argument("--read-only", action="store_true")
    p.add_argument("--source-run", required=True)
    p.add_argument("--expected-automation-commit")
    p = sub.add_parser("check-manifest")
    p.add_argument("--tag", required=True)
    p.add_argument("--source", type=Path, required=True)
    p.add_argument("--source-run", required=True)
    args = parser.parse_args()
    try:
        if args.cmd == "draft":
            draft(args.assets, args.commit, args.source_run)
        elif args.cmd == "deploy":
            deploy(args.tag, args.work, args.source, args.source_run)
        elif args.cmd == "check-source":
            check_source(args.tag, args.read_only, args.source_run, args.expected_automation_commit)
        else:
            verified_manifest(args.tag, args.source, args.source_run)
    except DeployError as exc:
        print("Release stopped: " + exc.code, file=sys.stderr)
        raise SystemExit({"BUSY": 3, "MIGRATION_APPROVAL_REQUIRED": 4}.get(exc.code, 1)) from None


if __name__ == "__main__":
    main()
