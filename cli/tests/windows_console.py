"""Real Win32 console with synthetic data and a disposable loopback auth endpoint."""
import ctypes
from ctypes import wintypes
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
from threading import Thread
import time
import uuid


def main(exe, folder):
    import msvcrt

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    console = open("CONIN$", "r+b", buffering=0)
    handle = wintypes.HANDLE(msvcrt.get_osfhandle(console.fileno()))

    class KeyEvent(ctypes.Structure):
        _fields_ = [("kind", wintypes.WORD), ("press", wintypes.BOOL),
                    ("count", wintypes.WORD), ("key", wintypes.WORD),
                    ("scan", wintypes.WORD), ("character", wintypes.WCHAR),
                    ("state", wintypes.DWORD)]

    def mode():
        flags = wintypes.DWORD()
        assert kernel.GetConsoleMode(handle, ctypes.byref(flags))
        return flags.value

    def send(line):
        events = (KeyEvent * len(line))(*(KeyEvent(1, True, 1, 0, 0, c, 0) for c in line))
        written = wintypes.DWORD()
        assert kernel.WriteConsoleInputW(handle, events, len(line), ctypes.byref(written))
        assert written.value == len(line)

    original = mode()
    assert original & 4
    password, invite, unlock = [secrets.token_urlsafe(24) for _ in range(3)]
    epoch, account = str(uuid.uuid4()), str(uuid.uuid4())
    calls = []

    class Auth(BaseHTTPRequestHandler):
        def do_GET(self):
            route = self.path.split("?", 1)[0]
            calls.append(route)
            body = {
                "/v1/sync/status": dict(protocol_version=2, epoch=epoch, head_seq="0"),
                "/v1/sync/pull": dict(epoch=epoch, changes=[], until="0", next_cursor="0", has_more=False),
            }[route]
            data = json.dumps(body).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_POST(self):
            data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            calls.append(self.path)
            if self.path.endswith("/logout"):
                self.send_response(204)
                self.end_headers()
                return
            if data.get("password") != password or (
                    self.path.endswith("/register") and data.get("invite_code") != invite):
                self.send_error(401)
                return
            value = json.dumps(dict(protocol_version=2, user_id=account, epoch=epoch,
                                    device_id=data["device_id"], token=secrets.token_urlsafe(32))).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(value)))
            self.end_headers()
            self.wfile.write(value)

        def log_message(self, *_):
            pass

    env = dict(os.environ, MXM_DEBUG_HTTP="1")
    common = [exe, "--json", "--root", str(folder / "root")]

    def run(args, keys="", rc=0, detached=False):
        with tempfile.TemporaryFile() as stream:
            stream.write(secrets.token_bytes(32))
            stream.seek(0)
            out = subprocess.Popen([*common, *args], stdin=stream, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, env=env,
                                   creationflags=subprocess.DETACHED_PROCESS if detached else 0)
            try:
                if keys:
                    deadline = time.monotonic() + 30
                    while out.poll() is None and mode() & 4 and time.monotonic() < deadline:
                        time.sleep(.005)
                    assert not mode() & 4, (args[0], "no hidden console read")
                    send(keys)
                data, err = out.communicate(timeout=90)
                assert stream.tell() == 0, "consumed redirected stdin"
                assert mode() == original, "console mode not restored"
                assert all(s.encode() not in data + err for s in (password, invite, unlock))
                result = json.loads(data)
                assert out.returncode == rc, (args[0], out.returncode, result.get("error"))
                if keys and rc != 0:
                    send("ordinary\r")
                    line = ctypes.create_unicode_buffer(64)
                    n = wintypes.DWORD()
                    assert kernel.ReadConsoleW(handle, line, 64, ctypes.byref(n), None)
                    assert line.value.strip() == "ordinary", "undrained input"
                return result
            finally:
                if out.poll() is None:
                    out.kill()
                    out.wait()
                assert kernel.SetConsoleMode(handle, original)
                assert kernel.FlushConsoleInputBuffer(handle)

    with ThreadingHTTPServer(("127.0.0.1", 0), Auth) as service:
        Thread(target=service.serve_forever, daemon=True).start()
        address = ["fixture", "--server", f"http://127.0.0.1:{service.server_port}"]
        login, register = ["login", *address], ["register", *address]
        (folder / "archives").mkdir()
        (folder / "restores").mkdir()
        file = str(folder / "archives" / "sample.mxm")
        create = ["backup", "create", "--encrypt", "--output", file]
        verify = ["backup", "verify", file]
        restore = ["backup", "restore", file, "--target", str(folder / "restores")]
        for command in [login, register, create]:
            assert run(command, rc=1, detached=True)["error"]["code"] == "TERMINAL_REQUIRED"
        for line, code in [("\r", "INVALID_SECRET_INPUT"), ("\x03", "INPUT_CANCELLED"),
                           ("x" * 4300 + "\r", "INVALID_SECRET_INPUT")]:
            assert run(login, line, rc=1)["error"]["code"] == code
        assert run(register, password + "\r\x03", rc=1)["error"]["code"] == "INPUT_CANCELLED"
        assert run(create, unlock + "\r\x03", rc=1)["error"]["code"] == "INPUT_CANCELLED"
        assert not calls and not Path(file).exists()
        try:
            enrolled = run(register, password + "\r" + invite + "\r")
            logged_in = run(login, password + "\r")
            assert enrolled["authenticated"] and enrolled["initial_sync"]["ok"]
            assert logged_in["authenticated"] and logged_in["initial_sync"] is None
            assert enrolled["profile"]["device_id"] == logged_in["profile"]["device_id"]
            assert logged_in["credential_persistent"]
        finally:
            run(["logout"])
        assert calls == ["/v1/auth/register", "/v1/sync/status", "/v1/sync/pull", "/v1/sync/status",
                         "/v1/auth/login", "/v1/auth/logout"]
        run(create, unlock + "\r" + unlock + "\r")
        for command in [verify, restore]:
            assert run(command, rc=1, detached=True)["error"]["code"] == "TERMINAL_REQUIRED"
            assert run(command, "\x03", rc=1)["error"]["code"] == "INPUT_CANCELLED"
        checked = run(verify, unlock + "\r")
        target = [*restore, "--expect-sha256", checked["archive_sha256"]]
        plan = run(target, unlock + "\r")
        run([*target, "--confirm", plan["confirmation"]], unlock + "\r")
        service.shutdown()
    console.close()


if __name__ == "__main__":
    if len(sys.argv) == 3:
        main(sys.argv[1], Path(sys.argv[2]))
    else:
        with tempfile.TemporaryDirectory() as root:
            # The test owns this console and its input queue. Never inject keys into the caller's console.
            si = subprocess.STARTUPINFO()
            si.dwFlags = subprocess.STARTF_USESHOWWINDOW
            si.wShowWindow = subprocess.SW_HIDE
            job = subprocess.run([sys.executable, __file__, str(Path(sys.argv[1]).resolve()), root],
                                 capture_output=True, timeout=360, startupinfo=si,
                                 creationflags=subprocess.CREATE_NEW_CONSOLE)
            if job.returncode:
                sys.stderr.buffer.write(job.stderr)
                sys.exit(job.returncode)
            print("PASS isolated Windows console, cancellation, overflow, detached input, auth and backup")
