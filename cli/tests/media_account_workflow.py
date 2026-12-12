"""Linux phase 3 integration against a disposable Go service and fresh encrypted CLI roots."""
import argparse
import contextlib
import hashlib
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import struct
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import time
import uuid
import zlib
from urllib.parse import urlsplit
from image_workflow import png


def noise_png(side):
    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    rows = b"".join(b"\0" + os.urandom(side * 3) for _ in range(side))
    return (bytes.fromhex("89504e470d0a1a0a") + chunk(b"IHDR", struct.pack(">2I5B", side, side, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 0)) + chunk(b"IEND", b""))


def exercise(exe, server, root, enabled, fill_quota):
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    addr = f"127.0.0.1:{port}"
    db = ["--db", root / "db", "--epoch-file", root / "epoch"]
    invite = subprocess.check_output([server, "invite-create", *db]).decode().split("invite_code=")[1].splitlines()[0]
    flags = ["--share-origin", "https://share.example.invalid", "--attachments-users", "all", "--attachments-uploads",
             "--attachments-dir", root / "blobs"] if enabled else []
    username = "media_" + secrets.token_hex(4)
    password, key = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
    process = subprocess.Popen([server, "serve", *db, *flags, "--dev-http", "--listen", addr],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    class Gateway(BaseHTTPRequestHandler):
        drop_next_share_ack = False
        share_posts = 0

        def relay(self):
            headers = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection")}
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            with contextlib.closing(http.client.HTTPConnection(addr, timeout=30)) as conn:
                conn.request(self.command, self.path, body=body, headers=headers)
                reply = conn.getresponse()
                payload = reply.read()
                if self.command == "POST" and self.path.endswith("/share"):
                    Gateway.share_posts += 1
                    if reply.status == 200 and Gateway.drop_next_share_ack:
                        Gateway.drop_next_share_ack = False
                        self.close_connection = True
                        return
                self.send_response(reply.status)
                for k, v in reply.getheaders():
                    if k.lower() not in ("date", "server", "connection", "transfer-encoding", "content-length"):
                        self.send_header(k, v)
                self.send_header("Content-Length", reply.getheader("Content-Length", str(len(payload)))
                                 if self.command == "HEAD" else str(len(payload)))
                self.end_headers()
                if self.command != "HEAD":
                    self.wfile.write(payload)

        do_GET = do_POST = do_PUT = do_HEAD = relay

        def log_message(self, *_):
            pass

    gateway = ThreadingHTTPServer(("127.0.0.1", 0), Gateway)
    threading.Thread(target=gateway.serve_forever, daemon=True).start()

    def api(method, path, body=None, headers=None, rc=200):
        with contextlib.closing(http.client.HTTPConnection(addr, timeout=30)) as conn:
            conn.request(method, path, body=body, headers={"X-Memo-Protocol": "2", **(headers or {})})
            response = conn.getresponse()
            data = response.read()
            assert response.status == rc, (method, rc, response.status)
            return data

    def cli(*args, text="", rc=0, device="writer"):
        with tempfile.TemporaryFile() as fd:
            fd.write(key.encode() + b"\n")
            fd.seek(0)
            env = dict(os.environ, MXM_DEBUG_HTTP="1")
            proc = subprocess.run([exe, "--root", root / device, "--json", "--credential-store", "encrypted",
                                   "--unlock-fd", str(fd.fileno()), *args], input=text.encode(), capture_output=True,
                                  pass_fds=(fd.fileno(),), env=env, timeout=120)
        value = json.loads(proc.stdout)
        assert proc.returncode == rc, (args[0], proc.returncode, value.get("error"))
        return value

    try:
        for _ in range(100):
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=1):
                    break
            except OSError:
                time.sleep(.05)
        session = json.loads(api("POST", "/v1/auth/register", json.dumps(dict(
            username=username, password=password, device_id=str(uuid.uuid4()), device_name="fixture", invite_code=invite
        )).encode(), {"Content-Type": "application/json"}, rc=201))
        auth = {"Authorization": "Bearer " + session["token"]}
        auth["X-Memo-Epoch"] = json.loads(api("GET", "/v1/sync/status", headers=auth))["epoch"]
        login = ["login", username, "--server", f"http://127.0.0.1:{gateway.server_port}", "--secrets-stdin"]
        cli(*login, text=password + "\n")
        cli("sync")
        nid = cli("new", "--sync", text="account photo")["note_id"]
        picture = root / "photo.png"
        picture.write_bytes(png(37, 23))
        if not enabled:
            assert cli("share", "list", rc=1)["error"]["code"] == "SHARE_NOT_AVAILABLE"
            assert cli("image", "add", nid, picture, rc=1)["error"]["code"] == "ATTACHMENTS_NOT_AVAILABLE"
            assert cli("show", nid)["content"] == "account photo"
            print("PASS disabled image and sharing capabilities, unchanged note", flush=True)
            return

        saved = cli("image", "add", nid, picture)
        assert saved["image"]["state"] == "pending"
        assert cli("sync")["attachments"]["uploads"] == 0
        digest = saved["image"]["digest"]
        cli(*login, text=password + "\n", device="reader")
        cli("sync", device="reader")
        # Fresh CLI sessions fetch bytes on demand. Full export queues missing digests.
        archive = root / "reader.zip"
        blocked = cli("export", nid, "--output", archive, rc=1, device="reader")
        assert blocked["missing"] == ["sha256:" + digest] and not archive.exists()
        assert cli("sync", device="reader")["attachments"]["downloads"] == 0
        cli("export", nid, "--output", archive, device="reader")
        assert cli("image", "list", nid, device="reader")["images"][0]["local"] == "available"

        current = cli("share", "show", nid)
        def grant(op, snapshot, rc=0):
            return cli("share", op, nid, "--yes", "--expires", "1d", "--expected-rev", snapshot["note_rev"],
                       "--expected-version", snapshot["version"], "--url", rc=rc)

        created = grant("create", current)
        old = urlsplit(created["share"]["url"]).path
        assert b"account photo" in api("GET", old)
        cli("append", nid, text=" local unpublished")
        assert cli("share", "show", nid)["note_rev"] == current["note_rev"]
        assert b"local unpublished" not in api("GET", old)
        cli("sync")
        rotated = grant("rotate", cli("share", "show", nid))
        new = urlsplit(rotated["share"]["url"]).path
        assert old != new and b"local unpublished" in api("GET", new)
        api("GET", old, rc=404)
        count = Gateway.share_posts
        Gateway.drop_next_share_ack = True
        lost = grant("rotate", rotated, rc=1)
        assert not Gateway.drop_next_share_ack and Gateway.share_posts == count + 1
        assert int(lost["current"]["version"]) == int(rotated["version"]) + 1
        assert "/s/" not in json.dumps(lost)
        final = cli("share", "show", nid, "--url")
        active = urlsplit(final["share"]["url"]).path
        api("GET", new, rc=404)
        api("GET", active)
        cli("share", "revoke", nid, "--expected-version", final["version"], "--yes")
        api("GET", active, rc=404)
        print("PASS independent CLI download and export, share reads preserve unpublished edits, link lifecycle", flush=True)
        if fill_quota:
            for _ in range(10):
                raw = noise_png(1020)
                path = "/v1/attachments/sha256/" + hashlib.sha256(raw).hexdigest()
                api("PUT", path, raw, {**auth, "Content-Type": "image/png"}, rc=201)
            picture.write_bytes(noise_png(640))
            full = cli("image", "add", nid, picture, "--sync", rc=1)
            assert full["local"] == "saved" and full["sync"] == "synced"
            assert full["image"]["state"] == "pending" and full["image"]["reason"] == "quota_exceeded"
            assert cli("image", "list", nid)["images"][-1]["local"] == "available"
            print("PASS real account quota, confirmed note and pending local image", flush=True)
    finally:
        gateway.shutdown()
        gateway.server_close()
        process.terminate()
        process.wait(timeout=15)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("mxm", type=Path)
    parser.add_argument("server", type=Path)
    parser.add_argument("--fill-quota", action="store_true")
    args = parser.parse_args()
    for enabled in (False, True):
        with tempfile.TemporaryDirectory(prefix="mxm media ") as folder:
            exercise(args.mxm.resolve(), args.server.resolve(), Path(folder), enabled, args.fill_quota)
