"""Run the phase 3 offline image and missing-export contract on a disposable dataset."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import zipfile
import zlib


def png(width, height):
    def chunk(kind, payload):
        return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload))

    header = struct.pack(">2I5B", width, height, 8, 2, 0, 0, 0)
    pixels = (b"\0" + bytes([10, 140, 25]) * width) * height
    return bytes.fromhex("89504e470d0a1a0a") + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b"")


def exercise(exe, folder):
    def cli(*args, text="", rc=0):
        proc = subprocess.run([exe, "--root", folder, "--json", *args], input=text.encode(), capture_output=True, timeout=30)
        assert proc.returncode == rc, (args[0], proc.returncode, proc.stdout)
        return json.loads(proc.stdout)

    picture = folder / "示例 图.png"
    picture.write_bytes(png(37, 23))
    nid = cli("new", text="图片说明")["note_id"]
    cli("image", "add", nid, picture, "--start", "1", "--end", "1", rc=1)
    cli("image", "add", nid, picture, "--expected-generation", "8", rc=1)
    assert cli("show", nid)["content"] == "图片说明"
    result = cli("image", "add", nid, picture, "--expected-generation", "1")
    digest = result["image"]["digest"]
    note = cli("show", nid)
    assert result["generation"] == "2" and result["image"]["state"] == "local_only"
    image = cli("image", "list", nid)["images"][0]
    assert image["digest"] == digest and image["local"] == "available"
    assert cli("image", "usage")["local_bytes"] > 0
    archive = folder / "complete.zip"
    cli("export", nid, "--output", archive)
    with zipfile.ZipFile(archive) as z:
        path = "attachments/" + digest + ".png"
        assert hashlib.sha256(z.read(path)).hexdigest() == digest
        assert path.encode() in z.read(next(n for n in z.namelist() if n.endswith(".md")))

    # Simulate an unavailable reference without damaging any underlying data.
    absent = "f" * 64
    missing = ["sha256:" + absent]
    text = note["content"] + "\n\n![缺图](djhx:attachment/sha256/" + absent + ")"
    cli("edit", nid, text=text)
    assert cli("image", "list", nid)["images"][1]["local"] == "missing"
    for target_args in ([nid], []):
        target = folder / "blocked.zip"
        failed = cli("export", *target_args, "--output", target, rc=1)
        assert failed["error"]["code"] == "EXPORT_INCOMPLETE" and failed["missing"] == missing
        assert not failed["over_budget"] and not target.exists()
    existing = archive.read_bytes()
    cli("export", nid, "--output", archive, rc=1)
    assert archive.read_bytes() == existing
    text_zip = folder / "text.zip"
    report = cli("export", nid, "--text-only", "--output", text_zip)
    assert report["missing"] == missing and report["omitted"] == ["sha256:" + digest]
    with zipfile.ZipFile(text_zip) as z:
        assert not any(n.startswith("attachments/") for n in z.namelist())
        assert z.read(next(n for n in z.namelist() if n.endswith(".md"))).decode() == text
        assert json.loads(z.read("manifest.json"))["missing_attachments"][0]["digest"] == missing[0]
    assert cli("show", nid)["content"] == text
    print("PASS local image, verified ZIP, missing digest, intact destination, explicit text-only archive")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mxm image ") as tmp:
        exercise(Path(sys.argv[1]).resolve(), Path(tmp))
