"""Linux integration: isolated real Go server, encrypted credentials and process restarts."""
import argparse
import contextlib
import getpass
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def exercise(exe, server, work, systemd):
    db_args = ["--db", str(work / "db"), "--epoch-file", str(work / "epoch")]
    invite = subprocess.check_output([server, "invite-create", *db_args]).decode().split("invite_code=")[1].splitlines()[0]
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    attempts = []
    issued_tokens = []
    grants = {"/v1/auth/register": 201, "/v1/auth/login": 200}
    auth_requests = []
    class Proxy(BaseHTTPRequestHandler):
        lose_reply = False
        lose_purge = False
        offline = False
        sync_count = 0
        failure = None
        invalid_item = False
        hold_purge = False
        purge_calls = 0

        def forward(self):
            data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            if self.path in grants:
                # Count attempts even when the server rejects a repeated invite.
                auth_requests.append(self.path)
            if self.path.startswith("/v1/sync/"):
                Proxy.sync_count += 1
                if Proxy.failure:
                    status, code, delays = Proxy.failure
                    payload = json.dumps({"error": {"code": code, "retryable": True, "message": "private-detail"}}).encode()
                    self.send_response(status)
                    for delay in delays:
                        self.send_header("Retry-After", delay)
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                    return
            if self.path.endswith("/purge"):
                Proxy.purge_calls += 1
                if Proxy.hold_purge:
                    self.send_response(429)
                    self.send_header("Retry-After", "10")
                    self.end_headers()
                    self.wfile.write(b'{"error":{"code":"RATE_LIMITED","retryable":true}}')
                    return
            if self.path.endswith("/push") and Proxy.invalid_item:
                push = json.loads(data)
                self.send_response(200)
                self.end_headers()
                self.wfile.write(json.dumps({"epoch": push["epoch"], "results": [{
                    "op_id": push["ops"][0]["op_id"], "error": {
                        "code": "UNTRUSTED_DATA_ECHO", "retryable": False, "message": "private-detail"}
                }]}).encode())
                return
            if Proxy.offline:
                self.close_connection = True
                return
            headers = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection")}
            with contextlib.closing(http.client.HTTPConnection("127.0.0.1", port, timeout=10)) as target:
                target.request(self.command, self.path, body=data, headers=headers)
                res = target.getresponse()
                body = res.read()
                if res.status == grants.get(self.path):
                    issued_tokens.append(json.loads(body)["token"])
                if self.path.endswith("/purge") and Proxy.lose_purge and res.status == 200:
                    Proxy.lose_purge = False
                    self.close_connection = True
                    return
                if self.path.endswith("/push"):
                    attempts.extend(row["op_id"] for row in json.loads(data)["ops"])
                    if Proxy.lose_reply and res.status == 200:
                        Proxy.lose_reply = False
                        self.close_connection = True
                        return
                self.send_response(res.status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        do_GET = do_POST = do_DELETE = forward

        def log_message(self, *_):
            pass

    password = secrets.token_urlsafe(28)
    unlock = secrets.token_urlsafe(32)
    env = dict(os.environ, MXM_DEBUG_HTTP="1")
    for name in ["DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "CREDENTIALS_DIRECTORY"]:
        env.pop(name, None)

    def cli(*args, root="cli", body="", rc=0, key=unlock, managed=False):
        argv = [str(exe), "--root", str(work / root), "--json"]
        passed = ()
        r, w = os.pipe()
        try:
            os.write(w, key.encode() + b"\n")
            os.close(w)
            if managed:
                argv = ["sudo", "-n", "systemd-run", "--quiet", "--wait", "--collect", "--pipe",
                        "-p", "User=" + getpass.getuser(), "-p", "UMask=0077",
                        "-p", "LoadCredentialEncrypted=mxm-unlock:" + str(work / "systemd.cred"),
                        "--setenv=MXM_DEBUG_HTTP=1", *argv]
            else:
                passed = (r,)
                argv += ["--unlock-fd", str(r)]
            p = subprocess.run([*argv, *args], input=body.encode(), capture_output=True, env=env,
                               pass_fds=passed, timeout=90)
        finally:
            os.close(r)
        for secret in [password, unlock, invite]:
            assert secret.encode() not in p.stdout + p.stderr
        value = json.loads(p.stdout)
        assert p.returncode == rc, (args[0], rc, p.returncode, value.get("error"), value.get("state"), value.get("sync"))
        return value

    proc = subprocess.Popen([server, "serve", "--dev-http", "--listen", f"127.0.0.1:{port}", *db_args],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with ThreadingHTTPServer(("127.0.0.1", 0), Proxy) as proxy:
        thread = threading.Thread(target=proxy.serve_forever, daemon=True)
        thread.start()
        try:
            for _ in range(80):
                try:
                    with urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=1):
                        break
                except OSError:
                    time.sleep(.1)
            if systemd:
                subprocess.run(["sudo", "-n", "systemd-creds", "encrypt", "--with-key=host", "--name=mxm-unlock",
                                "-", str(work / "systemd.cred")], input=(unlock+"\n").encode(), check=True)
            address = ["--server", f"http://127.0.0.1:{proxy.server_port}", "--secrets-stdin"]
            # Allow for slow debug builds while checking a real persisted deadline.
            wait = 10
            Proxy.failure = (503, "SERVER_BUSY", [str(wait)])
            enrolled = cli("register", "phase2_user", *address, body=password+"\n"+invite+"\n", rc=1)
            acct = enrolled["profile"]["id"]
            assert enrolled["authenticated"] and enrolled["credential_persistent"] and not enrolled["ok"]
            stalled = enrolled["initial_sync"]
            assert stalled["state"] == "server_busy" and stalled["bootstrap"]["phase"] == "retry_wait"
            assert not stalled["ok"] and "private-detail" not in str(enrolled)
            assert auth_requests == ["/v1/auth/register"] and len(issued_tokens) == 1
            assert Proxy.sync_count == 1
            before = Proxy.sync_count
            retry = cli("sync", key="must-not-unlock", rc=1)
            assert retry["state"] == "server_busy" and 0 < retry["retry_after_seconds"] <= wait
            assert Proxy.sync_count == before
            Proxy.failure = None
            time.sleep(retry["retry_after_seconds"] + .05)
            assert cli("list", rc=1)["error"]["code"] == "BOOTSTRAP_NOT_READY"
            assert cli("search", "nothing")["initializing_profile_ids"] == [acct]
            assert auth_requests == ["/v1/auth/register"] and Proxy.sync_count == before
            assert cli("sync", managed=systemd)["ok"]
            assert auth_requests == ["/v1/auth/register"]
            wrong = cli("sync", key="not-the-unlock-key", rc=1)
            assert wrong["error"]["code"] == "CREDENTIAL_DECRYPT_FAILED"
            after = cli("status", key="must-not-unlock")
            assert after["credential_state"] == "saved" and after["credential_persistent"]
            assert after["sync"]["state"] == after["sync"]["last_attempt"]["state"] == "synced"
            for failure, expected in [
                ((500, "INTERNAL_ERROR", ["10"]), "error"),
                ((503, "ATTACHMENT_INDEX_INCOMPLETE", ["10"]), "error"),
                ((429, "SERVER_BUSY", ["10"]), "error"),
                ((429, "private-detail", ["10"]), "error"),
                ((429, "RATE_LIMITED", ["4", "4"]), "rate_limited"),
                ((503, "SERVER_BUSY", ["-1"]), "server_busy"),
            ]:
                Proxy.failure = failure
                observed = cli("sync", rc=1)
                assert observed["state"] == expected and observed["retry_after_seconds"] is None
                assert "private-detail" not in str(observed)
                assert cli("status")["sync"]["last_success"] == after["sync"]["last_success"]
            Proxy.failure = (429, "RATE_LIMITED", [str(wait)])
            throttled = cli("new", "--sync", body="\ufeffscope-marker", rc=1)
            assert throttled["target_sync"] == "pending" and throttled["sync"] == "rate_limited"
            assert throttled["retry"] == "sync" and throttled["local"] == "saved"
            before = Proxy.sync_count
            assert cli("status")["sync"]["pending"] == 1
            retry = cli("sync", key="must-not-unlock", rc=1)
            assert retry["state"] == "rate_limited" and 0 < retry["retry_after_seconds"] <= wait
            assert Proxy.sync_count == before
            Proxy.failure = None
            time.sleep(retry["retry_after_seconds"] + .05)
            assert cli("sync", "--note", throttled["note_id"], "--generation", throttled["generation"])["sync"] == "synced"
            print("PASS restart, retry deadlines, bootstrap, scoped receipts and error redaction", flush=True)
            peer_login = cli("login", "phase2_user", *address, root="peer", body=password)
            assert peer_login["ok"] and peer_login["initial_sync"]["ok"]
            assert auth_requests == ["/v1/auth/register", "/v1/auth/login"] and len(issued_tokens) == 2
            assert cli("list", root="peer")[0]["id"] == throttled["note_id"]
            assert cli("search", "scope-marker", root="peer")["hits"][0]["note_id"] == throttled["note_id"]
            cli("sync", root="peer")
            print("PASS encrypted FD registration, wrong-key refusal, independent process authentication",
                  "(systemd encrypted credential)" if systemd else "", flush=True)

            cli("space", "use", "local")
            assert not cli("search", "scope-marker")["hits"]
            assert [h["profile_id"] for h in cli("search", "scope-marker", "--all-spaces", key="must-not-unlock")["hits"]] == [acct]
            vault = work / "cli/site.djhx.memo.cli/state/credentials"
            token_file, = [f for f in vault.glob("*.age") if f.name != "key-check.age"]
            records = token_file.read_bytes()
            before = len(auth_requests)
            token_file.write_bytes(records[:32])
            try:
                damaged = cli("login", "phase2_user", *address, body=password, rc=1)
                assert damaged["error"]["code"] == "CREDENTIAL_DECRYPT_FAILED"
                assert token_file.read_bytes() == records[:32] and before == len(auth_requests)
            finally:
                token_file.write_bytes(records)
            for file in (work / "cli").rglob("*"):
                if file.is_file():
                    contents = file.read_bytes()
                    assert all(secret.encode() not in contents for secret in [password,unlock,invite,*issued_tokens])
            local = cli("new", body="local source")["note_id"]
            copied = cli("--space", acct, "copy", "--from", "local", local, "--sync")["results"][0]
            assert copied["sync"] == "synced" and copied["note_id"] != local
            assert cli("space", "current")["kind"] == "local"
            cli("space", "use", acct)

            Proxy.invalid_item = True
            invalid = cli("new", "--sync", body="keep this generation", rc=1)
            assert invalid["target_sync"] == "pending" and invalid["error"]["code"] == "INVALID_REQUEST"
            assert "UNTRUSTED_DATA_ECHO" not in str(invalid)
            Proxy.invalid_item = False
            assert cli("sync", "--note", invalid["note_id"], "--generation", invalid["generation"])["ok"]
            Proxy.offline = True
            direct = cli("new","--sync",body="offline write",rc=1)
            assert direct["sync"] == "offline" and direct["local"] == "saved"
            offline_report = cli("doctor", managed=systemd)
            assert offline_report["credentials"]["unlock_source"] == ("systemd" if systemd else "fd")
            assert offline_report["sync"] == dict(state="account", accounts=1, bootstrapping_accounts=0, pending_notes=1)
            assert "offline write" not in str(offline_report) and "phase2_user" not in str(offline_report)
            newer = cli("edit",direct["note_id"],body="merged before freeze")
            Proxy.offline = False
            before = Proxy.sync_count
            ready = cli("login", "phase2_user", *address, body=password)
            assert ready["ok"] and ready["initial_sync"] is None
            assert Proxy.sync_count == before and cli("status")["sync"]["pending"] == 1
            previous = cli("sync","--note",direct["note_id"],"--generation",direct["generation"],rc=1)
            assert previous["sync"] == "superseded" and newer["generation"] != direct["generation"]
            saved = cli("new", body="lost reply")
            assert saved["sync"] == "pending"
            note = saved["note_id"]
            query = ["sync", "--note", note, "--generation", saved["generation"]]
            Proxy.lose_reply = True
            lost = cli(*query, rc=1)
            assert lost["local"] == "saved" and lost["sync"] == "offline"
            sent = attempts[-1]
            retried = cli(*query, managed=systemd)
            assert retried["sync"] == "synced" and attempts[-2:] == [sent, sent] and retried["op_id"] == sent
            cli("sync", root="peer")
            assert sum(n["id"] == note for n in cli("list", root="peer")) == 1
            print("PASS lost response, process restart, identical operation ID and single server note", flush=True)

            cli("edit", note, "--sync", body="peer text", root="peer")
            prior_success = cli("status")["sync"]["last_success"]
            conflict = cli("edit", note, "--sync", body="cli text", rc=1)
            assert cli("status")["sync"]["last_success"] == prior_success
            assert conflict["sync"] == "conflict" and conflict["local"] == "saved"
            copy = conflict["conflict_note_id"]
            pair = cli("conflict", "show", copy)
            assert pair["original"]["content"] == "peer text" and pair["copy"]["content"] == "cli text"
            assert cli("conflict", "diff", copy)["added"] == ["cli text"]
            old = ["--original-generation", pair["original"]["generation"], "--copy-generation", pair["copy"]["generation"]]
            cli("edit", note, "--sync", body="updated original")
            cli("conflict", "resolve", copy, "--target", note, *old, body="rescue text", rc=1)
            assert any(p.read_bytes() == b"rescue text" for p in work.rglob("mxm-*.md"))
            now = cli("conflict", "show", copy)
            resolved = cli("conflict", "resolve", copy, "--target", note,
                           "--original-generation", now["original"]["generation"], "--copy-generation", now["copy"]["generation"],
                           "--sync", body="merged")
            assert resolved["note_id"] == note and resolved["copy_id"] == copy and resolved["sync"] == "synced"
            cli("sync", root="peer")
            assert cli("show", note, root="peer")["content"] == "merged"
            assert cli("show", copy, root="peer")["content"] == "cli text"
            assert cli("delete",note,"--sync")["results"][0]["ok"]
            pending = cli("purge",note,"--yes")["results"][0]
            cli("sync",root="peer")
            assert cli("restore",note,"--sync",root="peer")["results"][0]["ok"]
            old_purge=["sync","--note",note,"--generation",pending["generation"],"--purge","--op-id",pending["op_id"]]
            assert cli(*old_purge,rc=1)["sync"]=="rejected"
            cli("edit",note,body="still editable")
            assert cli(*old_purge,rc=1)["sync"]=="rejected"
            assert cli("delete", note, "--sync")["results"][0]["ok"]
            Proxy.lose_purge = True
            lost_purge = cli("purge", note, "--yes", "--sync",rc=1)["results"][0]["receipt"]
            assert lost_purge["local"]=="saved" and lost_purge["op_id"]
            confirm = ["sync","--note",note,"--generation",lost_purge["generation"],"--purge","--op-id",lost_purge["op_id"]]
            Proxy.hold_purge = True
            observed = cli(*confirm, rc=1)
            assert observed["sync"] == "observed_purged" and observed["op_id"] == lost_purge["op_id"]
            assert observed["round_state"] == "rate_limited" and observed["retry_after_seconds"] > 0
            before = Proxy.purge_calls
            assert cli(*confirm, rc=1)["sync"] == "observed_purged"
            assert Proxy.purge_calls == before
            Proxy.hold_purge = False
            time.sleep(10.05)
            purged = cli(*confirm)
            assert purged["op_id"] == lost_purge["op_id"]
            assert purged["sync"] == "synced" and purged["op_id"]
            future = cli("sync", "--note", note, "--generation", "99999", "--purge", rc=1)
            assert future["local"] == "unknown"
            print("PASS conflict identity, both generations, draft recovery, purge receipt", flush=True)

            peer = cli("status",root="peer")
            devices = cli("devices","list")
            assert len(devices) == 2 and peer["space_kind"] == "account"
            remote_id = next(d["id"] for d in devices if d["id"] != enrolled["profile"]["device_id"])
            cli("devices","revoke",remote_id)
            cli("sync", root="peer",rc=1)
            cli("devices","forget",remote_id)
            assert not cli("search", "scope-marker", "--all-spaces", root="peer")["hits"]
            assert cli("logout")["local_cleared"]
            assert not cli("search", "scope-marker", "--all-spaces")["hits"]
            assert cli("--space", acct, "search", "scope-marker")["hits"]
        finally:
            proc.terminate()
            proc.wait(timeout=10)
            proxy.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("mxm", type=Path)
    parser.add_argument("server", type=Path)
    parser.add_argument("--systemd", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="mxm-account-") as tmp:
        exercise(args.mxm.resolve(),args.server.resolve(),Path(tmp),args.systemd)
