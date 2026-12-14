"""Host-only authorization for one forward schema migration. Never a remote RPC."""
import argparse
import hashlib
import os
from pathlib import Path
import stat
import sys
import time

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from deploy.common import (DeployError, atomic_json, canonical, digest, identity, loads,
                           require, sync_dir, valid_id)


def permit_path(ctrl, release):
    return ctrl.root / "migrations" / (valid_id(release) + ".json")


def binding(manifest, source, binary):
    """Bind the exact reviewed artifact set, including its ordered SQL checksums."""
    return dict(release=identity(manifest), source_run=manifest["source_run"],
                manifest_sha256=hashlib.sha256(canonical(manifest)).hexdigest(),
                source=source, target=len(manifest["server_migrations"]), binary_sha256=binary)


def authorize(ctrl, manifest, source, binary, hours):
    """Issue or renew a short-lived local approval under the shared deployment lock."""
    release = identity(manifest)
    with ctrl.lock(False):
        require(ctrl.active() in (None, release), "LEASE_CONFLICT")
        current, rows = ctrl.schema()
        require(current == source and 0 < source < len(manifest["server_migrations"])
                and rows == manifest["server_migrations"][:source], "MIGRATION_PREFIX_MISMATCH")
        require(digest(ctrl.c["binary"]) == binary, "MIGRATION_BINARY_MISMATCH")
        require(1 <= hours <= 24, "INVALID_APPROVAL_DURATION")
        item = binding(manifest, source, binary)
        if ctrl.path(release).exists():
            state = ctrl.read(release)
            require(state.get("migration") == item and state["phase"] in ("RESERVED", "CATALOG_READY")
                    and not state.get("busy") and not state.get("switch_started"), "MIGRATION_ALREADY_STARTED")
        now = int(time.time())
        record = dict(item, created=now, expires=now + hours * 3600)
        path = permit_path(ctrl, release)
        path.parent.mkdir(mode=0o700, exist_ok=True)
        require(not path.parent.is_symlink(), "UNSAFE_MIGRATION_DIRECTORY")
        atomic_json(path.parent / f"{release}.{time.time_ns()}.issued", record)
        atomic_json(path, record)
        return record


def check(ctrl, manifest, version, rows, expected=None):
    """Return the bound migration or None for an unchanged, completely matched schema."""
    target = manifest["server_migrations"]
    require(0 < version <= len(target) and rows == target[:version], "MIGRATION_PREFIX_MISMATCH")
    if version == len(target):
        require(expected is None, "MIGRATION_SOURCE_CHANGED")
        return None
    path = permit_path(ctrl, identity(manifest))
    require(path.is_file() and not path.is_symlink() and not path.parent.is_symlink(),
            "MIGRATION_APPROVAL_REQUIRED")
    st = path.stat()
    require(st.st_uid == os.geteuid() and stat.S_IMODE(st.st_mode) == 0o600 and st.st_nlink == 1,
            "UNSAFE_MIGRATION_APPROVAL")
    item = loads(path.read_bytes())
    created, expires = item.pop("created", None), item.pop("expires", None)
    require(type(created) is int and type(expires) is int and created <= time.time() < expires
            and expires - created <= 86400, "MIGRATION_APPROVAL_EXPIRED")
    require(item == binding(manifest, version, digest(ctrl.c["binary"])) and
            (expected is None or item == expected), "MIGRATION_APPROVAL_MISMATCH")
    return item


def consume(ctrl, state):
    """Once the switch begins the permit cannot authorize another attempt."""
    path = permit_path(ctrl, state["release"])
    path.rename(path.with_suffix(".consumed"))
    sync_dir(path.parent)


def confirm_forward(ctrl, release, mh):
    """Accept an already repaired target only after a host administrator rechecks it."""
    with ctrl.lock(False):
        state = ctrl.read(release)
        require(ctrl.active() == release and state["manifest_sha256"] == mh
                and state["phase"] == "CATALOG_READY" and state.get("migration")
                and state.get("switch_started") and state.get("backup_complete")
                and not state.get("service_installed") and not state.get("busy"), "MIGRATION_RECOVERY_NOT_PENDING")
        ctrl.verify_recovery(state)
        ctrl.validate_catalog(state)
        ctrl.health(state)
        if permit_path(ctrl, release).exists():
            consume(ctrl, state)
        state.update(service_installed=True, error=None)
        ctrl.save(state, "MIGRATION_ACCEPTED_BY_OPERATOR")
        ctrl.end_maintenance(state)


def main():
    from deploy.controller import Controller
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["authorize", "confirm-forward"])
    parser.add_argument("--release", required=True, help="vVERSION-FULL_COMMIT")
    parser.add_argument("--manifest-file-sha256", required=True)
    parser.add_argument("--from-schema", type=int)
    parser.add_argument("--to-schema", type=int)
    parser.add_argument("--binary-sha256")
    parser.add_argument("--hours", type=int, default=2)
    args = parser.parse_args()
    require(os.geteuid() == 0, "ROOT_REQUIRED")
    data = sys.stdin.buffer.read(65537)
    require(hashlib.sha256(data).hexdigest() == args.manifest_file_sha256, "MANIFEST_DIGEST_MISMATCH")
    manifest = loads(data)
    require(data == canonical(manifest) + b"\n" and identity(manifest) == args.release, "IDENTITY_CONFLICT")
    ctrl = Controller(loads(Path("/etc/djhx-memo-deploy/production.json").read_bytes()))
    if args.action == "authorize":
        require(len(manifest["server_migrations"]) == args.to_schema, "MIGRATION_TARGET_MISMATCH")
        record = authorize(ctrl, manifest, args.from_schema, args.binary_sha256, args.hours)
        print("Authorized", args.release, "until", record["expires"])
    else:
        confirm_forward(ctrl, args.release, hashlib.sha256(canonical(manifest)).hexdigest())
        print("Revalidated", args.release)


if __name__ == "__main__":
    try:
        main()
    except DeployError as error:
        raise SystemExit(error.code) from None
