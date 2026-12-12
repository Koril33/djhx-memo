"""Exercise backup verification and archive replacement against disposable CLI roots."""
import hashlib
import json
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import zipfile

from image_workflow import png


def exercise(exe, work):
    source, fresh, target = work / "source", work / "fresh", work / "target"
    target.mkdir()
    password = secrets.token_urlsafe(24)

    def cli(*args, root=source, body="", rc=0):
        proc = subprocess.run([exe, "--root", root, "--json", *args], input=body.encode(),
                              capture_output=True, timeout=120)
        assert password.encode() not in proc.stdout + proc.stderr
        row = json.loads(proc.stdout)
        assert proc.returncode == rc, (args[0], proc.returncode, row.get("error"))
        return row

    assert not cli("storage", "overview", root=fresh)["registered"] and not fresh.exists()
    unknown = cli("storage", "activate", "00000000-0000-4000-8000-000000000001", "--yes", root=fresh, rc=1)
    assert unknown["error"]["code"] == "DATASET_NOT_REGISTERED" and not fresh.exists()
    note = cli("new", body="local image draft")["note_id"]
    image = work / "sample.png"
    image.write_bytes(png(37, 23))
    digest = cli("image", "add", note, image)["image"]["digest"]
    original = cli("status")
    plain, second, locked = (work / name for name in ("first.zip", "second.zip", "archive.age"))
    assert cli("backup", "create", "--output", plain)["completeness"] == "complete"
    cli("backup", "create", "--output", plain, rc=1)
    create = cli("backup", "create", "--output", locked, "--encrypt", "--passphrase-stdin", body=password)
    assert create["encrypted"] and locked.read_bytes().startswith(b"age-encryption.org/v1")
    assert b"local image draft" not in locked.read_bytes()
    check = cli("backup", "verify", locked, "--passphrase-stdin", root=fresh, body=password)
    assert check["backup_id"] == create["backup_id"]
    preview = cli("backup", "restore", locked, "--target", target, "--expect-sha256", check["archive_sha256"],
                  "--passphrase-stdin", root=fresh, body=password)
    commit = ["--target", target, "--confirm", preview["confirmation"]]
    for changes in (["--target", source], ["--target", target, "--no-activate"]):
        failed = cli("backup", "restore", locked, *changes, "--confirm", preview["confirmation"],
                     "--passphrase-stdin", root=fresh, body=password, rc=1)
        assert failed["error"]["code"] == "RESTORE_PLAN_CHANGED"
    held = work / "previous parent"
    target.rename(held)
    target.mkdir()
    failed = cli("backup", "restore", locked, *commit, "--passphrase-stdin", root=fresh, body=password, rc=1)
    assert failed["error"]["code"] == "RESTORE_PLAN_CHANGED" and not fresh.exists()
    target.rmdir()
    held.rename(target)
    for args in (["verify", locked], ["restore", locked, *commit]):
        failed = cli("backup", *args, "--passphrase-stdin", root=fresh, body="wrong-valid-length", rc=1)
        assert failed["error"]["code"] == "STORAGE_AUTH_FAILED"
    assert not fresh.exists() and not list(target.iterdir())
    tampered = work / "damaged.zip"
    with zipfile.ZipFile(plain) as src, zipfile.ZipFile(tampered, "w") as dst:
        changed = False
        for entry in src.infolist():
            data = src.read(entry)
            if "/attachments/blob-" in entry.filename:
                changed = True
                data = bytes([data[0] ^ 1]) + data[1:]
            dst.writestr(entry, data)
        assert changed
    for args in (["verify", tampered], ["restore", tampered, *commit]):
        failed = cli("backup", *args, root=fresh, rc=1)
        assert failed["error"]["code"] == "STORAGE_CORRUPT_ARCHIVE", failed["error"]
    assert not fresh.exists() and not list(target.iterdir())

    cli("append", note, body=" second snapshot")
    cli("backup", "create", "--output", second)
    chosen = work / "chosen.zip"
    shutil.copyfile(plain, chosen)
    report = cli("backup", "verify", chosen, root=fresh)
    sha = report["archive_sha256"]
    assert sha == hashlib.sha256(plain.read_bytes()).hexdigest()
    preview = cli("backup", "restore", chosen, "--target", target, root=fresh)
    assert not preview["restored"] and preview["archive_sha256"] == sha
    shutil.copyfile(second, chosen)
    failed = cli("backup", "restore", chosen, "--target", target, "--expect-sha256", sha, "--confirm", preview["confirmation"], root=fresh, rc=1)
    assert failed["error"]["code"] == "BACKUP_SNAPSHOT_CHANGED"
    assert not fresh.exists() and not list(target.iterdir())
    restored = cli("backup", "restore", locked, *commit, "--passphrase-stdin", root=fresh, body=password)
    now = cli("status", root=fresh)
    assert now["dataset_id"] == restored["restored_dataset_id"] != original["dataset_id"]
    assert now["space_id"] != original["space_id"]
    assert "second snapshot" not in cli("show", note, root=fresh)["content"]
    assert cli("image", "list", note, root=fresh)["images"][0]["digest"] == digest
    assert cli("image", "list", note, root=fresh)["images"][0]["local"] == "available"
    choices = cli("storage", "overview", root=fresh)["datasets"]
    previous, = [d["dataset_id"] for d in choices if not d["active"]]
    out = cli("backup", "restore", plain, "--target", now["data_location"], root=fresh, rc=1)
    assert out["error"]["code"] == "STORAGE_PATH_UNSAFE"
    old_plan = cli("backup", "restore", plain, "--target", target, root=fresh)
    cli("storage", "activate", previous, "--yes", root=fresh)
    assert cli("status", root=fresh)["dataset_id"] == previous
    stale = cli("backup", "restore", plain, "--target", target, "--confirm", old_plan["confirmation"], root=fresh, rc=1)
    assert stale["error"]["code"] == "RESTORE_PLAN_CHANGED"
    cli("storage", "activate", now["dataset_id"], "--yes", root=fresh)
    print("PASS encrypted restore, wrong password, damaged attachment, valid swapped archive refused, original datasets retained", flush=True)

    # A renderable reference without local bytes must require consent twice.
    cli("new", body="![absent](djhx:attachment/sha256/" + "f" * 64 + ")")
    partial = work / "incomplete.zip"
    failed = cli("backup", "create", "--output", partial, rc=1)
    assert failed["error"]["code"] == "STORAGE_INCOMPLETE" and not partial.exists()
    assert cli("backup", "create", "--output", partial, "--allow-incomplete")["completeness"] == "incomplete"
    report = cli("backup", "verify", partial)
    opts = ["--target", target, "--no-activate"]
    strict = cli("backup", "restore", partial, *opts)
    allowed = cli("backup", "restore", partial, *opts, "--allow-incomplete")
    assert cli("backup", "restore", partial, *opts, "--confirm", strict["confirmation"], rc=1)["error"]["code"] == "STORAGE_INCOMPLETE"
    inactive = cli("backup", "restore", partial, *opts, "--allow-incomplete", "--confirm", allowed["confirmation"])
    assert not inactive["activate"] and cli("status")["dataset_id"] == original["dataset_id"]
    print("PASS missing attachment, explicit incomplete backup and non-activating restore", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mxm backup ") as tmp:
        exercise(Path(sys.argv[1]).resolve(), Path(sys.argv[2]) if len(sys.argv) > 2 else Path(tmp))
