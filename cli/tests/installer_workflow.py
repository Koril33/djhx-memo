"""Exercise the release installer via a loopback mirror with real native launcher and engine."""
import functools
import hashlib
import http.server
import json
import os
from pathlib import Path
import runpy
import shutil
import ssl
import subprocess
import sys
import tarfile
import tempfile
import threading
import zipfile

ROOT = Path(__file__).resolve().parents[2]
WINDOWS = os.name == "nt"


class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


def exercise(engine, launcher, work):
    version = subprocess.check_output([engine, "--version"]).decode().strip().split()[1]
    stage = work / "members"
    stage.mkdir()
    digest = hashlib.sha256(engine.read_bytes()).hexdigest()
    ext = ".exe" if WINDOWS else ""
    shutil.copy2(engine, stage / ("mxm-bin-" + digest + ext))
    shutil.copy2(launcher, stage / ("mxm" + ext))
    (stage / "mxm-active").write_bytes((digest + "\n").encode())
    for n in ("LICENSE", "THIRD_PARTY_NOTICES.txt"):
        (stage / n).write_bytes(b"fixture")
    suffix = "windows-x64.zip" if WINDOWS else "linux-x64.tar.gz"
    package = work / f"mxm-{version}-{suffix}"
    if WINDOWS:
        with zipfile.ZipFile(package, "x", zipfile.ZIP_DEFLATED, compresslevel=1) as out:
            for p in stage.iterdir():
                out.write(p, p.name)
    else:
        with tarfile.open(package, "x:gz", compresslevel=1) as out:
            for p in stage.iterdir():
                out.add(p, p.name)
    release = f"https://github.com/Koril33/djhx-memo/releases/download/v{version}/"
    pins = {}
    for target, suffix in (("windows-x86_64-zip", "windows-x64.zip"), ("linux-x86_64-tar-gz", "linux-x64.tar.gz")):
        pins[target] = dict(version=version, url=release + f"mxm-{version}-{suffix}",
                            size=package.stat().st_size, sha256=hashlib.sha256(package.read_bytes()).hexdigest())
    runpy.run_path(str(ROOT / "scripts/build-mxm-catalog.py"))["write_installers"]({"targets": pins}, work)
    script = work / ("install.ps1" if WINDOWS else "install.sh")
    dest = work / "program files" / "mxm install"
    home = work / "user home"
    home.mkdir()
    env = dict(os.environ, MXM_INSTALL_DIR=str(dest), HOME=str(home))
    decoy_dir = work / "other tool"
    decoy_dir.mkdir()
    decoy = decoy_dir / ("mxm.cmd" if WINDOWS else "mxm")
    marker = work / "foreign-executed"
    body = f'@echo wrong > "{marker}"\n' if WINDOWS else f'#!/bin/sh\ntouch "{marker}"\n'
    decoy.write_bytes(body.encode())
    decoy.chmod(0o755)
    # Cargo itself adds the build directory to the child PATH. Exercise a clean first installation.
    if WINDOWS:
        system = Path(os.environ["SystemRoot"]) / "System32"
        baseline = [str(system), str(system / "WindowsPowerShell/v1.0")]
    else:
        baseline = os.defpath.split(os.pathsep)
    env["PATH"] = os.pathsep.join([str(decoy_dir), str(decoy_dir), *baseline])
    env.update(MXM_NO_MODIFY_PATH="1", no_proxy="127.0.0.1,localhost")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=str(work)))
    with server:
        scheme = "http"
        if not WINDOWS:
            cert, key = work / "ca.pem", work / "key.pem"
            subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                            "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1",
                            "-out", cert, "-keyout", key], check=True, capture_output=True)
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.load_cert_chain(cert, key)
            server.socket = ctx.wrap_socket(server.socket, server_side=True)
            env["CURL_CA_BUNDLE"] = str(cert)
            scheme = "https"
        base = f"{scheme}://127.0.0.1:{server.server_port}/"
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            mirror = f"https://memo.djhx.site/downloads/releases/v{version}/"
            generated = script.read_text("ascii")
            assert generated.index(mirror) < generated.index(release)
            valid = generated.replace(release, base).replace(mirror, base + "mirror/")
            (work / "mirror").mkdir()
            primary = work / "mirror" / package.name
            primary.write_bytes(b"bad mirror")
            script.write_text(valid, encoding="ascii")
            url = base + script.name
            cmd = (["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-c",
                    f"$ErrorActionPreference='Stop'; irm {url} | iex"] if WINDOWS
                   else ["sh", "-c", f"curl -LsSf {url} | sh"])
            def install(success):
                p = subprocess.run(cmd, capture_output=True, env=env, timeout=150)
                assert (p.returncode == 0) == success, (p.returncode, p.stdout[-800:], p.stderr[-800:])
                return p.stdout + p.stderr

            with package.open("r+b") as archive:
                first = archive.read(1)
                archive.seek(0)
                archive.write(bytes([first[0] ^ 1]))
            msg = install(False).lower()
            assert (b"verification" if WINDOWS else b"digest") in msg, msg.decode(errors="replace")[-1800:]
            assert not dest.exists()
            with package.open("r+b") as archive:
                archive.write(first)
            msg = install(True)
            assert b"Trying GitHub" in msg
            assert b"Name conflict" in msg and str(decoy_dir).encode() in msg
            app = dest / ("mxm" + ext)
            root = work / "private notes"
            for args, usage, rc in [
                (["--help"], b"Usage: mxm ", 0),
                (["update", "--help"], b"Usage: mxm update ", 0),
                (["update", "--not-an-option"], b"Usage: mxm update ", 2),
            ]:
                run = subprocess.run([app, *args], capture_output=True, env=env, timeout=30)
                output = run.stdout + run.stderr
                assert run.returncode == rc and usage in output and b"mxm-bin-" not in output, args
            def doctor():
                return json.loads(subprocess.check_output([app, "--root", root, "doctor", "--json"], env=env))
            diag = doctor()
            assert not root.exists() and diag["sync"]["state"] == "uninitialized"
            assert all(item["path"].startswith("$ROOT/") for item in diag["storage_roots"])
            own = diag["installation"]
            assert own["channel"] == "standalone" and Path(own["invocation_path"]).samefile(app)
            assert len(own["path_conflicts"]) == 1 and Path(own["path_conflicts"][0]).samefile(decoy), own
            assert Path(own["path_command"]).samefile(decoy)
            if WINDOWS:
                ps_script = decoy.with_suffix(".ps1")
                ps_script.write_text("throw 'foreign tool was run'", encoding="ascii")
                lookup = doctor()["installation"]
                assert Path(lookup["path_command"]).samefile(ps_script)
                assert len(lookup["path_conflicts"]) == 2
                ps_script.unlink()
            human = subprocess.check_output([app, "--root", root, "doctor"], env=env)
            assert "同名命令".encode() in human and str(decoy_dir).encode() in human
            if not WINDOWS:
                read_fd, write_fd = os.pipe()
                try:
                    os.write(write_fd, b"unused unlock input\n")
                    diag = json.loads(subprocess.check_output(
                        [app, "--root", root, "--unlock-fd", str(read_fd), "doctor", "--json"],
                        env=env, pass_fds=(read_fd,)))
                    assert diag["credentials"]["unlock_source"] == "fd"
                    os.close(write_fd)
                    write_fd = None
                    assert os.read(read_fd, 256) == b"unused unlock input\n"
                finally:
                    if write_fd is not None:
                        os.close(write_fd)
                    os.close(read_fd)
                assert not root.exists()
            subprocess.run([app, "--root", root, "new"], input=b"private sentinel", check=True, capture_output=True)
            local = doctor()
            assert local["healthy"] and local["sync"]["state"] == "local_only"
            assert "private sentinel" not in json.dumps(local) and str(root) not in str(local)
            shutil.copyfile(package, primary)
            package.rename(work / "github-offline")
            env["MXM_INSTALL_DIR"] = str(work / "mirror only")
            assert b"Trying GitHub" not in install(True)
            env["MXM_INSTALL_DIR"] = str(dest)
            assert install(False) and app.is_file() and decoy.read_bytes() == body.encode() and not marker.exists()
            if not WINDOWS:
                decoy.unlink()
                env["MXM_INSTALL_DIR"] = str(work / "second install")
                env.pop("MXM_NO_MODIFY_PATH")
                install(True)
                link = home / ".local/bin/mxm"
                assert link.samefile(Path(env["MXM_INSTALL_DIR"]) / "mxm")
                env["PATH"] = str(link.parent) + os.pathsep + env["PATH"]
                assert not json.loads(subprocess.check_output([link, "--root", root, "doctor", "--json"], env=env))["installation"]["path_conflicts"]
        finally:
            server.shutdown()
            thread.join()
    print("PASS installer pipeline, bad digest, collision, repeated installation and standalone diagnostics", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), Path(tmp))
