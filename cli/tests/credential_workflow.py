"""Linux process-level CLI credentials: isolated helper doubles, real vault and v1 registration."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import threading
import uuid


def exercise(exe, temp):
    env = dict(os.environ, MXM_DEBUG_HTTP="1", DISPLAY=":mxm-test",
               TEST_VAULT=str(temp / "wallet"), PATH=str(temp))
    for key in ("WAYLAND_DISPLAY", "CREDENTIALS_DIRECTORY", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(key, None)
    password, unlock = secrets.token_urlsafe(25), secrets.token_urlsafe(25)
    calls = []
    epoch, users = str(uuid.uuid4()), {}
    tokens = {}
    root = temp / "root"
    state = root / "site.djhx.memo.cli" / "state"
    check = state / "credentials" / "key-check.age"

    class Handler(BaseHTTPRequestHandler):
        lose_reply = False
        reject = None
        ambiguous_logout = False

        def log_message(self, *_):
            pass

        def answer(self, body, status=200):
            data = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_POST(self):
            calls.append(self.path)
            req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path.endswith("/logout"):
                if Handler.ambiguous_logout:
                    self.answer({"error": {"code": "AUTH_REQUIRED", "retryable": False}})
                else:
                    self.send_response(204)
                    self.end_headers()
                return
            if Handler.reject:
                status, error = Handler.reject
                self.answer({"error": {"code": error, "retryable": True}}, status)
                return
            if req["password"] != password:
                self.answer({"error": {"code": "AUTH_INVALID_CREDENTIALS", "retryable": False}}, 401)
                return
            uid = users.setdefault(req["username"], str(uuid.uuid4()))
            token = tokens[uid] = secrets.token_urlsafe(35)
            if Handler.lose_reply:
                Handler.lose_reply = False
                self.close_connection = True
                return
            self.answer(dict(protocol_version=2, user_id=uid, device_id=req["device_id"],
                             token=token, epoch=epoch))

        def do_GET(self):
            calls.append(self.path)
            if self.headers["Authorization"].removeprefix("Bearer ") in tokens.values():
                if self.path == "/v1/sync/status":
                    self.answer(dict(protocol_version=2, head_seq="0", epoch=epoch))
                elif self.path.startswith("/v1/sync/pull?"):
                    self.answer(dict(changes=[], until="0", next_cursor="0", has_more=False, epoch=epoch))
                else:
                    self.answer({"devices": []})
            else:
                self.answer({"error": {"code": "AUTH_REQUIRED"}}, 401)

    def helper(name, code):
        file = temp / name
        file.write_text("#!/bin/sh\nset -eu\n" + code, encoding="utf-8")
        file.chmod(0o700)

    def run(*argv, key=None, data="", code=0, untouched=False):
        with tempfile.TemporaryFile() as fd, tempfile.TemporaryFile() as body:
            args = [exe, "--json", "--root", str(root)]
            if key is not None:
                fd.write((key + "\n").encode())
                fd.seek(0)
                args += ["--unlock-fd", str(fd.fileno())]
            body.write(data.encode())
            body.seek(0)
            proc = subprocess.run([*args, *argv], pass_fds=(fd.fileno(),), stdin=body,
                                  start_new_session=True, capture_output=True, env=env, timeout=90)
            assert all(s.encode() not in proc.stdout + proc.stderr for s in [password, unlock, *tokens.values()])
            if untouched:
                assert fd.tell() == 0 and body.tell() == 0
            if code == 2:
                assert proc.returncode == 2 and not proc.stdout
                return {}
            obj = json.loads(proc.stdout)
            assert proc.returncode == code, (argv[0], code, proc.returncode, obj.get("error"))
            return obj

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        addr = ["--server", f"http://127.0.0.1:{server.server_port}", "--secrets-stdin"]
        alice = ["login", "first", *addr]
        bob = ["login", "second", *addr]
        encrypted = ["--credential-store", "encrypted"]
        system = ["--credential-store", "system"]
        assert run("doctor", code=1)["credentials"]["reason"] == "tool_missing"
        assert not root.exists()
        result = run(*alice, key=unlock, data=password, code=1, untouched=True)
        assert result["error"]["code"] == "SECRET_SERVICE_UNAVAILABLE"
        assert not calls and not check.exists()
        env.pop("DISPLAY")
        assert run("doctor")["credentials"]["unlock_source"] == "locked"
        assert run(*alice, data=password, code=1, untouched=True)["error"]["code"] == "TERMINAL_REQUIRED"
        assert run(*alice, data="wrong", key=unlock, code=1)["error"]["code"] == "AUTH_INVALID_CREDENTIALS"
        assert check.exists()
        first_check = check.read_bytes()
        count = len(calls)
        assert run(*alice, data=password, key="wrong", code=1)["error"]["code"] == "CREDENTIAL_DECRYPT_FAILED"
        assert len(calls) == count and check.read_bytes() == first_check
        login = run(*alice, data=password, key=unlock)
        assert login["authenticated"] and login["initial_sync"]["ok"]
        a = login["profile"]
        env["WAYLAND_DISPLAY"] = "mxm-test"
        assert run("status", key=unlock, untouched=True)["credential_persistent"]
        assert run("doctor", code=1)["credentials"]["error"] == "CREDENTIAL_LOCKED"
        run(*system, "devices", "list", code=2, untouched=True)
        run("devices", "list", key=unlock)
        helper("secret-tool", """
for item in "$@"; do last="$item"; done
file="$TEST_VAULT-$(/usr/bin/basename "$last")"
case "$1" in
  store) /bin/cat >"$file";;
  lookup) [ -f "$file" ] || exit 1; /bin/cat "$file";;
  clear) [ -z "${FAIL_CLEAR:-}" ] || exit 3; /bin/rm -f "$file";;
esac
""")
        helper("busctl", """
case "$TEST_SERVICE" in
  absent) echo 'b false';;
  nobus) exit 2;;
  *) case "$*" in
       *NameHasOwner*) echo 'b true';;
       *) if [ "$TEST_SERVICE" = locked ]; then echo 'b true'; else echo 'b false'; fi;;
     esac;;
esac
""")
        for service, reason in [("absent", "service_unavailable"), ("nobus", "bus_unavailable"), ("locked", "locked")]:
            env["TEST_SERVICE"] = service
            assert run("--space", "local", "doctor", code=1)["credentials"]["reason"] == reason
        env["TEST_SERVICE"] = "running"
        login = run(*bob, data=password)
        assert login["authenticated"] and login["initial_sync"]["ok"]
        b = login["profile"]
        assert b["id"] != a["id"]
        env.pop("WAYLAND_DISPLAY")
        env["TEST_SERVICE"] = "locked"
        run("devices", "list", code=1)
        locked = run("status")
        assert locked["credential_persistent"] and locked["credential_state"] == "locked"
        env["TEST_SERVICE"] = "running"
        run("devices", "list")
        assert run("status")["credential_state"] == "saved"
        token_file, = temp.glob("wallet-*")
        token_file.unlink()
        assert run("devices", "list", code=1)["error"]["code"] == "CREDENTIAL_MISSING"
        missing = run("status")
        assert not missing["credential_persistent"] and missing["credential_state"] == "missing"
        assert missing["space_id"] == b["id"] and missing["sync"]["state"] == "auth_required"
        run("space", "use", "local")
        run(*system, *bob, data=password)
        assert run("status")["credential_state"] == "saved"
        assert run("logout")["local_cleared"]
        assert run("--space", b["id"], "status")["credential_state"] == "none"
        run(*system, *bob, data=password)
        run("devices", "list", key=unlock, code=2, untouched=True)
        run(*encrypted, "devices", "list", code=2, untouched=True)
        assert run("--space", a["id"], "doctor", key=unlock, untouched=True)["credentials"]["backend"] == "encrypted"
        count = len(calls)
        assert run(*bob, data="wrong", code=1)["error"]["code"] == "AUTH_INVALID_CREDENTIALS"
        assert len(calls) == count + 1
        run("devices", "list")
        for rejection in [(429, "RATE_LIMITED"), (503, "SERVER_BUSY")]:
            Handler.reject = rejection
            before = len(calls)
            assert run(*bob, data=password, code=1)["error"]["code"] == rejection[1]
            assert len(calls) == before + 1
            assert run("status")["credential_persistent"]
            run("devices", "list")
        Handler.reject = None
        assert run(*bob, data=password)["profile"]["device_id"] == b["device_id"]
        run("devices", "list")
        # Recreate a valid v1-only installation and verify migration is target-specific.
        journal = state / "mxm-bindings.json"
        journal.unlink()
        run("status")
        assert not journal.exists()
        env["TEST_SERVICE"] = "locked"
        legacy = run("--space", a["id"], "devices", "list", key=unlock, code=1, untouched=True)
        assert legacy["error"]["code"] == "CREDENTIAL_STORE_AMBIGUOUS"
        run(*encrypted, "--space", a["id"], "devices", "list", key=unlock)
        env["TEST_SERVICE"] = "running"
        run("devices", "list")
        assert journal.exists()
        prior = len(calls)
        receipt = run("--space", a["id"], "devices", "revoke", a["device_id"], key=unlock)
        assert receipt["remote_revoked"] and receipt["revoked"] and receipt["local_cleared"]
        assert receipt["failure_stages"] == [] and calls[prior:] == ["/v1/auth/logout"]
        assert run("space", "current")["id"] == b["id"]
        env["FAIL_CLEAR"] = "yes"
        partial = run("--space", b["id"], "logout", code=1)
        assert partial["remote_revoked"] and not partial["local_cleared"]
        assert partial["failure_stages"] == ["credential_cleanup"]
        assert run("space", "current")["kind"] == "local"
        env.pop("FAIL_CLEAR")
        count = len(calls)
        retry = run("--space", b["id"], "logout", code=1)
        assert retry["local_cleared"] and retry["failure_stages"] == ["remote_unconfirmed"]
        assert len(calls) == count
        run(*system, *bob, data=password)
        Handler.ambiguous_logout = True
        count = len(calls)
        unconfirmed = run("devices", "revoke", b["device_id"], code=1)
        assert not unconfirmed["remote_revoked"] and not unconfirmed["revoked"]
        assert unconfirmed["local_cleared"] and unconfirmed["failure_stages"] == ["remote_unconfirmed"]
        assert calls[count:] == ["/v1/auth/logout"]
        assert run("space", "current")["kind"] == "local"
        Handler.ambiguous_logout = False
        run(*system, *bob, data=password)
        Handler.lose_reply = True
        assert run(*bob, data=password, code=1)["error"]["code"] == "CLI_AUTH_UNCONFIRMED"
        count = len(calls)
        assert not run("status")["credential_persistent"]
        run("devices", "list", code=1)
        assert len(calls) == count
        server.shutdown()
    print("PASS encrypted/system binding, offline diagnostics, legacy adoption, rotation, scoped self-revoke")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        exercise(str(Path(sys.argv[1]).resolve()), Path(directory))
