"""Cross-process bootstrap over fake loopback HTTP. Only debug CLI binaries accept this fixture."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import threading
import uuid


def exercise(exe, old, folder):
    env = dict(os.environ, MXM_DEBUG_HTTP="1")
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "CREDENTIALS_DIRECTORY", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(key, None)
    password, unlock, token = [secrets.token_urlsafe(32) for _ in range(3)]
    epoch, account, snapshot = [str(uuid.uuid4()) for _ in range(3)]
    next_epoch = str(uuid.uuid4())
    ids = sorted(str(uuid.uuid4()) for _ in range(2))
    manifest = dict(snapshot_id=snapshot, epoch=epoch, snapshot_cursor="301", total_rows=2, total_pages=2)
    stamp = "2026-01-01T00:00:00Z"
    events, requests = [], []

    class Service(BaseHTTPRequestHandler):
        failure = None

        def log_message(self, *_):
            pass

        def answer(self, value, status=200):
            body = json.dumps(value).encode()
            self.send_response(status)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            events.append(self.path)
            if self.path == "/v1/auth/login" and data["password"] == password:
                self.answer(dict(protocol_version=2, user_id=account, epoch=epoch,
                                 device_id=data["device_id"], token=token))
            elif self.path == "/v1/auth/logout":
                self.send_response(204)
                self.end_headers()
            elif self.path == "/v1/sync/bootstrap":
                requests.append(data["request_id"])
                self.answer(manifest)
            else:
                self.send_error(400)

        def do_GET(self):
            route = self.path.split("?", 1)[0]
            events.append(route)
            if self.headers.get("Authorization") != "Bearer " + token:
                self.send_error(401)
            elif route == "/v1/sync/status" and Service.failure == "expired":
                self.answer({"error": {"code": "AUTH_REQUIRED", "retryable": False}}, 401)
            elif route == "/v1/sync/status":
                self.answer(dict(protocol_version=2, head_seq="301",
                                 epoch=next_epoch if Service.failure == "epoch" else epoch,
                                 capabilities=["bootstrap_snapshot_v1"]))
            elif route == "/v1/sync/pull" and "cursor=301" in self.path:
                self.answer(dict(epoch=epoch, changes=[], next_cursor="301", until="301", has_more=False))
            elif route.startswith(f"/v1/sync/bootstrap/{snapshot}/pages/"):
                page = int(route.rsplit("/", 1)[1])
                if page == 1 and Service.failure == "connection":
                    self.close_connection = True
                    return
                note = dict(id=ids[page], seq=str(300 + page), rev="1", deleted=False, purged=False,
                            conflict=None, content=f"marker {page}", created_at=stamp, updated_at=stamp)
                if page == 1 and Service.failure in ("page", "paused"):
                    page = 0  # corrupt the response after the first page has been staged
                self.answer(dict(**manifest, notes=[note], page=page))
            else:
                self.send_error(400)

    with ThreadingHTTPServer(("127.0.0.1", 0), Service) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        login = ["login", "fixture", "--server", f"http://127.0.0.1:{server.server_port}", "--secrets-stdin"]

        def run(*args, binary=exe, rc=0, human=False):
            with tempfile.TemporaryFile() as fd:
                argv = [binary, "--root", root]
                passed = ()
                if os.name != "nt":
                    fd.write((unlock + "\n").encode())
                    fd.seek(0)
                    argv.extend(["--unlock-fd", str(fd.fileno())])
                    passed = (fd.fileno(),)
                if not human:
                    argv.append("--json")
                body = (password + "\n").encode() if args[0] == "login" else b""
                p = subprocess.run([*argv, *args], env=env, input=body, capture_output=True,
                                   pass_fds=passed, timeout=90)
            assert all(secret.encode() not in p.stdout + p.stderr for secret in (password, unlock, token))
            assert p.returncode == rc, (args[0], p.returncode, rc)
            return p.stderr if human else json.loads(p.stdout)

        cases = ["page", "connection", "skip", "normal", "paused", "expired", "epoch"]
        if old:
            cases.append("upgrade")
        for case in cases:
            root = folder / case
            Service.failure = case
            events.clear()
            requests.clear()
            retired = False
            try:
                if case == "upgrade":
                    receipt = run(*login, binary=old)
                    assert "initial_sync" not in receipt
                elif case == "skip":
                    receipt = run(*login, "--skip-initial-sync")
                    assert receipt["ok"] and receipt["initial_sync"] is None
                elif case == "normal":
                    receipt = run(*login)
                    assert receipt["ok"] and receipt["initial_sync"]["state"] == "synced"
                else:
                    receipt = run(*login, rc=1)
                    first = receipt["initial_sync"]
                    assert receipt["authenticated"] and not receipt["ok"] and not first["ok"]
                    if case in ("expired", "epoch"):
                        assert events == ["/v1/auth/login", "/v1/sync/status"]
                        current = run("status")
                        if case == "expired":
                            assert first["state"] == current["sync"]["state"] == "auth_required"
                            assert not current["credential_persistent"]
                            retired = True
                        else:
                            assert first["state"] == "recovery_required"
                            assert current["space_id"] != receipt["profile"]["id"]
                            retired_space, = [p for p in run("space", "list") if p["kind"] == "recovery"]
                            assert retired_space["read_only"] and retired_space["id"] == receipt["profile"]["id"]
                        print("PASS initial sync", case, flush=True)
                        continue
                    assert first["bootstrap"]["phase"] == ("retry_wait" if case == "connection" else "failed")
                profile = receipt["profile"]["id"]
                if case == "paused":
                    # Synthesize an already paused job in this disposable dataset.
                    # Re-login must preserve the pause but discard old private staging.
                    db_path, = [p for p in root.rglob("notes.sqlite") if profile in p.parts]
                    db = sqlite3.connect(db_path)
                    try:
                        job = json.loads(db.execute("SELECT state FROM bootstrap_state").fetchone()[0])
                        job.update(paused=True, failed=False)
                        db.execute("UPDATE bootstrap_state SET state=?", (json.dumps(job),))
                        db.commit()
                    finally:
                        db.close()
                    events.clear()
                    Service.failure = None
                    assert run(*login, rc=1)["initial_sync"]["bootstrap"]["phase"] == "paused"
                    assert events == ["/v1/auth/login"]
                    run("sync", "--note", ids[0], "--generation", "1", rc=1)
                    assert run("status")["sync"]["bootstrap"]["phase"] == "paused"
                    assert events == ["/v1/auth/login"]
                if case != "normal":
                    before = len(events)
                    assert run("list", rc=1)["error"]["code"] == "BOOTSTRAP_NOT_READY"
                    assert b"mxm sync" in run("list", human=True, rc=1)
                    search = run("search", "marker")
                    assert search["hits"] == [] and search["initializing_profile_ids"] == [profile]
                    assert b"mxm sync" in run("search", "marker", human=True)
                    assert b"mxm --space" in run("search", "marker", "--all-spaces", human=True)
                    assert len(events) == before
                    if case in ("skip", "upgrade"):
                        assert events == ["/v1/auth/login"]
                    Service.failure = None
                    assert run("sync")["ok"]
                    if case in ("page", "connection"):
                        assert len(requests) == 2 and requests[0] == requests[1]
                assert sum(path.endswith("/pages/0") for path in events) == 1
                assert events.count("/v1/auth/login") == 1 and events.count("/v1/sync/pull") == 1
                assert sorted(row["id"] for row in run("list")) == ids
                assert len(run("search", "marker")["hits"]) == 2
                assert run("status")["space_id"] == profile
                before = len(events)
                assert run(*login)["initial_sync"] is None
                assert events[before:] == ["/v1/auth/login"]
            finally:
                if "/v1/auth/login" in events and not retired:
                    run("logout")
            print("PASS initial sync", case, flush=True)
        server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("mxm", type=Path)
    parser.add_argument("--old", type=Path, help="optional v0.3.8 debug mxm")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="mxm-initial-") as temp:
        exercise(args.mxm.resolve(), args.old and args.old.resolve(), Path(temp))
