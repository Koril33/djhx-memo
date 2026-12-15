"""Real v0.3.7 CLI -> candidate -> v0.3.7 -> candidate, in disposable Linux roots."""
import argparse
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time
import urllib.request

from image_workflow import png


def exercise(old, new, published, server, folder):
    env = dict(os.environ, MXM_DEBUG_HTTP="1")
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "CREDENTIALS_DIRECTORY", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(name, None)
    unlock, password, passphrase = (secrets.token_urlsafe(28) for _ in range(3))

    def run(binary, *args, data="", remote=False, root="test"):
        with tempfile.TemporaryFile() as source:
            extra = []
            if remote:
                source.write((unlock + "\n").encode())
                source.seek(0)
                extra = ["--credential-store", "encrypted", "--unlock-fd", str(source.fileno())]
            proc = subprocess.run([binary, "--root", folder / root, "--json", *extra, *args],
                                  env=env, pass_fds=(source.fileno(),), input=data.encode(),
                                  capture_output=True, timeout=120)
            assert all(secret.encode() not in proc.stdout + proc.stderr for secret in (unlock, password, passphrase))
            response = json.loads(proc.stdout)
            assert proc.returncode == 0, (binary.name, args[0], response.get("error"))
            return response

    note = run(published, "new", data="compatibility")["note_id"]
    picture = folder / "sample.png"
    picture.write_bytes(png(49, 36))
    digest = run(published, "image", "add", note, picture)["image"]["digest"]
    backup = folder / "old.age"
    summary = run(published, "backup", "create", "--output", backup, "--encrypt",
                  "--passphrase-stdin", data="\ufeff" + passphrase)
    check = run(new, "backup", "verify", backup, "--passphrase-stdin", "--keep-stdin-bom",
                data="\ufeff" + passphrase)
    assert summary["backup_id"] == check["backup_id"]
    assert digest in run(new, "show", note)["content"]
    run(new, "append", note, data=" candidate")
    run(published, "append", note, data=" rollback")
    assert run(new, "show", note)["content"].endswith(" candidate rollback")
    print("PASS official old engine: archived passphrase with leading U+FEFF, image and note round trip", flush=True)

    db = ["--db", folder / "db", "--epoch-file", folder / "epoch"]
    invite = subprocess.check_output([server, "invite-create", *db]).decode().split("invite_code=")[1].splitlines()[0]
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        address = "127.0.0.1:" + str(sock.getsockname()[1])
    host = "http://" + address
    proc = subprocess.Popen([server, "serve", "--dev-http", "--listen", address, *db],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(80):
            try:
                with urllib.request.urlopen(host + "/healthz", timeout=1):
                    break
            except OSError:
                time.sleep(.1)
        # Only debug builds can use an isolated plain HTTP fixture.
        enrollment = run(old, "register", "legacy_cli", "--server", host, "--secrets-stdin",
                         remote=True, data=password + "\n" + invite + "\n")
        profile = enrollment["profile"]
        run(old, "sync", remote=True)
        pending = run(old, "new", data="before migration")
        assert run(new, "status")["sync"]["pending"] == 1
        assert run(new, "search", "migration", "--all-spaces")["hits"][0]["profile_id"] == profile["id"]
        run(new, "sync", "--note", pending["note_id"], "--generation", pending["generation"], remote=True)
        assert run(new, "status")["sync"]["state"] == "synced"
        run(old, "space", "use", "local")
        run(old, "space", "use", profile["id"])
        assert run(new, "space", "current")["device_id"] == profile["device_id"]
        assert run(new, "status")["sync"]["state"] == "unknown"
        run(new, "sync", remote=True)
        run(new, "logout", remote=True)
        assert run(old, "space", "current")["kind"] == "local"
        assert not run(new, "search", "migration", "--all-spaces")["hits"]
        print("PASS old source: encrypted device, pending write, v1 writeback, fresh status and logout", flush=True)
    finally:
        proc.terminate()
        proc.wait(timeout=15)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for arg in ("old", "new", "published", "server"):
        parser.add_argument(arg, type=Path)
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="mxm-compat-") as tmp:
        exercise(*(path.resolve() for path in vars(options).values()), Path(tmp))
