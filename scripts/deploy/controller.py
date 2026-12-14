"""Root-owned deployment state machine. No commands or paths come from CI."""
import base64
from contextlib import contextmanager
from datetime import datetime, timezone
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pwd
import re
import shutil
import sqlite3
import stat
import subprocess
import tempfile
import time

from deploy import migration
from deploy.common import (DeployError, MAX_BUNDLE, VERSION, atomic_bytes, atomic_json,
                           canonical, check_publication_inventory, checked_file, copy_tree, deployed_asset_names, digest, extract,
                           identity, loads, public_tree, require, sync_dir, valid_id)
from deploy.http import fetch

PHASES = ["RESERVED", "CATALOG_READY", "SERVICE_READY", "RELEASE_PUBLIC",
          "MIRROR_READY", "SITE_READY", "FEED_COMMITTED", "COMPLETE"]
STEPS = {"prepare": ("RESERVED", "CATALOG_READY"),
         "upgrade-service": ("CATALOG_READY", "SERVICE_READY"),
         "verify-service": ("SERVICE_READY", "SERVICE_READY"),
         "confirm-public-release": ("SERVICE_READY", "RELEASE_PUBLIC"),
         "promote-mirror": ("RELEASE_PUBLIC", "MIRROR_READY"),
         "promote-site": ("MIRROR_READY", "SITE_READY"),
         "commit-feed": ("SITE_READY", "FEED_COMMITTED"),
         "finish": ("FEED_COMMITTED", "COMPLETE")}


def run(args, timeout=120, env=None, data=None):
    """Subprocess stderr may contain account/config data; publish category only."""
    try:
        result = subprocess.run([str(x) for x in args], input=data, capture_output=True,
                                timeout=timeout, env=env)
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise DeployError("COMMAND_UNAVAILABLE_OR_TIMEOUT") from exc
    require(result.returncode == 0, "COMMAND_FAILED")
    return result.stdout


class Controller:
    def __init__(self, config):
        self.c = config
        self.root = Path(config["state_root"])
        self.releases = Path(config["releases_root"])
        self.uploads = Path(config["upload_root"])
        for p in [self.root, self.releases, self.uploads, self.root / "states", self.root / "requests"]:
            p.mkdir(parents=True, exist_ok=True, mode=0o700)

    @contextmanager
    def lock(self, blocking=True):
        fd = os.open(self.c["lock"], os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
        try:
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | (0 if blocking else fcntl.LOCK_NB))
            except BlockingIOError as exc:
                raise DeployError("BUSY") from exc
            yield
        finally:
            os.close(fd)

    def path(self, release):
        return self.root / "states" / (valid_id(release) + ".json")

    def read(self, release):
        p = self.path(release)
        require(p.is_file(), "UNKNOWN_RELEASE")
        return loads(p.read_bytes(), 256 * 1024)

    def save(self, state, event=None):
        if event:
            state.setdefault("events", []).append({"event": event, "at": datetime.now(timezone.utc).isoformat()})
        atomic_json(self.path(state["release"]), state)

    def view(self, state):
        return {key: state.get(key) for key in ["release", "phase", "sequence", "manifest_sha256", "source_run", "busy", "error", "operation", "bundle_sha256", "feed_started", "rolled_back"]}

    def active(self):
        p = self.root / "lease.json"
        if p.exists():
            release = loads(p.read_bytes())["release"]
            if self.path(release).exists() and self.read(release)["phase"] == "COMPLETE":
                return None
            return release
        pending = [loads(path.read_bytes(), 256 * 1024)["release"] for path in (self.root / "states").glob("*.json") if loads(path.read_bytes(), 256 * 1024)["phase"] != "COMPLETE"]
        require(len(pending) <= 1, "LEASE_RECONCILIATION_REQUIRED")
        return pending[0] if pending else None

    def ensure_reservation(self, state):
        if state["phase"] == "COMPLETE":
            return
        atomic_json(self.root / "lease.json", {"release": state["release"]})
        stage = self.uploads / state["release"]
        stage.mkdir(mode=0o700, exist_ok=True)
        require(stage.is_dir() and not stage.is_symlink(), "UNSAFE_UPLOAD_DIRECTORY")
        user = pwd.getpwnam(self.c["upload_user"])
        os.chown(stage, user.pw_uid, user.pw_gid)

    def schema(self):
        p = Path(self.c["database"])
        require(p.is_file() and not p.is_symlink(), "UNSAFE_DATABASE")
        with sqlite3.connect(p.as_uri() + "?mode=ro", uri=True, timeout=15) as db:
            version = db.execute("PRAGMA user_version").fetchone()[0]
            rows = db.execute("SELECT version,checksum FROM schema_migrations ORDER BY version").fetchall()
        return version, [{"version": v, "sha256": h} for v, h in rows]

    def live_sequence(self):
        data = Path(self.c["feed_root"], "stable/current.json").read_bytes()
        return int(json.loads(base64.b64decode(loads(data)["payload_base64"]))["sequence"])

    def status(self, release=None):
        # Writers replace JSON atomically. Polling must not wait for a backup lock.
        release = release or self.active()
        return self.view(self.read(release)) if release else {"release": None, "phase": "IDLE"}

    def reserve(self, request):
        require(set(request) in [{"op", "manifest", "manifest_sha256", "expected_phase"}, {"op", "manifest", "manifest_sha256", "expected_phase", "renew_unfrozen"}], "REQUEST_FIELDS")
        require(type(request.get("renew_unfrozen", False)) is bool, "REQUEST_FIELDS")
        require(request["expected_phase"] == "DRAFT_READY", "PHASE_CONFLICT")
        manifest = request["manifest"]
        release = identity(manifest)
        mh = hashlib.sha256(canonical(manifest)).hexdigest()
        require(mh == request["manifest_sha256"], "MANIFEST_DIGEST_MISMATCH")
        with self.lock(False):
            active = self.active()
            require(active in {None, release}, "BUSY")
            if self.path(release).exists():
                state = self.read(release)
                require(state["manifest_sha256"] == mh, "IDENTITY_CONFLICT")
                self.ensure_reservation(state)
                if request.get("renew_unfrozen"):
                    require(state["phase"] == "RESERVED" and not state.get("bundle_sha256") and not state.get("busy"), "CANNOT_RENEW_FROZEN_SEQUENCE")
                    seqfile = self.root / "sequence.json"
                    next_seq = max(loads(seqfile.read_bytes())["sequence"], self.live_sequence()) + 1
                    atomic_json(seqfile, {"sequence": next_seq})
                    state["sequence"] = next_seq
                    self.save(state, "UNFROZEN_SEQUENCE_BURNED")
                return self.view(state)
            version, prefix = self.schema()
            approval = migration.check(self, manifest, version, prefix)
            live = loads(base64.b64decode(loads(Path(self.c["feed_root"], "stable/current.json").read_bytes())["payload_base64"]))
            versions = [target["version"] for target in live["targets"].values()]
            require(versions and all(isinstance(v, str) and re.fullmatch(VERSION, v) for v in versions), "INVALID_LIVE_RELEASE_VERSION")
            as_tuple = lambda v: tuple(map(int, v.split(".")))
            require(as_tuple(manifest["version"]) > max(as_tuple(v) for v in versions), "RELEASE_VERSION_NOT_INCREASING")
            seqfile = self.root / "sequence.json"
            previous = loads(seqfile.read_bytes())["sequence"] if seqfile.exists() else 0
            sequence = max(previous, self.live_sequence()) + 1
            # Burn a reservation before granting it. Lost ACK cannot reuse a number.
            atomic_json(seqfile, {"sequence": sequence})
            state = {"release": release, "phase": "RESERVED", "sequence": sequence,
                     "manifest": manifest, "manifest_sha256": mh, "source_run": manifest["source_run"],
                     "busy": False, "error": None}
            if approval:
                state["migration"] = approval
            self.save(state, "RESERVED")
            self.ensure_reservation(state)
            return self.view(state)

    def request(self, request):
        require(isinstance(request, dict) and isinstance(request.get("op"), str), "INVALID_REQUEST")
        if request["op"] == "status":
            require(set(request) <= {"op", "release"}, "REQUEST_FIELDS")
            return self.status(request.get("release"))
        if request["op"] == "reserve":
            return self.reserve(request)
        require(request["op"] in set(STEPS) | {"reconcile"}, "UNKNOWN_OPERATION")
        fields = {"op", "release", "manifest_sha256", "source_run", "expected_phase"}
        if request["op"] == "prepare":
            fields |= {"bundle_size", "bundle_sha256"}
        require(set(request) == fields, "REQUEST_FIELDS")
        release = valid_id(request["release"])
        with self.lock(False):
            state = self.read(release)
            require(state["manifest_sha256"] == request["manifest_sha256"] and state["source_run"] == request["source_run"], "IDENTITY_CONFLICT")
            if request["op"] == "reconcile":
                unit = "djhx-deploy-" + hashlib.sha256(release.encode()).hexdigest()[:16]
                require(not self.active_unit(unit), "BUSY")
                if state.get("busy"):
                    state.update(busy=False, error="WORKER_INTERRUPTED_RETRY_SAME_OPERATION")
                    self.save(state, "RECONCILED_INTERRUPTED_WORKER")
                return self.view(state)
            require(not state.get("busy"), "BUSY")
            before, after = STEPS[request["op"]]
            if request["op"] != "verify-service" and PHASES.index(state["phase"]) >= PHASES.index(after):
                return self.view(state)
            require(self.active() == release, "LEASE_CONFLICT")
            require(state["phase"] == request["expected_phase"] == before, "PHASE_CONFLICT")
            if request["op"] == "prepare":
                require(type(request["bundle_size"]) is int and 0 < request["bundle_size"] <= MAX_BUNDLE, "INVALID_BUNDLE_SIZE")
                require(isinstance(request["bundle_sha256"], str) and re.fullmatch(r"[a-f0-9]{64}", request["bundle_sha256"]), "INVALID_BUNDLE_DIGEST")
                require(state.get("bundle_sha256", request["bundle_sha256"]) == request["bundle_sha256"], "BUNDLE_CONFLICT")
                state["bundle_sha256"], state["bundle_size"] = request["bundle_sha256"], request["bundle_size"]
            require(not state.get("rolled_back"), "RECONCILE_REQUIRED_AFTER_ROLLBACK")
            state.update(busy=True, operation=request["op"], error=None)
            self.save(state, "REQUEST_" + request["op"])
            try:
                run(["systemd-run", "--quiet", "--collect", "--unit=djhx-deploy-" + hashlib.sha256(release.encode()).hexdigest()[:16],
                     "--property=MemoryMax=768M", "--property=TasksMax=64", "--property=RuntimeMaxSec=3600",
                     self.c["controller_entry"], "--worker", release], timeout=20)
            except DeployError:
                state.update(busy=False, error="WORKER_START_FAILED")
                self.save(state)
                raise
            return self.view(state)

    def worker(self, release):
        # Entire mutation holds the shared production lock, including backup handoff.
        with self.lock():
            state = self.read(release)
            require(state.get("busy") and state["operation"] in STEPS, "NO_PENDING_OPERATION")
            op = state["operation"]
            try:
                getattr(self, op.replace("-", "_"))(state)
                state["phase"] = STEPS[op][1]
                state.update(busy=False, error=None)
                self.save(state, state["phase"])
                if state["phase"] == "COMPLETE":
                    (self.root / "lease.json").unlink()
                    sync_dir(self.root)
            except Exception as exc:
                state.update(busy=False, error=exc.code if isinstance(exc, DeployError) else "INTERNAL_ERROR")
                self.save(state, "FAILED_" + op)
                raise DeployError(state["error"]) from None

    def tree(self, state):
        return self.releases / state["release"]

    def prepare(self, state):
        target = self.tree(state)
        if not target.exists():
            private = self.root / (state["release"] + ".tar.gz")
            if not private.exists():
                directory = os.open(self.uploads / state["release"], os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
                try:
                    fd = os.open("bundle.tar.gz", os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
                    with os.fdopen(fd, "rb") as src:
                        info = os.fstat(src.fileno())
                        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_size == state["bundle_size"], "UNSAFE_UPLOAD")
                        temporary_fd, temporary_name = tempfile.mkstemp(prefix=".pin-", dir=self.root)
                        try:
                            with os.fdopen(temporary_fd, "wb") as out:
                                remaining, checksum = state["bundle_size"], hashlib.sha256()
                                while remaining:
                                    chunk = src.read(min(remaining, 1024 * 1024))
                                    require(chunk, "UPLOAD_TRUNCATED")
                                    remaining -= len(chunk)
                                    checksum.update(chunk)
                                    out.write(chunk)
                                require(src.read(1) == b"" and checksum.hexdigest() == state["bundle_sha256"], "UPLOAD_DIGEST_MISMATCH")
                                out.flush()
                                os.fsync(out.fileno())
                            os.replace(temporary_name, private)
                            sync_dir(self.root)
                        finally:
                            if os.path.exists(temporary_name):
                                os.unlink(temporary_name)
                finally:
                    os.close(directory)
            checked_file(private, {"size": state["bundle_size"], "sha256": state["bundle_sha256"]})
            pending = self.releases / (".prepare-" + state["release"])
            if pending.exists():
                require(pending.is_dir() and not pending.is_symlink(), "UNSAFE_PARTIAL_EXTRACTION")
                shutil.rmtree(pending)
            extract(private, pending)
            os.rename(pending, target)
            sync_dir(self.releases)
        entries = set(p.name for p in target.iterdir())
        require({"manifest.json", "assets", "site", "downloads", "updates"} <= entries <= {"manifest.json", "assets", "site", "downloads", "updates", "server", "web", ".server-prepare", ".web-prepare"}, "BUNDLE_CONTENTS")
        require(loads((target / "manifest.json").read_bytes()) == state["manifest"], "MANIFEST_MISMATCH")
        version = state["manifest"]["version"]
        files = state["manifest"]["files"]
        for name in deployed_asset_names(version):
            checked_file(target / "assets" / name, files[name])
        self.save(state, "STAGED")
        for name, archive in [("server", f"djhx-memo-server-{version}-linux-amd64.tar.gz"), ("web", f"djhx-memo-{version}-web.tar.gz")]:
            if not (target / name).exists():
                pending = target / ("." + name + "-prepare")
                if pending.exists():
                    require(pending.is_dir() and not pending.is_symlink(), "UNSAFE_PARTIAL_EXTRACTION")
                    # Fixed root-owned private derived path, never an uploader path.
                    shutil.rmtree(pending)
                extract(target / "assets" / archive, pending)
                os.rename(pending, target / name)
                sync_dir(target)
        web = loads((target / "web/release.json").read_bytes())
        require(web["version"] == version and web["commit"] == state["manifest"]["commit"], "WEB_IDENTITY_MISMATCH")
        binary = self.candidate(state)
        require(binary.is_file() and not binary.is_symlink(), "MISSING_SERVER_BINARY")
        # The service account needs directory traversal; private transport files stay 0600.
        for p in [self.releases, target, target / "server", binary.parent, target / "web", target / "site"]:
            p.chmod(0o755)
        public_tree(target / "web")
        public_tree(target / "site")
        binary.chmod(0o755)
        expected = f"djhx-memo-server {version} ({state['manifest']['commit']})"
        require(run(["runuser", "-u", self.c["service_user"], "--", binary, "version"]).decode().strip() == expected, "SERVER_IDENTITY_MISMATCH")
        tools = Path(self.c["tools_root"])
        run(["python3", "-I", tools / "prepare-download-assets.py", "--verify", target / "downloads"])
        if "SHA256SUMS" in files:
            mirror = loads((target / "downloads/manifest.json").read_bytes())
            require(mirror["tag"] == state["manifest"]["tag"] and
                    all(files.get(name) == item for name, item in mirror["files"].items()), "MIRROR_RELEASE_MISMATCH")
        if tuple(map(int, version.split("."))) >= (0, 3, 7):
            # The stable bootstrap URLs move atomically with the homepage.
            for name in ("install.sh", "install.ps1"):
                script = target / "downloads/releases" / state["manifest"]["tag"] / name
                checked_file(script, files[name])
                require(files[name]["size"] <= 65536, "INVALID_INSTALLER_SIZE")
                atomic_bytes(target / "site" / name, script.read_bytes(), 0o644)
        run(["python3", "-I", tools / "check-deploy-site.py", target / "site", state["manifest"]["tag"]])
        self.validate_catalog(state)
        self.check_source(state)
        require(shutil.disk_usage(self.root).free > Path(self.c["database"]).stat().st_size * 4 + state["bundle_size"] * 2, "INSUFFICIENT_SPACE")

    def check_source(self, state):
        approval = migration.check(self, state["manifest"], *self.schema(), state.get("migration"))
        require(approval == state.get("migration"), "MIGRATION_SOURCE_CHANGED")

    def candidate(self, state):
        version = state["manifest"]["version"]
        return self.tree(state) / "server" / f"djhx-memo-server-{version}-linux-amd64" / "memo-server-linux-amd64"

    def validate_catalog(self, state):
        tree = self.tree(state)
        catalog = tree / "updates/stable/current.json"
        args = [self.c["validator"], catalog]
        version = state["manifest"]["version"]
        targets = {"windows-x86_64-nsis": "windows-x64-setup.exe", "android-universal-apk": "android.apk"}
        # A recovery job can still consume the frozen catalog of an older reviewed tag.
        if tuple(map(int, version.split("."))) >= (0, 3, 2):
            targets["linux-x86_64-deb"] = "linux-amd64.deb"
        for target, suffix in targets.items():
            args += ["--asset", target, tree / "assets" / f"djhx-memo-{version}-{suffix}"]
        run(args)
        payload = loads(base64.b64decode(loads(catalog.read_bytes())["payload_base64"]))
        require(set(payload["targets"]) == set(targets), "CATALOG_TARGET_MISMATCH")
        if "linux-x86_64-deb" in targets:
            # A release promotes all three active candidates. An independent,
            # higher-sequence withdrawal can still retain its signed asset metadata.
            current = {f"{target}@{version}" for target in targets}
            require(current.isdisjoint(payload.get("withdrawn", [])), "CATALOG_TARGET_WITHDRAWN")
        require(int(payload["sequence"]) == state["sequence"], "SEQUENCE_MISMATCH")
        for value in payload["targets"].values():
            require(value["commit"] == state["manifest"]["commit"] and value["version"] == state["manifest"]["version"], "CATALOG_IDENTITY_MISMATCH")
        checked_file(tree / f"updates/stable/catalog-{state['sequence']}.json", {"size": catalog.stat().st_size, "sha256": digest(catalog)})
        state["catalog_sha256"] = digest(catalog)

    def active_unit(self, unit):
        result = subprocess.run(["systemctl", "show", unit, "--property=ActiveState", "--value"], capture_output=True)
        return result.returncode == 0 and result.stdout.strip() not in {b"inactive", b"failed", b""}

    def runtime(self):
        pid = int(run(["systemctl", "show", self.c["service"], "--property=MainPID", "--value"]).strip())
        require(pid > 0, "SERVICE_NOT_RUNNING")
        require(os.path.samefile(f"/proc/{pid}/exe", self.c["binary"]), "RUNNING_BINARY_MISMATCH")
        return hashlib.sha256(Path(f"/proc/{pid}/cmdline").read_bytes()).hexdigest()

    def link(self, destination, target):
        destination = Path(destination)
        pending = destination.with_name("." + destination.name + ".deploy-link-" + hashlib.sha256(str(target).encode()).hexdigest()[:16])
        if pending.is_symlink():
            require(os.readlink(pending) == str(target), "PENDING_LINK_CONFLICT")
        else:
            require(not pending.exists(), "PENDING_LINK_CONFLICT")
            os.symlink(str(target), pending)
        os.replace(pending, destination)
        sync_dir(destination.parent)

    def install_binary(self, source):
        target = Path(self.c["binary"])
        require(target.is_file() and not target.is_symlink(), "UNSAFE_BINARY_DESTINATION")
        atomic_bytes(target, Path(source).read_bytes(), 0o755)

    def health(self, state=None):
        require(self.active_unit(self.c["service"]), "SERVICE_NOT_ACTIVE")
        fetch(self.c["local_origin"] + "/healthz")
        fetch(self.c["public_origin"] + "/healthz")
        if state:
            require(digest(self.c["binary"]) == digest(self.candidate(state)), "LIVE_BINARY_MISMATCH")
            rows = state["manifest"]["server_migrations"]
            require(self.schema() == (len(rows), rows), "LIVE_SCHEMA_MISMATCH")
            require(self.runtime() == state["runtime_sha256"], "RUNTIME_CONFIG_CHANGED")
            require(digest(self.c["epoch"]) == state["epoch_sha256"], "EPOCH_CHANGED")
            # release.json is deliberately outside the server's public asset allowlist.
            require((Path(self.c["web"]) / "release.json").read_bytes() == (self.tree(state) / "web/release.json").read_bytes(), "INSTALLED_WEB_IDENTITY_MISMATCH")
            require(fetch(self.c["public_origin"] + "/app/") == (self.tree(state) / "web/index.html").read_bytes(), "WEB_INDEX_MISMATCH")
            # Check all generated app assets, not just a health endpoint.
            for path in (self.tree(state) / "web/assets").rglob("*"):
                if path.is_file():
                    fetch(self.c["public_origin"] + "/app/assets/" + path.relative_to(self.tree(state) / "web/assets").as_posix(), {"size": path.stat().st_size, "sha256": digest(path)})

    def verify_recovery(self, state):
        recovery = self.root / "recovery" / state["release"]
        attempt = recovery / f"attempt-{state['backup_generation']:06d}"
        receipt = loads((attempt / "complete.json").read_bytes())
        require(digest(recovery / "server") == state["original_binary_sha256"]
                and receipt == {"paired_sha256": digest(attempt / "paired.cms"),
                                "runtime_sha256": digest(attempt / "runtime.cms")},
                "RECOVERY_DIGEST_MISMATCH")

    def upgrade_service(self, state):
        self.validate_catalog(state)
        if state.get("service_installed"):
            self.health(state)
            self.end_maintenance(state)
            return
        # A killed worker may have left the database on any migration, including
        # the target with new writes. Only a local forward confirmation can resume.
        require(not (state.get("migration") and state.get("switch_started")),
                "MIGRATION_RECOVERY_REQUIRED")
        self.check_source(state)
        require(self.active_unit(self.c["service"]) or state.get("maintenance"), "SERVICE_ALREADY_STOPPED")
        require(not self.active_unit(self.c["backup_service"]), "BACKUP_BUSY")
        recovery = self.root / "recovery" / state["release"]
        recovery.mkdir(parents=True, exist_ok=True, mode=0o700)
        if state.get("backup_complete") and (state.get("migration") or (
                self.active_unit(self.c["service"]) and digest(self.c["binary"]) == state["original_binary_sha256"])):
            # Old service may have accepted writes after a failed maintenance window.
            state["backup_complete"] = False
            self.save(state, "PREVIOUS_BACKUP_RETAINED_FRESH_GENERATION_REQUIRED")
        if "runtime_sha256" not in state:
            state.update(runtime_sha256=self.runtime(), epoch_sha256=digest(self.c["epoch"]),
                         original_binary_sha256=digest(self.c["binary"]),
                         timer_active=self.active_unit(self.c["backup_timer"]), maintenance=True)
            self.save(state, "MAINTENANCE_ENTERED")
        elif state.get("migration"):
            require(digest(self.c["epoch"]) == state["epoch_sha256"], "EPOCH_CHANGED")
            if self.active_unit(self.c["service"]):
                require(self.runtime() == state["runtime_sha256"], "RUNTIME_CONFIG_CHANGED")
            state["maintenance"] = True
            self.save(state, "MAINTENANCE_REENTERED")
        atomic_json(self.root / "maintenance.json", {"release": state["release"]})
        changed = False
        try:
            run(["systemctl", "stop", self.c["backup_timer"]])
            # A timer already queued before maintenance is blocked by the shared guard.
            require(not self.active_unit(self.c["backup_service"]), "BACKUP_BUSY")
            require(digest(self.c["binary"]) in {state["original_binary_sha256"], digest(self.candidate(state))}, "INTERRUPTED_BINARY_CONFLICT")
            if not (recovery / "server").exists():
                require(digest(self.c["binary"]) == state["original_binary_sha256"], "MISSING_ORIGINAL_BINARY")
                atomic_bytes(recovery / "server", Path(self.c["binary"]).read_bytes(), 0o700)
            web = Path(self.c["web"])
            if not state.get("old_web"):
                if web.is_symlink():
                    target = Path(os.readlink(web))
                    require(target.is_absolute() and target.is_relative_to(self.releases), "UNTRUSTED_WEB_LINK")
                    state["old_web"] = str(target)
                else:
                    require(self.c.get("allow_initial_web_conversion") is True and web.is_dir(), "WEB_BOOTSTRAP_APPROVAL_REQUIRED")
                    old_web = self.releases / ("bootstrap-" + state["release"])
                    if not old_web.exists():
                        pending = old_web.with_name("." + old_web.name + "-prepare")
                        if pending.exists():
                            require(pending.is_dir() and not pending.is_symlink(), "UNSAFE_PARTIAL_BOOTSTRAP")
                            shutil.rmtree(pending)
                        copy_tree(web, pending)
                        os.rename(pending, old_web)
                        sync_dir(self.releases)
                    state["old_web"] = str(old_web)
                self.save(state)
            self.check_source(state)
            run(["systemctl", "stop", self.c["service"]])
            if not state.get("backup_complete"):
                attempts = [int(p.name[8:]) for p in recovery.glob("attempt-*") if p.name[8:].isdigit()]
                generation = max(attempts, default=0) + 1
                attempt = recovery / f"attempt-{generation:06d}"
                attempt.mkdir(mode=0o700)
                env = dict(os.environ, DJHX_ATTACHMENT_AUTO_GC="0")
                run(["runuser", "-u", self.c["service_user"], "--", self.c["backup_script"]], timeout=1800, env=env)
                day = datetime.now(timezone.utc).strftime("%Y-%m-%d")
                source = Path(self.c["backup_export"]) / f"memo-paired-daily-{day}.cms"
                require(source.is_file() and not source.is_symlink() and source.stat().st_size > 0, "MISSING_ENCRYPTED_BACKUP")
                # Recovery archives may exceed the worker's entire memory budget.
                with os.fdopen(os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as src:
                    info = os.fstat(src.fileno())
                    require(stat.S_ISREG(info.st_mode) and info.st_size > 0, "MISSING_ENCRYPTED_BACKUP")
                    with (attempt / "paired.cms").open("xb") as out:
                        os.fchmod(out.fileno(), 0o600)
                        shutil.copyfileobj(src, out, 1024 * 1024)
                        out.flush()
                        os.fsync(out.fileno())
                        require(out.tell() == info.st_size, "BACKUP_TRUNCATED")
                run(["openssl", "cms", "-cmsout", "-inform", "DER", "-in", attempt / "paired.cms", "-noout"])
                # Encrypt epoch, service unit/drop-ins and configured runtime material separately.
                import tarfile
                import io
                memory = io.BytesIO()
                with tarfile.open(fileobj=memory, mode="w") as archive:
                    for fixed in self.c["recovery_paths"]:
                        p = Path(fixed)
                        require(p.exists() and not p.is_symlink(), "UNSAFE_RECOVERY_PATH")
                        archive.add(p, arcname=p.as_posix().lstrip("/"), recursive=True)
                encrypted = run(["openssl", "cms", "-encrypt", "-aes-256-gcm", "-binary", "-outform", "DER", "-recip", self.c["recipient"], "-keyopt", "rsa_padding_mode:oaep", "-keyopt", "rsa_oaep_md:sha256"], data=memory.getvalue())
                atomic_bytes(attempt / "runtime.cms", encrypted)
                atomic_json(attempt / "complete.json", {"paired_sha256": digest(attempt / "paired.cms"), "runtime_sha256": digest(attempt / "runtime.cms")})
                state["backup_generation"] = generation
                state["backup_complete"] = True
                self.save(state, "BACKED_UP")
            self.verify_recovery(state)
            require(digest(self.c["epoch"]) == state["epoch_sha256"], "EPOCH_CHANGED")
            self.check_source(state)
            state["switch_started"] = True
            self.save(state, "SWITCH_STARTED")
            if state.get("migration"):
                migration.consume(self, state)
                self.save(state, "MIGRATION_APPROVAL_CONSUMED")
            self.install_binary(self.candidate(state))
            changed = True
            if web.exists() and not web.is_symlink():
                preserved = web.with_name("web.pre-automation-" + state["release"])
                require(not preserved.exists(), "WEB_BOOTSTRAP_CONFLICT")
                os.rename(web, preserved)
            self.link(web, self.tree(state) / "web")
            run(["systemctl", "start", self.c["service"]])
            self.wait_health(state)
            state["service_installed"] = True
            self.save(state, "SERVICE_INSTALLED")
        except Exception:
            if state.get("migration") and state.get("switch_started"):
                state["service_installed"] = False
                try:
                    run(["systemctl", "stop", self.c["service"]])
                finally:
                    self.save(state, "MIGRATION_RECOVERY_REQUIRED")
                raise DeployError("MIGRATION_RECOVERY_REQUIRED") from None
            state["backup_complete"] = False
            state["service_installed"] = False
            if changed:
                run(["systemctl", "stop", self.c["service"]])
                rows = state["manifest"]["server_migrations"]
                require(self.schema() == (len(rows), rows), "SCHEMA_CHANGED_NO_AUTOMATIC_ROLLBACK")
                self.install_binary(recovery / "server")
                self.link(self.c["web"], state["old_web"])
                run(["systemctl", "start", self.c["service"]])
                self.wait_health()
                state["rolled_back"] = True
                self.save(state, "ROLLED_BACK_SAME_SCHEMA")
            elif not self.active_unit(self.c["service"]):
                if state.get("migration"):
                    m = state["migration"]
                    require(self.schema() == (m["source"], state["manifest"]["server_migrations"][:m["source"]])
                            and digest(self.c["binary"]) == m["binary_sha256"], "MIGRATION_SOURCE_CHANGED")
                run(["systemctl", "start", self.c["service"]])
            raise
        finally:
            if not state.get("migration") or state.get("service_installed") or (
                    not state.get("switch_started") and self.active_unit(self.c["service"])):
                self.end_maintenance(state)

    def end_maintenance(self, state):
        if state.get("timer_active"):
            run(["systemctl", "start", self.c["backup_timer"]])
        marker = self.root / "maintenance.json"
        if marker.exists():
            marker.unlink()
        state["maintenance"] = False
        self.save(state)

    def wait_health(self, state=None):
        for attempt in range(30):
            try:
                self.health(state)
                return
            except DeployError:
                if attempt == 29:
                    raise
                time.sleep(2)

    def confirm_public_release(self, state):
        self.health(state)
        tag = state["manifest"]["tag"]
        info = loads(fetch(f"https://api.github.com/repos/{self.c['repository']}/releases/tags/{tag}"), 4 * 1024 * 1024)
        require(info.get("draft") is False and info.get("prerelease") is False and info.get("tag_name") == tag, "RELEASE_NOT_PUBLIC")
        if "SHA256SUMS" in state["manifest"]["files"]:
            check_publication_inventory(state["manifest"], info.get("assets"))
        for name, expected in state["manifest"]["files"].items():
            fetch(f"https://github.com/{self.c['repository']}/releases/download/{tag}/{name}", expected)

    def verify_service(self, state):
        # SERVICE_READY is historical; resume must recheck immediately before publish.
        self.health(state)
        self.validate_catalog(state)
        state["service_verified_at"] = datetime.now(timezone.utc).isoformat()

    def promote_mirror(self, state):
        tree = self.tree(state)
        run(["python3", "-I", Path(self.c["tools_root"]) / "publish-download-assets.py", "--source", tree / "downloads", "--destination", self.c["download_root"]], timeout=600)
        tag = state["manifest"]["tag"]
        manifest = loads((tree / "downloads/manifest.json").read_bytes())
        for name, expected in manifest["files"].items():
            fetch(f"{self.c['public_origin']}/downloads/releases/{tag}/{name}", expected)

    def promote_site(self, state):
        run(["nginx", "-t"])
        site = Path(self.c["site"])
        require(site.is_symlink(), "UNSAFE_SITE_ENTRY")
        if "old_site" not in state:
            state["old_site"] = os.readlink(site)
            self.save(state)
        latest_config = Path(self.c["download_root"]) / "latest-deb.conf"
        require(latest_config.is_file() and not latest_config.is_symlink(), "LATEST_ROUTE_NOT_CONFIGURED")
        if "old_latest" not in state:
            state["old_latest"] = base64.b64encode(latest_config.read_bytes()).decode()
            self.save(state)
        updates_link = self.tree(state) / "site/updates"
        if updates_link.is_symlink():
            require(os.readlink(updates_link) == self.c["feed_root"], "SITE_FEED_LINK_CONFLICT")
        else:
            require(not updates_link.exists(), "SITE_FEED_LINK_CONFLICT")
            updates_link.symlink_to(self.c["feed_root"])
        tag, version = state["manifest"]["tag"], state["manifest"]["version"]
        try:
            atomic_bytes(latest_config, f"return 302 /downloads/releases/{tag}/djhx-memo-{version}-linux-amd64.deb;\n".encode(), 0o644)
            run(["nginx", "-t"])
            self.link(site, self.tree(state) / "site")
            run(["systemctl", "reload", "nginx"])
            # reload returns before replacement workers have accepted connections.
            for attempt in range(30):
                try:
                    require(fetch(self.c["public_origin"] + "/downloads.json") == (self.tree(state) / "site/downloads.json").read_bytes(), "PUBLIC_SITE_MISMATCH")
                    require(fetch(self.c["public_origin"] + "/") == (self.tree(state) / "site/index.html").read_bytes(), "PUBLIC_SITE_INDEX_MISMATCH")
                    if tuple(map(int, version.split("."))) >= (0, 3, 7):
                        for name in ("install.sh", "install.ps1"):
                            fetch(self.c["public_origin"] + "/" + name, state["manifest"]["files"][name])
                    deb = f"djhx-memo-{version}-linux-amd64.deb"
                    fetch(self.c["public_origin"] + "/downloads/latest/djhx-memo-linux-amd64.deb", state["manifest"]["files"][deb])
                    require(fetch(self.c["public_origin"] + "/updates/stable/current.json") == (Path(self.c["feed_root"]) / "stable/current.json").read_bytes(), "SITE_FEED_ROUTE_BROKEN")
                    break
                except DeployError:
                    if attempt == 29:
                        raise
                    time.sleep(1)
        except Exception:
            self.link(site, state["old_site"])
            atomic_bytes(latest_config, base64.b64decode(state["old_latest"]), 0o644)
            run(["nginx", "-t"])
            run(["systemctl", "reload", "nginx"])
            raise

    def commit_feed(self, state):
        self.validate_catalog(state)
        current = Path(self.c["feed_root"]) / "stable/current.json"
        data = (self.tree(state) / "updates/stable/current.json").read_bytes()
        if digest(current) == hashlib.sha256(data).hexdigest():
            require(fetch(self.c["public_origin"] + "/updates/stable/current.json") == data, "PUBLIC_FEED_MISMATCH_FORWARD_ONLY")
            return
        require(self.live_sequence() < state["sequence"], "FEED_FORWARD_ONLY")
        versioned = current.with_name(f"catalog-{state['sequence']}.json")
        if versioned.exists():
            require(versioned.read_bytes() == data, "CATALOG_CONFLICT")
        else:
            atomic_bytes(versioned, data, 0o644)
        state["feed_started"] = True
        self.save(state, "FEED_COMMIT_STARTED")
        atomic_bytes(current, data, 0o644)
        require(fetch(self.c["public_origin"] + "/updates/stable/current.json") == data, "PUBLIC_FEED_MISMATCH_FORWARD_ONLY")

    def finish(self, state):
        self.health(state)
        require(digest(Path(self.c["feed_root"]) / "stable/current.json") == state["catalog_sha256"], "FINAL_FEED_MISMATCH")
        require(fetch(self.c["public_origin"] + "/updates/stable/current.json") == (self.tree(state) / "updates/stable/current.json").read_bytes(), "FINAL_PUBLIC_FEED_MISMATCH")


def main(config_path):
    import sys
    try:
        c = Controller(loads(Path(config_path).read_bytes()))
        if len(sys.argv) == 3 and sys.argv[1] == "--worker":
            c.worker(valid_id(sys.argv[2]))
            return
        require(len(sys.argv) == 1, "ARGUMENTS_FORBIDDEN")
        request = loads(sys.stdin.buffer.read(65537))
        print(json.dumps(c.request(request), separators=(",", ":")))
    except DeployError as exc:
        print(json.dumps({"error": exc.code}))
        raise SystemExit(1) from None
    except Exception:
        print('{"error":"INTERNAL_ERROR"}')
        raise SystemExit(1) from None
