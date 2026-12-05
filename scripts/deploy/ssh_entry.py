"""Forced-command transport. Install root-owned; never a general SSH shell."""
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile

from deploy.common import DeployError, MAX_BUNDLE, loads, require, sync_dir, valid_id


def main(upload_root, controller):
    try:
        args = shlex.split(os.environ.get("SSH_ORIGINAL_COMMAND", ""))
        require(args, "COMMAND_REQUIRED")
        if args[0] == "status":
            require(len(args) in {1, 2}, "INVALID_COMMAND")
            request = {"op": "status"}
            if len(args) == 2:
                request["release"] = valid_id(args[1])
            data = json.dumps(request).encode()
        elif args == ["request"]:
            data = sys.stdin.buffer.read(65537)
            loads(data)
        elif args[0] == "upload":
            require(len(args) == 4, "INVALID_COMMAND")
            release = valid_id(args[1])
            require(re.fullmatch(r"[1-9][0-9]{0,10}", args[2]), "INVALID_UPLOAD_SIZE")
            size = int(args[2])
            require(size <= MAX_BUNDLE and re.fullmatch(r"[a-f0-9]{64}", args[3]), "INVALID_UPLOAD")
            parent = Path(upload_root) / release
            require(parent.is_dir() and not parent.is_symlink() and parent.stat().st_uid == os.getuid(), "NO_RESERVATION")
            import fcntl
            lock_fd = os.open(Path(upload_root) / ".upload.lock", os.O_RDWR | os.O_NOFOLLOW)
            try:
                fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                os.close(lock_fd)
                raise DeployError("UPLOAD_BUSY") from None
            require(shutil.disk_usage(parent).free > size + 1024 * 1024 * 1024, "INSUFFICIENT_UPLOAD_SPACE")
            # root opens every upload component O_NOFOLLOW and pins copied bytes.
            fd, name = tempfile.mkstemp(prefix=".upload-", dir=parent)
            try:
                h, remaining = hashlib.sha256(), size
                with os.fdopen(fd, "wb") as out:
                    while remaining:
                        chunk = sys.stdin.buffer.read(min(1024 * 1024, remaining))
                        require(chunk, "UPLOAD_TRUNCATED")
                        h.update(chunk)
                        out.write(chunk)
                        remaining -= len(chunk)
                    require(sys.stdin.buffer.read(1) == b"", "UPLOAD_TOO_LARGE")
                    require(h.hexdigest() == args[3], "UPLOAD_DIGEST_MISMATCH")
                    out.flush()
                    os.fsync(out.fileno())
                os.replace(name, parent / "bundle.tar.gz")
                sync_dir(parent)
            finally:
                if os.path.exists(name):
                    os.unlink(name)
                os.close(lock_fd)
            print('{"uploaded":true}')
            return
        else:
            raise DeployError("COMMAND_FORBIDDEN")
        result = subprocess.run(["sudo", "-n", "--", controller], input=data, capture_output=True, timeout=30)
        if result.stdout:
            reply = loads(result.stdout, 65536)
            print(json.dumps(reply, separators=(",", ":")))
        else:
            print('{"error":"CONTROLLER_UNAVAILABLE"}')
        raise SystemExit(result.returncode)
    except (DeployError, ValueError, OSError, subprocess.TimeoutExpired) as exc:
        print(json.dumps({"error": exc.code if isinstance(exc, DeployError) else "TRANSPORT_FAILED"}))
        raise SystemExit(1) from None
