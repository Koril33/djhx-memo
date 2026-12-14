#!/usr/bin/env python3
"""Explicit root-only Linux integration drill, all writes confined to a fresh sandbox.

Uses real systemd, Go, SQLite, paired encrypted backup and a loopback-only nginx.
Native packages and catalog are test fixtures; signature verification is exercised
separately with the real pinned validator. Never install this harness in production.
"""
import argparse
import base64
from datetime import datetime, timezone
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import pwd
import re
import shutil
import signal
import socket
import subprocess
import sys
import tarfile
import time
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from deploy import controller as module
from deploy.common import (DeployError, atomic_bytes, atomic_json, canonical, deployed_asset_names,
                           digest, release_asset_names, require)
from deploy.manifest import build


def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Sandbox:
    def __init__(self, base, candidate, source, commit):
        self.base, self.candidate, self.source, self.commit = base, candidate, source, commit
        self.unit = base.name
        self.app = pwd.getpwnam("djhx-memo")
        self.go_port, self.http_port = port(), port()
        self.unit_path = Path("/etc/systemd/system") / (self.unit + ".service")
        self.timer_path = self.unit_path.with_suffix(".timer")
        self.backup_unit = self.unit + "-backup.service"
        self.trace = []

    def call(self, args, **kwargs):
        self.trace.append([str(x) for x in args])
        if args == ["nginx", "-t"]:
            return module_original_run(["nginx", "-p", self.base, "-c", self.base / "nginx.conf", "-t"], **kwargs)
        if args == ["systemctl", "reload", "nginx"]:
            return module_original_run(["nginx", "-p", self.base, "-c", self.base / "nginx.conf", "-s", "reload"], **kwargs)
        return module_original_run(args, **kwargs)

    def setup(self):
        b = self.base
        b.mkdir(mode=0o755)
        for name in ["data", "data/db", "data/runtime", "data/attachments", "data/backups", "export"]:
            p = b / name
            p.mkdir(mode=0o700)
            os.chown(p, self.app.pw_uid, self.app.pw_gid)
        (b / "export").chmod(0o2750)
        shutil.copyfile("/usr/local/bin/memo-server", b / "server")
        (b / "server").chmod(0o755)
        (b / "web").mkdir(mode=0o755)
        (b / "web/index.html").write_text("old web", encoding="utf-8")
        (b / "site-old").mkdir()
        (b / "site-old/index.html").write_text("old site", encoding="utf-8")
        (b / "site").symlink_to(b / "site-old")
        (b / "feed/stable").mkdir(parents=True)
        atomic_bytes(b / "feed/stable/current.json", canonical({"payload_base64": base64.b64encode(b'{"sequence":"25","targets":{"windows":{"version":"0.2.14"}}}').decode()}), 0o644)
        (b / "site-old/updates").symlink_to(b / "feed")
        (b / "downloads").mkdir()
        atomic_bytes(b / "downloads/latest-deb.conf", b"return 302 /old.deb;\n", 0o644)
        shutil.copyfile("/etc/djhx-memo-backup/recipient.pem", b / "recipient.pem")
        (b / "recipient.pem").chmod(0o644)
        atomic_bytes(b / "backup", ("#!/bin/sh\nexec env DJHX_PAIRED_SERVER_BIN=" + str(b / "server") + " DJHX_PAIRED_ROOT=" + str(b / "data") + " DJHX_PAIRED_EXPORT=" + str(b / "export") + " DJHX_PAIRED_RECIPIENT=" + str(b / "recipient.pem") + " DJHX_ATTACHMENT_AUTO_GC=0 /usr/local/libexec/djhx-memo-paired-backup\n").encode(), 0o755)
        args = f"{b}/server serve --dev-http --db {b}/data/db/memo.db --epoch-file {b}/data/runtime/epoch --attachments-dir {b}/data/attachments --attachments-users all --listen 127.0.0.1:{self.go_port} --web-origin http://127.0.0.1:{self.http_port} --web-dir {b}/web"
        atomic_bytes(self.unit_path, f"[Unit]\nDescription=Isolated release controller drill\n[Service]\nUser=djhx-memo\nGroup=djhx-memo\nInaccessiblePaths=/var/lib/djhx-memo\nExecStart={args}\n".encode(), 0o644)
        atomic_bytes(Path("/etc/systemd/system") / self.backup_unit, b"[Service]\nType=oneshot\nExecStart=/bin/true\n", 0o644)
        atomic_bytes(self.timer_path, f"[Timer]\nOnCalendar=2099-01-01\nUnit={self.backup_unit}\n".encode(), 0o644)
        module_original_run(["systemctl", "daemon-reload"])
        module_original_run(["systemctl", "start", self.unit + ".service", self.unit + ".timer"])
        config = {
            "repository": "Koril33/djhx-memo", "state_root": str(b / "state"), "releases_root": str(b / "releases"),
            "upload_root": str(b / "uploads"), "upload_user": "koril", "lock": str(b / "deploy.lock"),
            "database": str(b / "data/db/memo.db"), "epoch": str(b / "data/runtime/epoch"),
            "binary": str(b / "server"), "web": str(b / "web"), "site": str(b / "site"),
            "feed_root": str(b / "feed"), "download_root": str(b / "downloads"), "service_user": "djhx-memo",
            "service": self.unit + ".service", "backup_timer": self.unit + ".timer", "backup_service": self.backup_unit,
            "backup_script": str(b / "backup"), "backup_export": str(b / "export"), "recipient": str(b / "recipient.pem"),
            "recovery_paths": [str(b / "data/runtime"), str(self.unit_path)], "allow_initial_web_conversion": True,
            "local_origin": f"http://127.0.0.1:{self.go_port}", "public_origin": f"http://127.0.0.1:{self.http_port}",
            "tools_root": str(self.source / "scripts"), "controller_entry": "/not-used-in-this-in-process-harness", "validator": "/not-used-fixture-catalog"}
        self.ctrl = module.Controller(config)
        nginx = f"""pid {b}/nginx.pid;
error_log /dev/null;
events {{}}
http {{
 access_log off;
 server {{ listen 127.0.0.1:{self.http_port}; root {b}/site;
  location = /healthz {{ proxy_pass http://127.0.0.1:{self.go_port}; }}
  location /app {{ proxy_set_header Host $http_host; proxy_pass http://127.0.0.1:{self.go_port}; }}
  location = /downloads/latest/djhx-memo-linux-amd64.deb {{ include {b}/downloads/latest-deb.conf; }}
  location /downloads/ {{ alias {b}/downloads/; }}
 }}
}}
"""
        atomic_bytes(b / "nginx.conf", nginx.encode(), 0o600)
        module_original_run(["nginx", "-p", b, "-c", b / "nginx.conf"])
        self.fast_health()

    def fast_health(self, state=None):
        for i in range(40):
            try:
                self.ctrl.health(state)
                return
            except DeployError:
                if i == 39:
                    raise
                time.sleep(.1)

    def stage(self):
        b = self.base
        assets = b / "fixture-assets"
        assets.mkdir()
        version = json.loads((self.source / "config/release.json").read_text())["version"]
        with tarfile.open(assets / f"djhx-memo-server-{version}-linux-amd64.tar.gz", "w:gz") as archive:
            archive.add(self.candidate, arcname=f"djhx-memo-server-{version}-linux-amd64/memo-server-linux-amd64")
        web = b / "fixture-web"
        (web / "assets").mkdir(parents=True)
        (web / "index.html").write_text('<script src="/app/assets/test-abcdef.js"></script>', encoding="utf-8")
        (web / "assets/test-abcdef.js").write_text("console.log('sandbox')", encoding="utf-8")
        atomic_json(web / "release.json", {"version": version, "commit": self.commit})
        with tarfile.open(assets / f"djhx-memo-{version}-web.tar.gz", "w:gz") as archive:
            for p in web.rglob("*"):
                archive.add(p, arcname=p.relative_to(web).as_posix(), recursive=False)
        for suffix in ["windows-x64-setup.exe", "windows-x64-setup.exe.sig", "android.apk", "linux-amd64.deb"]:
            (assets / f"djhx-memo-{version}-{suffix}").write_bytes(b"isolated-native-fixture")
        alias = "djhx-memo-linux-amd64.deb"
        shutil.copyfile(assets / f"djhx-memo-{version}-linux-amd64.deb", assets / alias)
        for name in release_asset_names(version) - deployed_asset_names(version) - {alias, "SHA256SUMS"}:
            (assets / name).write_bytes(b"isolated-cli-fixture")
        (assets / "SHA256SUMS").write_text("".join(f"{digest(p)}  {p.name}\n" for p in sorted(assets.iterdir())), encoding="utf-8")
        manifest = build(self.source, assets, self.commit, "12345")
        self.state = self.ctrl.reserve({"op": "reserve", "manifest": manifest, "manifest_sha256": hashlib.sha256(canonical(manifest)).hexdigest(), "expected_phase": "DRAFT_READY"})
        full = self.ctrl.read(self.state["release"])
        tree = b / "bundle"
        (tree / "assets").mkdir(parents=True)
        for name in deployed_asset_names(version):
            shutil.copyfile(assets / name, tree / "assets" / name)
        atomic_json(tree / "manifest.json", manifest)
        # Generate a real mirror manifest and a minimal page satisfying the normal checker.
        module_original_run(["python3", self.source / "scripts/prepare-download-assets.py", "--tag", manifest["tag"], "--assets", assets, "--output", tree / "downloads"])
        site = tree / "site"
        site.mkdir()
        platforms = {p: {"version": version, "asset": f"djhx-memo-{version}-{s}"} for p, s in [("windows", "windows-x64-setup.exe"), ("linux", "linux-amd64.deb"), ("android", "android.apk")]}
        atomic_json(site / "downloads.json", {"version": version, "platforms": platforms})
        html = ''.join(f'<a data-platform="{p}" href="https://memo.djhx.site/downloads/releases/v{version}/{v["asset"]}"></a>' for p, v in platforms.items())
        html += f'<a data-release-link href="https://github.com/Koril33/djhx-memo/releases/tag/v{version}"></a><textarea id="desktop-editor"></textarea><textarea id="phone-editor"></textarea>'
        if tuple(map(int, version.split("."))) >= (0, 3, 7):
            for script, suffix in (("install.sh", "linux-x64.tar.gz"), ("install.ps1", "windows-x64.zip")):
                html += f'<a data-script href="https://memo.djhx.site/{script}"></a>'
                html += f'<a data-package href="https://memo.djhx.site/downloads/releases/v{version}/mxm-{version}-{suffix}"></a>'
        (site / "index.html").write_text(html, encoding="utf-8")
        updates = tree / "updates/stable"
        updates.mkdir(parents=True)
        data = canonical({"payload_base64": base64.b64encode(canonical({"sequence": str(full["sequence"])})).decode(), "sandbox_fixture": True})
        for name in ["current.json", f"catalog-{full['sequence']}.json"]:
            (updates / name).write_bytes(data)
        bundle = b / "bundle.tar.gz"
        with tarfile.open(bundle, "w:gz") as archive:
            for p in tree.rglob("*"):
                archive.add(p, arcname=p.relative_to(tree).as_posix(), recursive=False)
        upload = self.ctrl.uploads / full["release"] / "bundle.tar.gz"
        shutil.copyfile(bundle, upload)
        full.update(bundle_size=bundle.stat().st_size, bundle_sha256=digest(bundle))
        self.ctrl.save(full)
        # Only the ephemeral fixture signature is bypassed in this harness.
        self.ctrl.validate_catalog = lambda state: state.update(catalog_sha256=hashlib.sha256(data).hexdigest())
        with self.ctrl.lock():
            self.ctrl.prepare(full)
            self.ctrl.prepare(full)  # Derived server/web directories must permit retry.
        full["phase"] = "CATALOG_READY"
        self.ctrl.save(full)
        self.state = full
        self.ctrl.wait_health = self.fast_health

    def exercise(self, mode):
        self.stage()
        old_binary = digest(self.base / "server")
        if mode == "backup-failure":
            atomic_bytes(self.base / "backup", b"#!/bin/sh\nexit 24\n", 0o755)
            try:
                self.ctrl.upgrade_service(self.state)
                raise AssertionError("backup failure accepted")
            except DeployError:
                require(digest(self.base / "server") == old_binary, "BACKUP_FAILURE_CHANGED_BINARY")
                self.fast_health()
                require(self.ctrl.active_unit(self.ctrl.c["backup_timer"]), "TIMER_NOT_RESTORED")
            return {"backup_failure_preserved_service": True}
        if mode == "health-failure":
            atomic_bytes(self.ctrl.candidate(self.state), b"#!/bin/sh\nexit 71\n", 0o755)
            try:
                self.ctrl.upgrade_service(self.state)
                raise AssertionError("bad server accepted")
            except DeployError:
                require(digest(self.base / "server") == old_binary and self.state.get("rolled_back"), "ROLLBACK_FAILED")
                self.fast_health()
            return {"same_schema_rollback": True, "database_restore_performed": False}
        if mode == "interrupted":
            pid = os.fork()
            if pid == 0:
                def interrupted(args, **kwargs):
                    value = self.call(args, **kwargs)
                    if args == ["systemctl", "stop", self.ctrl.c["service"]]:
                        os.kill(os.getpid(), signal.SIGKILL)
                    return value
                with patch.object(module, "run", side_effect=interrupted), self.ctrl.lock():
                    self.ctrl.upgrade_service(self.state)
                os._exit(99)
            _, status = os.waitpid(pid, 0)
            require(os.WIFSIGNALED(status) and os.WTERMSIG(status) == signal.SIGKILL, "INTERRUPTION_NOT_INJECTED")
            require(not self.ctrl.active_unit(self.ctrl.c["service"]), "SERVICE_NOT_STOPPED_AT_INJECTION")
            self.state = self.ctrl.read(self.state["release"])
            require(self.state["maintenance"], "MISSING_RECOVERY_MARKER")
        retained = None
        if mode == "pre-install-failure":
            with patch.object(self.ctrl, "install_binary", side_effect=DeployError("INJECTED_INSTALL_IO")):
                try:
                    self.ctrl.upgrade_service(self.state)
                    raise AssertionError("install failure accepted")
                except DeployError:
                    self.fast_health()
            require(not self.state["backup_complete"], "STALE_BACKUP_STILL_VALID")
            first = self.ctrl.root / "recovery" / self.state["release"] / "attempt-000001/paired.cms"
            retained = (first, digest(first))
        with self.ctrl.lock():
            self.ctrl.upgrade_service(self.state)
            if retained:
                require(self.state["backup_generation"] == 2 and digest(retained[0]) == retained[1], "RECOVERY_GENERATION_OVERWRITTEN")
            self.ctrl.upgrade_service(self.state)
            self.ctrl.promote_mirror(self.state)
            require(self.ctrl.live_sequence() == 25, "FEED_CHANGED_BEFORE_SITE")
            self.ctrl.promote_site(self.state)
            require(self.ctrl.live_sequence() == 25, "FEED_CHANGED_BEFORE_COMMIT")
            self.ctrl.commit_feed(self.state)
            self.ctrl.commit_feed(self.state)
            self.ctrl.finish(self.state)
        recovery = self.ctrl.root / "recovery" / self.state["release"] / f"attempt-{self.state['backup_generation']:06d}"
        require((recovery / "paired.cms").stat().st_size > 0 and (recovery / "runtime.cms").stat().st_size > 0, "MISSING_RECOVERY_POINT")
        require(self.ctrl.active_unit(self.ctrl.c["backup_timer"]), "TIMER_NOT_RESTORED")
        return {"go_web_deployed": True, "initial_web_conversion": True, "encrypted_recovery": True,
                "mirror_site_latest_feed_last": True, "interrupted_stop_resumed": mode == "interrupted", "sequence": self.ctrl.live_sequence()}

    def close(self):
        for unit in [self.unit + ".service", self.unit + ".timer", self.backup_unit]:
            subprocess.run(["systemctl", "stop", unit], capture_output=True)
        if (self.base / "nginx.pid").exists():
            subprocess.run(["nginx", "-p", self.base, "-c", self.base / "nginx.conf", "-s", "quit"], capture_output=True)
        for p in [self.unit_path, self.timer_path, Path("/etc/systemd/system") / self.backup_unit]:
            p.unlink(missing_ok=True)
        subprocess.run(["systemctl", "daemon-reload"], capture_output=True)
        require(self.base.parent == Path("/var/lib") and self.base.name.startswith("djhx-deploy-sandbox-") and not self.base.is_symlink(), "UNSAFE_SANDBOX_CLEANUP")
        if self.base.exists():
            shutil.rmtree(self.base)


module_original_run = module.run
if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--commit", required=True)
    args = parser.parse_args()
    require(os.geteuid() == 0 and re.fullmatch(r"[a-f0-9]{40}", args.commit), "ROOT_AND_FIXED_SOURCE_REQUIRED")
    stamp = datetime.now(timezone.utc).strftime("%Y%m%d%H%M%S")
    result = {"signature_fixture_bypass": True, "production_paths_written": False, "cases": {}}
    for mode in ["success", "backup-failure", "health-failure", "interrupted", "pre-install-failure"]:
        sandbox = Sandbox(Path("/var/lib") / ("djhx-deploy-sandbox-" + stamp + "-" + mode), args.candidate, args.source, args.commit)
        require(not sandbox.base.exists(), "SANDBOX_ALREADY_EXISTS")
        try:
            sandbox.setup()
            with patch.object(module, "run", side_effect=sandbox.call):
                result["cases"][mode] = sandbox.exercise(mode)
            print(json.dumps({"case": mode, "result": result["cases"][mode]}), flush=True)
        finally:
            sandbox.close()
    print(json.dumps(result), flush=True)
