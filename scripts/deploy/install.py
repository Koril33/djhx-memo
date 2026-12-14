#!/usr/bin/env python3
"""One-time root installer from a reviewed source directory; no application switch."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import pwd
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from deploy.common import atomic_bytes, atomic_json, require, loads


def install(source, validator, public_key):
    require(os.geteuid() == 0, "ROOT_REQUIRED")
    source = Path(source)
    root = Path("/usr/local/lib/djhx-memo-deploy")
    root.mkdir(parents=True, exist_ok=True, mode=0o755)
    (root / "deploy").mkdir(exist_ok=True, mode=0o755)
    hashes = {}
    def put(src, dst, mode):
        data = Path(src).read_bytes()
        atomic_bytes(dst, data, mode)
        os.chown(dst, 0, 0)
        hashes[str(dst)] = hashlib.sha256(data).hexdigest()
    for name in ["__init__.py", "common.py", "http.py", "migration.py", "controller.py", "ssh_entry.py"]:
        put(source / "scripts/deploy" / name, root / "deploy" / name, 0o644)
    (root / "tools").mkdir(exist_ok=True, mode=0o755)
    for name in ["prepare-download-assets.py", "publish-download-assets.py", "check-deploy-site.py"]:
        put(source / "scripts" / name, root / "tools" / name, 0o644)
    put(validator, root / "validate-update-catalog", 0o755)
    for src, dst in [("controller-entry", "djhx-memo-deploy-controller"), ("ssh-entry", "djhx-memo-deploy-ssh"), ("backup-guard", "djhx-memo-deploy-backup-guard")]:
        put(source / "scripts/deploy" / src, Path("/usr/local/libexec") / dst, 0o755)
    config_dir = Path("/etc/djhx-memo-deploy")
    config_dir.mkdir(exist_ok=True, mode=0o700)
    config = config_dir / "production.json"
    if not config.exists():
        candidate = loads((source / "scripts/deploy/production.example.json").read_bytes())
        candidate["recovery_paths"] = [p for p in candidate["recovery_paths"] if Path(p).exists()]
        atomic_json(config, candidate)
    for name in ["/var/lib/djhx-memo-deploy", "/var/tmp/djhx-memo-deploy"]:
        Path(name).mkdir(exist_ok=True, mode=0o700 if "lib/" in name else 0o711)
    Path("/var/tmp/djhx-memo-deploy").chmod(0o711)
    lock = Path("/var/www/.djhx-memo-deploy.lock")
    require(not lock.is_symlink(), "UNSAFE_DEPLOY_LOCK")
    if not lock.exists():
        fd = os.open(lock, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        os.close(fd)
    upload_lock = Path("/var/tmp/djhx-memo-deploy/.upload.lock")
    if not upload_lock.exists():
        atomic_bytes(upload_lock, b"", 0o600)
        user = pwd.getpwnam("koril")
        os.chown(upload_lock, user.pw_uid, user.pw_gid)
    sudo = Path("/etc/sudoers.d/djhx-memo-deploy")
    rule = b'koril ALL=(root) NOPASSWD: /usr/local/libexec/djhx-memo-deploy-controller ""\n'
    pending = config_dir / "sudoers-candidate"
    atomic_bytes(pending, rule, 0o440)
    subprocess.run(["visudo", "-cf", pending], check=True, stdout=subprocess.DEVNULL)
    put(pending, sudo, 0o440)
    subprocess.run(["visudo", "-c"], check=True, stdout=subprocess.DEVNULL)
    key = public_key.strip()
    require(key.startswith("ssh-ed25519 ") and "\n" not in key, "INVALID_PUBLIC_KEY")
    user = pwd.getpwnam("koril")
    auth = Path(user.pw_dir) / ".ssh/authorized_keys"
    existing = auth.read_bytes()
    line = 'restrict,command="/usr/local/libexec/djhx-memo-deploy-ssh" ' + key
    if key.split()[1].encode() not in existing:
        atomic_bytes(auth, existing.rstrip(b"\n") + b"\n" + line.encode() + b"\n", 0o600)
        os.chown(auth, user.pw_uid, user.pw_gid)
    dropin = Path("/etc/systemd/system/djhx-memo-paired-backup.service.d")
    dropin.mkdir(exist_ok=True, mode=0o755)
    atomic_bytes(dropin / "deploy-coordination.conf", b"[Service]\nExecCondition=+/usr/local/libexec/djhx-memo-deploy-backup-guard\n", 0o644)
    subprocess.run(["systemctl", "daemon-reload"], check=True)
    atomic_json(config_dir / "installed-hashes.json", hashes)
    print(json.dumps({"installed_files": len(hashes), "application_switched": False, "sudoers_valid": True}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--validator", type=Path, required=True)
    parser.add_argument("--public-key-file", type=Path, required=True)
    args = parser.parse_args()
    install(args.source, args.validator, args.public_key_file.read_text())
