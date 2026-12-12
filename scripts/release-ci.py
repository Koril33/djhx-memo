#!/usr/bin/env python3
"""GitHub draft creation and resumable production orchestration, stdlib only."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile

from deploy.client import Remote
from deploy.common import DeployError, canonical, digest, identity, loads, require
from deploy.common import VERSION, check_publication_inventory, checked_file, deployed_asset_names, release_asset_names
from deploy.manifest import build

ROOT = Path(__file__).resolve().parents[1]
REPO = "Koril33/djhx-memo"
MANIFEST = "deployment-manifest.json"


def command(args, **kwargs):
    result = subprocess.run([str(x) for x in args], capture_output=True, **kwargs)
    labels = {("gh", "release", "download"): "GH_RELEASE_DOWNLOAD", ("gh", "api"): "GH_API",
              ("cargo", "run"): "FROZEN_CLI_CATALOG",
              ("git", "fetch"): "GIT_FETCH", ("git", "rev-parse"): "GIT_REV_PARSE", ("git", "merge-base"): "GIT_ANCESTRY"}
    category = next((value for prefix, value in labels.items() if tuple(str(x) for x in args[:len(prefix)]) == prefix), "COMMAND")
    if category == "FROZEN_CLI_CATALOG" and result.returncode and result.stderr.splitlines()[-1:] == [b"UPDATE_EXPIRED"]:
        raise DeployError("FROZEN_CLI_CATALOG_EXPIRED")
    require(result.returncode == 0, "CI_COMMAND_FAILED_" + category)
    return result.stdout


def gh(*args):
    return command(["gh", *args] + ([] if args[0] == "api" else ["--repo", REPO]))


def release(tag):
    # One authenticated query covers pending drafts and public tags. Only an
    # explicit null release in an accessible repository means "not created".
    owner, name = REPO.split("/")
    query = """query($owner:String!,$name:String!,$tag:String!) {
      repository(owner:$owner,name:$name) { release(tagName:$tag) { databaseId } }
    }"""
    data = loads(gh("api", "graphql", "-f", "query=" + query, "-f", "owner=" + owner,
                    "-f", "name=" + name, "-f", "tag=" + tag))
    repo = (data.get("data") or {}).get("repository")
    require(not data.get("errors") and isinstance(repo, dict) and "release" in repo, "RELEASE_METADATA_UNAVAILABLE")
    result = repo["release"]
    if result is None:
        return None
    release_id = result["databaseId"]
    require(type(release_id) is int and release_id > 0, "RELEASE_METADATA_UNAVAILABLE")
    details = loads(gh("api", f"repos/{REPO}/releases/{release_id}"), 4 * 1024 * 1024)
    require(details["id"] == release_id and details["tag_name"] == tag, "EXISTING_RELEASE_CONFLICT")
    return {"databaseId": release_id, "isDraft": details["draft"], "isPrerelease": details["prerelease"],
            "tagName": tag, "assets": details["assets"]}


def find_freeze(tag, commit, source_run, run_number, attempt):
    """Look only inside the original run. A draft with lost frozen bytes cannot be rebuilt."""
    require(re.fullmatch("v" + VERSION, tag) and tag == "v" + loads((ROOT / "config/release.json").read_bytes())["version"], "INVALID_RELEASE_TAG")
    require(re.fullmatch(r"[0-9a-f]{40}", commit) and re.fullmatch(r"[1-9][0-9]*", source_run), "INVALID_FREEZE_IDENTITY")
    name = f"release-freeze-{source_run}-{commit}"
    data = loads(gh("api", f"repos/{REPO}/actions/runs/{source_run}/artifacts?name={name}&per_page=2"))
    artifacts = data["artifacts"]
    require(isinstance(artifacts, list) and data["total_count"] == len(artifacts) <= 1, "AMBIGUOUS_FROZEN_RELEASE")
    previous = release(tag)
    if previous is not None:
        require(previous["isDraft"] and previous["tagName"] == tag and not previous["isPrerelease"], "EXISTING_RELEASE_CONFLICT")
        require(artifacts, "FROZEN_RELEASE_UNAVAILABLE")
    if artifacts:
        item = artifacts[0]
        run = item["workflow_run"]
        require(item["name"] == name and run["id"] == int(source_run) and run["head_sha"] == commit,
                "FROZEN_RELEASE_IDENTITY_MISMATCH")
        require(item["expired"] is False and type(item["id"]) is int and item["id"] > 0, "FROZEN_RELEASE_UNAVAILABLE")
        # Only an unfrozen attempt is allowed to obtain a sequence for signing.
        return name, str(item["id"]), ""
    require(0 < run_number < 2**48 and 0 < attempt < 2**16, "CLI_CATALOG_SEQUENCE_EXHAUSTED")
    return name, "", str((run_number << 16) + attempt)


def seal(assets, commit, source_run):
    """Create the exact checksummed bytes to freeze before mutating a release."""
    version = loads((ROOT / "config/release.json").read_bytes())["version"]
    names = release_asset_names(version)
    alias = "djhx-memo-linux-amd64.deb"
    inputs = names - {alias, "SHA256SUMS"}
    require({p.name for p in assets.iterdir()} == inputs and all((assets / n).is_file() and not (assets / n).is_symlink() for n in inputs),
            "UNEXPECTED_RELEASE_INPUTS")
    shutil.copyfile(assets / f"djhx-memo-{version}-linux-amd64.deb", assets / alias)
    with (assets / "SHA256SUMS").open("xb") as out:
        for name in sorted(names - {"SHA256SUMS"}):
            out.write(f"{digest(assets / name)}  {name}\n".encode("ascii"))
    with (assets / MANIFEST).open("xb") as out:
        out.write(canonical(build(ROOT, assets, commit, source_run)) + b"\n")


def attach(tag, path, work, *, starter=None, bundle_manifest=None):
    """Same-name/same-bytes only. Never use --clobber."""
    existing = release(tag)
    require(existing is not None, "RELEASE_DISAPPEARED")
    match = next((a for a in existing["assets"] if a["name"] == path.name), None)
    if starter is not None:
        release_id, asset_id = starter
        require(existing["isDraft"] and not existing["isPrerelease"] and existing["databaseId"] == release_id
                and match and match["id"] == asset_id and match["state"] == "starter" and match["size"] == 0,
                "STARTER_ASSET_CHANGED")
        complete = any(a["name"] == MANIFEST and a["state"] == "uploaded" for a in existing["assets"])
        if bundle_manifest is None:
            require(not complete, "STARTER_ASSET_CHANGED")
        else:
            require(complete and tag == bundle_manifest["tag"] and
                    path.name == "deployment-bundle-" + identity(bundle_manifest) + ".tar.gz", "BUNDLE_STARTER_CONFLICT")
            check = work / "check-bundle-manifest"
            check.mkdir()
            gh("release", "download", tag, "--pattern", MANIFEST, "--dir", check)
            require((check / MANIFEST).read_bytes() == canonical(bundle_manifest) + b"\n", "BUNDLE_STARTER_CONFLICT")
        # GitHub documents 502s leaving an empty starter. Only its original ID may be removed.
        gh("api", "--method", "DELETE", f"repos/{REPO}/releases/assets/{asset_id}")
    elif match:
        check = work / ("check-" + path.name)
        check.mkdir()
        gh("release", "download", tag, "--pattern", path.name, "--dir", check)
        require(digest(check / path.name) == digest(path), "RELEASE_ASSET_CONFLICT")
        return
    require(existing["isDraft"] and not existing["isPrerelease"], "EXISTING_RELEASE_CONFLICT")
    gh("release", "upload", tag, path)


def draft(assets, commit, source_run):
    """Upload from the durable snapshot. The manifest is the last, completion-marking write."""
    manifest = build(ROOT, assets, commit, source_run)
    tag = manifest["tag"]
    names = set(manifest["files"]) | {MANIFEST}
    marker = assets / MANIFEST
    require({p.name for p in assets.iterdir()} == names and marker.is_file() and not marker.is_symlink()
            and marker.read_bytes() == canonical(manifest) + b"\n", "FROZEN_RELEASE_MISMATCH")
    previous = release(tag)
    existing = set()
    starters = {}
    if previous is None:
        gh("release", "create", tag, "--draft", "--verify-tag", "--title", tag, "--generate-notes")
    else:
        require(previous["isDraft"] and previous["tagName"] == tag and not previous["isPrerelease"], "EXISTING_RELEASE_CONFLICT")
        bundle = "deployment-bundle-" + identity(manifest) + ".tar.gz"
        completed = any(a["name"] == MANIFEST and a["state"] == "uploaded" for a in previous["assets"])
        for item in previous["assets"]:
            name = item["name"]
            require(name not in existing and name not in starters, "DUPLICATE_DRAFT_ASSET")
            if name == bundle and completed:
                # A full workflow rerun may arrive after production began. Only the
                # RESERVED lease owner can resume an interrupted bundle upload.
                require(item["state"] in {"uploaded", "starter"} and
                        (item["size"] > 0 if item["state"] == "uploaded" else item["size"] == 0), "BUNDLE_STARTER_CONFLICT")
                continue
            if item["state"] == "starter":
                require(name in names and item["size"] == 0 and type(item["id"]) is int and item["id"] > 0,
                        "INVALID_STARTER_ASSET")
                starters[name] = (previous["databaseId"], item["id"])
            else:
                require(item["state"] == "uploaded", "INVALID_DRAFT_ASSET_STATE")
                existing.add(name)
        if MANIFEST in existing:
            require(names <= existing, "INCOMPLETE_SEALED_DRAFT")
        require(existing <= names, "UNEXPECTED_DRAFT_ASSETS")
    import tempfile
    with tempfile.TemporaryDirectory() as temporary:
        # Compare every already-present asset before filling a single gap.
        order = sorted(existing) + sorted(names - existing - {MANIFEST})
        if MANIFEST not in existing:
            order.append(MANIFEST)
        for name in order:
            attach(tag, assets / name, Path(temporary), starter=starters.get(name))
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
    staged = root / "bundle/assets"
    if "SHA256SUMS" in manifest["files"]:
        staged.mkdir()
        for name in deployed_asset_names(version):
            shutil.copyfile(assets / name, staged / name)
    else:
        shutil.copytree(assets, staged, ignore=shutil.ignore_patterns("deployment-bundle-*", "deployment-manifest.json"))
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


def download_assets(tag, names, target):
    patterns = [arg for name in sorted(names) for arg in ("--pattern", name)]
    gh("release", "download", tag, "--dir", target, *patterns)


def verify_cli_catalog(source, assets, manifest):
    """Check the frozen CLI catalog at today's time using the original tag's verifier."""
    version = manifest["version"]
    assets = assets.resolve()
    command(["cargo", "run", "--offline", "--locked", "--release", "--manifest-path", source / "core/Cargo.toml",
             "--bin", "validate-update-catalog", "--", "--cli", assets / "mxm-current.json",
             "--asset", "windows-x86_64-zip", assets / f"mxm-{version}-windows-x64.zip",
             "--asset", "linux-x86_64-tar-gz", assets / f"mxm-{version}-linux-x64.tar.gz"], cwd=source)


def verify_before_publish(manifest, work, source):
    """Re-read the authenticated draft after service upgrade, including on resume."""
    review = work / "before-publish"
    review.mkdir()
    download_assets(manifest["tag"], set(manifest["files"]) | {"deployment-manifest.json"}, review)
    path = review / "deployment-manifest.json"
    require(path.is_file() and path.read_bytes() == canonical(manifest) + b"\n", "DRAFT_MANIFEST_CHANGED")
    for name, expected in manifest["files"].items():
        path = review / name
        require(path.is_file(), "INCOMPLETE_ASSETS")
        checked_file(path, expected)
    verify_cli_catalog(source, review, manifest)
    current = release(manifest["tag"])
    require(current is not None and current["tagName"] == manifest["tag"] and
            current["isDraft"] and not current["isPrerelease"], "EXISTING_RELEASE_CONFLICT")
    check_publication_inventory(manifest, current["assets"])


def check_bundle_retry_lease(state, manifest, previous_sequence=0):
    require(state.get("release") == identity(manifest) and state.get("phase") == "RESERVED"
            and state.get("busy") is False and "bundle_sha256" in state and state["bundle_sha256"] is None
            and state.get("source_run") == manifest["source_run"]
            and state.get("manifest_sha256") == hashlib.sha256(canonical(manifest)).hexdigest()
            and type(state.get("sequence")) is int and state["sequence"] > previous_sequence, "BUNDLE_STARTER_CONFLICT")


def deploy(tag, work, source=None, source_run=None):
    source = Path(source).resolve() if source else ROOT
    work.mkdir(parents=True, exist_ok=False)
    assets = work / "assets"
    assets.mkdir()
    require(tag.startswith("v"), "INVALID_RELEASE_TAG")
    names = release_asset_names(tag[1:]) | {"SHA256SUMS", "djhx-memo-linux-amd64.deb", "deployment-manifest.json"}
    download_assets(tag, names, assets)
    require((assets / "deployment-manifest.json").is_file(), "INCOMPLETE_ASSETS")
    manifest = loads((assets / "deployment-manifest.json").read_bytes())
    release_id = identity(manifest)
    if source_run:
        require(manifest["source_run"] == source_run, "ORIGINAL_BUILD_RUN_MISMATCH")
    commit = command(["git", "rev-parse", "HEAD"], cwd=source).decode().strip()
    require(commit == manifest["commit"] and tag == manifest["tag"], "SOURCE_IDENTITY_MISMATCH")
    require(build(source, assets, commit, manifest["source_run"]) == manifest, "REBUILT_MANIFEST_MISMATCH")
    remote = Remote(loads((ROOT / "config/deploy-production.json").read_bytes()))
    existing = release(tag)
    require(existing is not None, "RELEASE_UNAVAILABLE")
    if "SHA256SUMS" in manifest["files"] and existing["isDraft"]:
        verify_cli_catalog(source, assets, manifest)
    bundle_name = "deployment-bundle-" + release_id + ".tar.gz"
    bundle_asset = next((a for a in existing["assets"] if a["name"] == bundle_name), None)
    starter = None
    # A retry with no durably frozen bundle burns the old possibly-signed number.
    initial = remote.status()
    require(initial["release"] in {None, release_id}, "BUSY")
    if bundle_asset and bundle_asset.get("state") == "starter":
        require(existing["isDraft"] and not existing["isPrerelease"] and bundle_asset["size"] == 0
                and type(bundle_asset["id"]) is int and bundle_asset["id"] > 0, "BUNDLE_STARTER_CONFLICT")
        check_bundle_retry_lease(initial, manifest)
        starter = (existing["databaseId"], bundle_asset["id"])
    frozen = bundle_asset is not None and starter is None
    state = remote.reserve(manifest, renew=initial["release"] == release_id and initial["phase"] == "RESERVED" and not frozen)
    if starter:
        check_bundle_retry_lease(state, manifest, initial["sequence"])
    print(json.dumps(state), flush=True)
    bundle = work / bundle_name
    if state["phase"] == "RESERVED":
        if frozen:
            gh("release", "download", tag, "--pattern", bundle_name, "--dir", work)
        else:
            frozen_bundle(work, assets, manifest, state, bundle, source)
            attach(tag, bundle, work, starter=starter, bundle_manifest=manifest)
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
            current = release(tag)
            require(current is not None, "RELEASE_UNAVAILABLE")
            if current["isDraft"]:
                if "SHA256SUMS" in manifest["files"]:
                    verify_before_publish(manifest, work, source)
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
    for operation in ("draft", "seal"):
        p = sub.add_parser(operation)
        p.add_argument("--assets", type=Path, required=True)
        p.add_argument("--commit", required=True)
        p.add_argument("--source-run", required=True)
    p = sub.add_parser("find-freeze")
    p.add_argument("--tag", required=True)
    p.add_argument("--run-number", type=int, required=True)
    p.add_argument("--run-attempt", type=int, required=True)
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
        elif args.cmd == "seal":
            seal(args.assets, args.commit, args.source_run)
        elif args.cmd == "find-freeze":
            name, artifact_id, sequence = find_freeze(args.tag, args.commit, args.source_run, args.run_number, args.run_attempt)
            with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
                out.write(f"name={name}\nid={artifact_id}\nsequence={sequence}\n")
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
