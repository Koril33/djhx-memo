"""Run A11 against two locally signed native packages and signed negative-test catalogs."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import time
import zipfile


def exercise(packages, tmp):
    from image_workflow import png
    windows = os.name == "nt"
    suffix = "windows-x64.zip" if windows else "linux-x64.tar.gz"
    target = "windows" if windows else "linux"
    catalogs = packages / target
    manifest = json.loads((catalogs / "fixture.json").read_text())
    old, new = manifest["old"], manifest["new"]
    name = f"mxm-{new}-{suffix}"
    install, mirror, root = (tmp / n for n in ("installed cli", "mirror", "notes"))
    install.mkdir()
    mirror.mkdir()
    archive = packages / f"mxm-{old}-{suffix}"
    if windows:
        with zipfile.ZipFile(archive) as z:
            z.extractall(install)
    else:
        with tarfile.open(archive) as tar:
            tar.extractall(install, filter="data")
    launcher = install / ("mxm.exe" if windows else "mxm")
    pointer = install / "mxm-active"
    previous = pointer.read_bytes()
    old_program = install / ("mxm-bin-" + previous.decode().strip() + (".exe" if windows else ""))
    env = dict(os.environ, MXM_TEST_MIRROR=str(mirror))
    decoy_dir = tmp / "other"
    decoy_dir.mkdir()
    decoy = decoy_dir / launcher.name
    decoy.write_bytes(b"unrelated program")
    env["PATH"] = str(decoy_dir) + os.pathsep + env["PATH"]

    def call(*args, rc=0, body=None):
        result = subprocess.run([launcher, "--root", root, "--json", *args], input=body, capture_output=True, env=env, timeout=90)
        assert result.returncode == rc, (args, result.returncode, result.stderr[-180:])
        return json.loads(result.stdout)

    def select(key):
        shutil.copyfile(catalogs / (key + ".json"), mirror / "mxm-current.json")

    select("unavailable")
    assert call("update", "--check")["status"] == "unavailable"
    assert not call("storage", "overview")["registered"]
    select("valid")
    report = call("update", "--check")
    assert report["current"] == old and report["candidate"] == new and report["status"] == "available"
    assert pointer.read_bytes() == previous and not call("storage", "overview")["registered"]
    note = call("new", body=b"saved before update")["note_id"]
    photo = tmp / "sample.png"
    photo.write_bytes(png(37, 23))
    image = call("image", "add", note, str(photo))["image"]["digest"]
    content = call("show", note)["content"]
    status = call("status")

    def intact(expected):
        assert subprocess.check_output([launcher, "--version"]).decode().strip() == "mxm " + expected
        assert call("show", note)["content"] == content
        pic, = call("image", "list", note)["images"]
        assert pic["digest"] == image and pic["local"] == "available"
        now = call("status")
        assert (now["dataset_id"], now["space_id"]) == (status["dataset_id"], status["space_id"])
        assert decoy.read_bytes() == b"unrelated program"

    for catalog, error in (("unavailable", "UPDATE_REPLAY"), ("bad-feed", "UPDATE_SIGNATURE")):
        select(catalog)
        assert call("update", rc=1)["error"]["code"] == error
        intact(old)
    shutil.copyfile(packages / name, mirror / name)
    select("bad-package")
    assert call("update", rc=1)["error"]["code"] == "UPDATE_SIGNATURE"
    intact(old)
    select("wrong-arch")
    shutil.copyfile(catalogs / "other-arch.bin", mirror / name)
    assert call("update", rc=1)["error"]["code"] == "UPDATE_INCOMPATIBLE"
    intact(old)
    select("retry")
    if not windows and os.geteuid() != 0:
        install.chmod(0o555)
        try:
            assert call("update", rc=1)["error"]["code"] == "UPDATE_STORAGE"
            intact(old)
        finally:
            install.chmod(0o755)
    shutil.copyfile(packages / name, mirror / name)
    with (mirror / name).open("r+b") as f:
        f.truncate(1234)
    assert call("update", rc=1)["error"]["code"] == "UPDATE_PACKAGE"
    intact(old)
    shutil.copyfile(packages / name, mirror / name)
    before = set(install.iterdir())
    # Kill the executing payload during real staging, before the commit point.
    proc = subprocess.Popen([old_program, "--root", root, "update"], env=env, stdout=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + 45
        while not set(install.iterdir()) - before:
            assert proc.poll() is None and time.monotonic() < deadline
            time.sleep(.001)
        proc.kill()
        proc.wait(timeout=15)
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
    assert pointer.read_bytes() == previous
    intact(old)
    # Keep the old payload running with an open pipe during the real update.
    running = subprocess.Popen([launcher, "--root", root, "new"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
    try:
        assert call("update")["status"] == "updated"
    finally:
        out, _ = running.communicate(b"saved by the old running process", timeout=30)
    assert running.returncode == 0 and call("show", out.decode().strip())["content"] == "saved by the old running process"
    intact(new)
    exported = tmp / "after-update.zip"
    call("export", note, "--output", str(exported))
    with zipfile.ZipFile(exported) as z:
        assert any(hashlib.sha256(z.read(n)).hexdigest() == image for n in z.namelist())
    assert call("update", "--check")["status"] == "up_to_date" and pointer.read_bytes() != previous
    print(f"PASS {target} {old} -> {new}: wrong signatures, replay, wrong architecture, truncation, killed updater, running old process, note/image/dataset and PATH preserved")
    print("old_sha256", hashlib.file_digest(archive.open("rb"), "sha256").hexdigest())
    print("new_sha256", hashlib.file_digest((packages / name).open("rb"), "sha256").hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("packages", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="mxm-phase5-") as tmp:
        exercise(args.packages.resolve(), Path(tmp))
