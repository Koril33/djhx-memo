"""SSH client shared by the owner CLI and GitHub coordinator."""
import json
import os
from pathlib import Path
import subprocess
import time

from deploy.common import DeployError, canonical, digest, loads, require


class Remote:
    def __init__(self, config):
        self.config = config

    def command(self, command, data=None):
        c = self.config
        args = ["ssh", "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
                "-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=3"]
        key = os.environ.get("DJHX_DEPLOY_KEY_FILE")
        if key:
            args += ["-i", key, "-o", "IdentitiesOnly=yes"]
        known = os.environ.get("DJHX_DEPLOY_KNOWN_HOSTS_FILE")
        if known:
            args += ["-o", "UserKnownHostsFile=" + known]
        args += ["-p", str(c["ssh_port"]), c["ssh_user"] + "@" + c["ssh_host"], command]
        try:
            result = subprocess.run(args, input=data if isinstance(data, bytes) else None,
                                    stdin=data if hasattr(data, "read") else None,
                                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=1800)
            reply = loads(result.stdout)
        except (OSError, ValueError, subprocess.TimeoutExpired, DeployError) as exc:
            raise DeployError("SSH_STATE_UNKNOWN_QUERY_STATUS") from exc
        if result.returncode or (reply.get("error") and "phase" not in reply):
            raise DeployError(reply.get("error") or "SSH_FAILED")
        return reply

    def status(self, release=None):
        return self.command("status" + (" " + release if release else ""))

    def reserve(self, manifest, renew=False):
        import hashlib
        return self.command("request", canonical({"op": "reserve", "manifest": manifest,
                            "manifest_sha256": hashlib.sha256(canonical(manifest)).hexdigest(), "expected_phase": "DRAFT_READY", "renew_unfrozen": renew}))

    def step(self, op, state, **extra):
        request = {"op": op, "release": state["release"], "manifest_sha256": state["manifest_sha256"],
                   "source_run": state["source_run"], "expected_phase": state["phase"], **extra}
        return self.command("request", canonical(request))

    def upload(self, release, path):
        with Path(path).open("rb") as stream:
            return self.command(f"upload {release} {Path(path).stat().st_size} {digest(path)}", stream)

    def wait(self, release, timeout=2400):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            state = self.status(release)
            if not state.get("busy"):
                require(not state.get("error"), state.get("error"))
                return state
            time.sleep(5)
        raise DeployError("DEPLOYMENT_STILL_RUNNING_QUERY_STATUS")
