"""Linux rehearsal with real binaries, throwaway accounts, encrypted paired backup and restore.

No production directories, credentials, externally reachable sockets or existing databases.
"""
import argparse
import base64
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import sqlite3
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[2]
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
IMAGE = sha256(PNG).hexdigest()
IMAGE_PATH = "/v1/attachments/sha256/" + IMAGE
HTTP = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def run(*args, **opts):
    p = subprocess.run(args, capture_output=True, timeout=90, **opts)
    if p.returncode:
        raise RuntimeError(f"{Path(args[0]).name} {Path(args[1]).name} failed ({p.returncode})")
    return p.stdout


def request(origin, path, method="GET", data=None, token=None, epoch=None, expected=200):
    headers = {"X-Memo-Protocol": "2"}
    if token:
        headers["Authorization"] = "Bearer " + token
    if epoch:
        headers["X-Memo-Epoch"] = epoch
    if isinstance(data, bytes):
        headers["Content-Type"] = "image/png"
    elif data is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(data).encode()
    try:
        with HTTP.open(urllib.request.Request(origin + path, data, headers, method=method), timeout=5) as res:
            code, body = res.status, res.read()
    except urllib.error.HTTPError as error:
        code, body = error.code, error.read()
    if code != expected:
        raise RuntimeError(f"{method} /{path.split('/')[1]} returned {code}, expected {expected}")
    return body


@contextmanager
def serve(binary, db, epoch, images):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        addr = "127.0.0.1:" + str(sock.getsockname()[1])
    origin = "http://" + addr
    process = subprocess.Popen([binary, "serve", "--dev-http", "--db", db, "--epoch-file", epoch,
                                "--attachments-dir", images, "--attachments-users", "all", "--attachments-uploads",
                                "--share-origin", "https://share.example.test", "--listen", addr],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(150):
            if process.poll() is not None:
                raise RuntimeError("isolated process exited before readiness")
            try:
                request(origin, "/healthz")
                break
            except OSError:
                time.sleep(.05)
        else:
            raise RuntimeError("isolated startup timed out")
        yield origin
    finally:
        if process.poll() is None:
            process.send_signal(signal.SIGTERM)
            if process.wait(timeout=10):
                raise RuntimeError("unclean test shutdown")


def fingerprint(path, version):
    with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True) as db:
        assert db.execute("PRAGMA user_version").fetchone() == (version,)
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        assert not db.execute("PRAGMA foreign_key_check").fetchall()
        rows = db.execute("SELECT version,checksum FROM schema_migrations ORDER BY version").fetchall()
        assert rows == [(i, sha256(p.read_bytes()).hexdigest())
                        for i, p in enumerate(sorted((ROOT / "server/migrations").glob("*.sql"))[:version], 1)]
        fields = ["users", "invitations", "notes", "changes", "processed_ops", "note_share_states",
                  "issued_share_tokens", "user_sync_state"]
        state = [db.execute(f"SELECT * FROM {table} ORDER BY rowid").fetchall() for table in fields]
        state.append(db.execute("SELECT id,user_id,token_hash,revoked_at FROM devices ORDER BY id").fetchall())
        assert len(state[0]) == 1 and len(state[1]) == 2 and len(state[2]) == 1 and len(state[-1]) == 1
        return sha256(repr(state).encode()).digest()


def exercise(previous, candidate, base):
    data = base / "data"
    db, epoch_file, images = data / "db/memo.db", data / "runtime/epoch", data / "attachments"
    export = base / "export"
    for d in [db.parent, epoch_file.parent, images, data / "backups", export]:
        d.mkdir(mode=0o700, parents=True)
    export.chmod(0o2750)
    def invitation():
        output = run(previous, "invite-create", "--db", db, "--epoch-file", epoch_file)
        return dict(line.split("=", 1) for line in output.decode().splitlines())["invite_code"]
    first, unused = invitation(), invitation()
    device = str(uuid.uuid4())
    def register(url, username, invite, key):
        return json.loads(request(url, "/v1/auth/register", "POST",
            dict(username=username, password=secrets.token_hex(20), device_id=key,
                 device_name="Rehearsal", invite_code=invite), expected=201))
    with serve(previous, db, epoch_file, images) as url:
        session = register(url, "schema_lab", first, device)
        epoch, token = session["epoch"], session["token"]
        request(url, IMAGE_PATH, "PUT", PNG, token, epoch, 201)
        note = str(uuid.uuid4())
        content = "# 管理中心迁移\n![保留](djhx:attachment/sha256/" + IMAGE + ")"
        op = dict(op_id=str(uuid.uuid4()), note_id=note, base_rev="0", content=content, deleted=False)
        payload = dict(epoch=epoch, ops=[op])
        reply = request(url, "/v1/sync/push", "POST", payload, token)
        assert json.loads(reply)["results"][0]["status"] == "accepted"
        share = json.loads(request(url, "/v1/notes/" + note + "/share", "POST",
            dict(action="create", request_id=str(uuid.uuid4()), expected_version="0", expected_note_rev="1"), token, epoch))
        public_path = urllib.parse.urlsplit(share["share"]["url"]).path
        request(url, public_path)
    original = fingerprint(db, 8)
    print("PASS old schema 8, registration, device, used and unused invitations, PNG, note, share")
    cert, key = base / "recipient.pem", base / "key.pem"
    run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "3", "-subj", "/CN=isolated",
        "-keyout", key, "-out", cert)
    run("bash", ROOT / "server/deploy/backup-paired-cloud.sh",
        env=dict(os.environ, DJHX_PAIRED_SERVER_BIN=str(previous), DJHX_PAIRED_ROOT=str(data),
                 DJHX_PAIRED_EXPORT=str(export), DJHX_PAIRED_RECIPIENT=str(cert), DJHX_ATTACHMENT_AUTO_GC="0"))
    [cms] = export.glob("memo-paired-daily-*.cms")
    print("PASS encrypted paired snapshot verified before migration")

    def verify(url, current):
        assert request(url, IMAGE_PATH, token=token, epoch=current) == PNG
        assert device.encode() in request(url, "/v1/devices", token=token)
        pull = json.loads(request(url, f"/v1/sync/pull?epoch={current}&cursor=0", token=token))
        assert content in json.dumps(pull, ensure_ascii=False).replace("\\n", "\n")
        request(url, public_path, expected=200 if current == epoch else 404)
        request(url, "/v1/sync/push", "POST", payload, token, expected=200 if current == epoch else 409)
        other = register(url, "another_user", unused, str(uuid.uuid4()))
        request(url, IMAGE_PATH, token=other["token"], epoch=current, expected=404)

    with serve(candidate, db, epoch_file, images) as url:
        assert fingerprint(db, 10) == original
        assert epoch_file.read_text().strip() == epoch
        verify(url, epoch)
        print("PASS 8 -> 10, unchanged business rows, original device, epoch, share, attachment and replay")
    # Simulate rejecting an upgraded instance after the new service has accepted writes.
    # Keep it intact, and prove a rollback would need write reconciliation.
    upgraded = sha256(db.read_bytes()).digest()
    new = base / "restored"
    raw = run("openssl", "cms", "-decrypt", "-inform", "DER", "-in", cms, "-recip", cert, "-inkey", key)
    run("tar", "-xf", "-", "-C", base, input=raw)
    archive = base / "paired"
    run(previous, "attachments-verify", "--archive", archive)
    run(previous, "attachments-restore", "--archive", archive, "--output", new)
    assert (new / "restore.ready").is_file()
    assert fingerprint(new / "memo.sqlite", 8) == original
    rotated = (new / "runtime/epoch").read_text().strip()
    assert rotated != epoch
    with serve(previous, new / "memo.sqlite", new / "runtime/epoch", new / "blobs") as url:
        verify(url, rotated)
    assert sha256(db.read_bytes()).digest() == upgraded
    print("PASS independent restore, old server opens restored DB + PNG, new epoch, stale push and share rejected")
    print("PASS upgraded database retained separately including post-migration writes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        parser.error("use an ordinary user and enabled Python assertions")
    old, new = args.previous.resolve(), args.candidate.resolve()
    assert run(old, "version").startswith(b"djhx-memo-server 0.3.6 ")
    assert run(new, "version").startswith(b"djhx-memo-server 0.3.7 ")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="schema-rehearsal-") as temp:
        exercise(old, new, Path(temp))
