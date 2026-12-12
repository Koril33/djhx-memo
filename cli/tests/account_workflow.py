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
    class Proxy(BaseHTTPRequestHandler):
        lose_reply = False
        lose_purge = False
        offline = False
        logins = 0

        def forward(self):
            data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            if Proxy.offline:
                self.close_connection = True
                return
            headers = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection")}
            with contextlib.closing(http.client.HTTPConnection("127.0.0.1", port, timeout=10)) as target:
                target.request(self.command, self.path, body=data, headers=headers)
                res = target.getresponse()
                body = res.read()
                if "/auth/" in self.path and res.status == 200 and self.path.split("/")[-1] in ("login","register"):
                    Proxy.logins += 1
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
            enrolled = cli("register", "phase2_user", *address, body=password+"\n"+invite+"\n")
            acct = enrolled["profile"]["id"]
            assert enrolled["credential_persistent"]
            assert cli("sync", managed=systemd)["ok"]
            wrong = cli("sync", key="not-the-unlock-key", rc=1)
            assert wrong["error"]["code"] == "CREDENTIAL_DECRYPT_FAILED"
            cli("login", "phase2_user", *address, root="peer", body=password)
            cli("sync", root="peer")
            print("PASS encrypted FD registration, wrong-key refusal, independent process authentication",
                  "(systemd encrypted credential)" if systemd else "", flush=True)

            cli("space", "use", "local")
            vault = work / "cli/site.djhx.memo.cli/state/credentials"
            token_file, = [f for f in vault.glob("*.age") if f.name != "key-check.age"]
            records = token_file.read_bytes()
            before = Proxy.logins
            token_file.write_bytes(records[:32])
            try:
                damaged = cli("login", "phase2_user", *address, body=password, rc=1)
                assert damaged["error"]["code"] == "CREDENTIAL_DECRYPT_FAILED"
                assert token_file.read_bytes() == records[:32] and before == Proxy.logins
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

            Proxy.offline = True
            direct = cli("new","--sync",body="offline write",rc=1)
            assert direct["sync"] == "offline" and direct["local"] == "saved"
            offline_report = cli("doctor", managed=systemd)
            assert offline_report["credentials"]["unlock_source"] == ("systemd" if systemd else "fd")
            assert offline_report["sync"] == dict(state="account", accounts=1, bootstrapping_accounts=0, pending_notes=1)
            assert "offline write" not in str(offline_report) and "phase2_user" not in str(offline_report)
            newer = cli("edit",direct["note_id"],body="merged before freeze")
            Proxy.offline = False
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
            conflict = cli("edit", note, "--sync", body="cli text", rc=1)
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
            purged = cli("sync","--note",note,"--generation",lost_purge["generation"],"--purge","--op-id",lost_purge["op_id"])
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
            assert cli("logout")["local_cleared"]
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
