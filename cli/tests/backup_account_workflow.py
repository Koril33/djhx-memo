"""A9: real CLI processes, offline restore and audited requests to a local Go server (Linux)."""
import argparse
import contextlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import socket
import sqlite3
import subprocess
import tempfile
import threading
import time
import uuid
import zipfile


def exercise(exe, server, tmp):
    db_file = tmp / "server.db"
    db_args = ["--db", db_file, "--epoch-file", tmp / "epoch"]
    invite = subprocess.check_output([server, "invite-create", *db_args]).decode().split("invite_code=")[1].splitlines()[0]
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    calls, pushes, purges, tokens = [], [], [], []
    class Gateway(BaseHTTPRequestHandler):
        offline = False
        hold_push = False
        epoch_override = None
        head_override = None

        def forward(self):
            route = self.path.split("?", 1)[0]
            calls.append(route)
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            if route.endswith("/push"):
                pushes.extend((row["op_id"], row["note_id"]) for row in json.loads(body)["ops"])
            if route.endswith("/purge"):
                purges.append(route)
            if self.offline or (self.hold_push and route.endswith("/push")):
                self.close_connection = True
                return
            headers = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection")}
            with contextlib.closing(http.client.HTTPConnection("127.0.0.1", port, timeout=15)) as conn:
                conn.request(self.command, self.path, body, headers)
                response = conn.getresponse()
                data = response.read()
                if route.endswith("/sync/status") and response.status == 200:
                    status = json.loads(data)
                    if self.epoch_override:
                        status["epoch"] = self.epoch_override
                    if self.head_override is not None:
                        status["head_seq"] = self.head_override
                    data = json.dumps(status).encode()
                if "/auth/" in route and response.status in (200, 201):
                    if token := json.loads(data).get("token"):
                        tokens.append(token)
                self.send_response(response.status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        do_GET = do_POST = do_DELETE = forward

        def log_message(self, *_):
            pass

    key, password = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
    def cli(*args, device="old", body="", rc=0):
        with tempfile.TemporaryFile() as fd:
            fd.write(key.encode() + b"\n")
            fd.seek(0)
            proc = subprocess.run([exe, "--root", tmp / device, "--json", "--unlock-fd", str(fd.fileno()), *args],
                                  pass_fds=(fd.fileno(),), input=body.encode(), capture_output=True, timeout=110,
                                  env=dict(os.environ, MXM_DEBUG_HTTP="1"))
        assert all(secret.encode() not in proc.stdout + proc.stderr for secret in (password, key, invite, *tokens))
        row = json.loads(proc.stdout)
        assert proc.returncode == rc, (args[0], proc.returncode, row.get("error"))
        return row

    def remote_notes():
        with contextlib.closing(sqlite3.connect(db_file.as_uri() + "?mode=ro", uri=True)) as db:
            return {r[0]: r[1:] for r in db.execute("SELECT id,content,deleted,rev FROM notes")}

    def start_server():
        return subprocess.Popen([server, "serve", "--dev-http", "--listen", f"127.0.0.1:{port}", *db_args],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    proc = start_server()
    with ThreadingHTTPServer(("127.0.0.1", 0), Gateway) as gateway:
        threading.Thread(target=gateway.serve_forever, daemon=True).start()
        try:
            for _ in range(100):
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=1):
                        break
                except OSError:
                    time.sleep(.05)
            address = ["--server", f"http://127.0.0.1:{gateway.server_port}", "--secrets-stdin"]
            enrolled = cli("register", "restore_user", *address, body=password+"\n"+invite+"\n")
            cli("sync")
            chosen = cli("new", "--sync", body="remote base")["note_id"]
            to_purge = cli("new", "--sync", body="preserve remote trash")["note_id"]
            cli("delete", to_purge, "--sync")
            trash = cli("new", "--sync", body="optional trash")["note_id"]
            cli("delete", trash, "--sync")
            Gateway.hold_push = True
            assert cli("edit", chosen, "--sync", body="selected offline edit", rc=1)["local"] == "saved"
            frozen, old_note = pushes[-1]
            assert old_note == chosen
            unselected = cli("new", body="never upload")["note_id"]
            queued = cli("purge", to_purge, "--yes")["results"][0]
            assert queued["op_id"] and queued["sync"] == "pending"
            original = remote_notes()
            Gateway.offline = True
            calls.clear()
            archive = tmp / "data.zip"
            cli("backup", "create", "--output", archive)
            with zipfile.ZipFile(archive) as z:
                database = next(n for n in z.namelist() if n.endswith("/notes.sqlite") and enrolled["profile"]["id"] in n)
                snapshot = tmp / "check.sqlite"
                snapshot.write_bytes(z.read(database))
                with contextlib.closing(sqlite3.connect(snapshot.as_uri()+"?immutable=1", uri=True)) as db:
                    assert db.execute("SELECT count(*) FROM outbox WHERE op_id=?", [frozen]).fetchone()[0] == 1
                    assert db.execute("SELECT count(*) FROM purge_requests WHERE op_id=?", [queued["op_id"]]).fetchone()[0] == 1
                for n in z.namelist():
                    data = z.read(n)
                    assert all(secret.encode() not in data for secret in (key, password, invite, *tokens))
            target = tmp / "new datasets"
            target.mkdir()
            opts = ["backup", "restore", archive, "--target", target]
            preflight = cli(*opts, device="fresh")
            cli(*opts, "--confirm", preflight["confirmation"], device="fresh")
            restored = cli("space", "list", device="fresh")
            recovery, = [p["id"] for p in restored if p["kind"] == "recovery" and p["read_only"]]
            assert all(p["kind"] != "account" for p in restored)
            def fresh(*args, **kwargs):
                return cli(*args, device="fresh", **kwargs)
            assert fresh("--space", recovery, "show", chosen)["content"] == "selected offline edit"
            fresh("--space", recovery, "edit", chosen, body="do not change", rc=1)
            assert not calls and remote_notes() == original
            print("PASS offline restore: archived outbox and purge present, no network requests, read-only notes", flush=True)
            Gateway.offline = Gateway.hold_push = False
            auth = fresh("login", "restore_user", *address, body=password)
            assert auth["profile"]["device_id"] != enrolled["profile"]["device_id"]
            pushes.clear()
            purges.clear()
            fresh("sync")
            assert not pushes and not purges and remote_notes() == original
            select = ["copy", "--from", recovery]
            Gateway.head_override = "0"
            assert fresh(*select, chosen, rc=1)["error"]["code"] == "RECOVERY_SYNC_REQUIRED"
            Gateway.head_override = None
            Gateway.epoch_override = str(uuid.uuid4())
            assert fresh(*select, chosen, rc=1)["error"]["code"] == "RECOVERY_SYNC_REQUIRED"
            Gateway.epoch_override = None
            fresh(*select, "--from-trash", to_purge, rc=1)
            assert not pushes and not purges
            receipt = fresh(*select, chosen, "--sync")["results"][0]
            new_id = receipt["note_id"]
            assert receipt["sync"] == "synced" and new_id != chosen
            fresh(*select, chosen, "--sync")
            assert pushes == [(receipt["op_id"], new_id)] and frozen != receipt["op_id"] and not purges
            notes = remote_notes()
            assert notes.pop(new_id)[:2] == ("selected offline edit", 0) and notes == original
            assert unselected not in notes
            print("PASS fresh login, explicit selection: one new ID, one push, zero purge, original rows and revisions identical", flush=True)
            selected_trash = fresh(*select, "--from-trash", trash, "--sync")["results"][0]
            assert remote_notes()[selected_trash["note_id"]][:2] == ("optional trash", 0)
            assert remote_notes()[trash] == original[trash]
            print("PASS explicit ordinary-trash copy receives a new active note ID", flush=True)
            proc.terminate()
            proc.wait(timeout=15)
            subprocess.run([server, "epoch-rotate", *db_args], check=True, stdout=subprocess.DEVNULL)
            proc = start_server()
            other_root = "after-epoch-change"
            plan = cli(*opts, device=other_root)
            cli(*opts, "--confirm", plan["confirmation"], device=other_root)
            recovery, = [p["id"] for p in cli("space", "list", device=other_root) if p["kind"] == "recovery"]
            cli("login", "restore_user", *address, body=password, device=other_root)
            cli("sync", device=other_root)
            copy = ["copy", "--from", recovery, chosen, "--sync"]
            pushes.clear()
            report = cli(*copy, device=other_root, rc=1)
            assert report["error"]["code"] == "RECOVERY_EPOCH_CHANGED" and report["archive_epoch"] != report["current_epoch"]
            cli(*copy, "--accept-epoch-change", report["archive_epoch"], device=other_root, rc=1)
            assert not pushes
            permitted = cli(*copy, "--accept-epoch-change", report["current_epoch"], device=other_root)
            assert pushes == [(permitted["results"][0]["op_id"], permitted["results"][0]["note_id"])]
            assert not purges and permitted["results"][0]["note_id"] != chosen
            print("PASS rotated server epoch: old confirmation refused, explicit current epoch accepted", flush=True)
        finally:
            proc.terminate()
            proc.wait(timeout=15)
            gateway.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("mxm", type=Path)
    parser.add_argument("server", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="mxm recovery ") as folder:
        exercise(args.mxm.resolve(), args.server.resolve(), Path(folder))
