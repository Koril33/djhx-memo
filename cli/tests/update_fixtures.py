"""Create disposable signing identities and offline catalogs for update_workflow.py."""
import argparse
import base64
from datetime import datetime, timedelta, timezone
import hashlib
import json
from pathlib import Path
import secrets
import io
import struct
import tarfile
import zipfile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey


def b64(data):
    return base64.b64encode(data).decode()


def identity(folder, purpose):
    return Ed25519PrivateKey.from_private_bytes((folder / (purpose + ".key")).read_bytes())


def key_id(key):
    return hashlib.sha256(key.public_key().public_bytes_raw()).digest()[:8]


def public(key):
    return b64(("untrusted comment: CLI test fixture\n" +
                b64(b"Ed" + key_id(key) + key.public_key().public_bytes_raw()) + "\n").encode())


def sign(data, key):
    signature = key.sign(hashlib.blake2b(data).digest())
    comment = b"CLI acceptance fixture"
    return ("untrusted comment: CLI test fixture\n" + b64(b"ED" + key_id(key) + signature) +
            "\ntrusted comment: " + comment.decode() + "\n" + b64(key.sign(signature + comment)) + "\n")


def init(folder):
    folder.mkdir(mode=0o700, parents=True, exist_ok=False)
    trust = {"feed": "https://memo.djhx.site/updates/stable/current.json"}
    for purpose, field in (("catalog", "catalog_keys"), ("asset", "package_keys")):
        p = folder / (purpose + ".key")
        p.touch(mode=0o600, exist_ok=False)
        p.write_bytes(secrets.token_bytes(32))
        trust[field] = {"qa": public(identity(folder, purpose))}
    (folder / "update-trust.json").write_text(json.dumps(trust))


def other_arch(archive, output, windows):
    if windows:
        with zipfile.ZipFile(archive) as z:
            members = {n: z.read(n) for n in z.namelist()}
    else:
        with tarfile.open(archive) as tar:
            members = {e.name: tar.extractfile(e).read() for e in tar}
    old = members["mxm-active"].decode().strip()
    ext = ".exe" if windows else ""
    exe = bytearray(members.pop("mxm-bin-" + old + ext))
    if windows:
        offset, = struct.unpack_from("<I", exe, 60)
        struct.pack_into("<H", exe, offset + 4, 0xaa64)
    else:
        struct.pack_into("<H", exe, 18, 183)
    new = hashlib.sha256(exe).hexdigest()
    members["mxm-active"] = (new + "\n").encode()
    members["mxm-bin-" + new + ext] = bytes(exe)
    if windows:
        with zipfile.ZipFile(output, "w", zipfile.ZIP_STORED) as z:
            for name, data in members.items():
                z.writestr(name, data)
    else:
        with tarfile.open(output, "w:gz") as tar:
            for name, data in members.items():
                info = tarfile.TarInfo(name)
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))


def generate(folder, packages, old, new):
    catalog_key, asset_key = (identity(folder, p) for p in ("catalog", "asset"))
    now = datetime.now(timezone.utc)
    for platform, target, suffix in (("windows", "windows-x86_64-zip", "windows-x64.zip"),
                                     ("linux", "linux-x86_64-tar-gz", "linux-x64.tar.gz")):
        name = f"mxm-{new}-{suffix}"
        data = (packages / name).read_bytes()
        release = dict(version=new, tag="v"+new, commit="a"*40, notes="isolated candidate",
                       url=f"https://github.com/Koril33/djhx-memo/releases/download/v{new}/{name}",
                       size=len(data), sha256=hashlib.sha256(data).hexdigest(), signature=b64(sign(data, asset_key).encode()),
                       package_key_id="qa", protocols=[2], schema_min=3, schema_max=3, min_updater=1, android=None)
        out = packages / platform
        out.mkdir(exist_ok=True)
        (out / "fixture.json").write_text(json.dumps(dict(old=old, new=new)))
        other_arch(packages / name, out / "other-arch.bin", platform == "windows")
        for key, seq in (("unavailable", 1), ("valid", 2), ("bad-feed", 3), ("bad-package", 3), ("wrong-arch", 4), ("retry", 5)):
            item = dict(release)
            if key == "wrong-arch":
                blob = (out / "other-arch.bin").read_bytes()
                item.update(size=len(blob), sha256=hashlib.sha256(blob).hexdigest(),
                            signature=b64(sign(blob, asset_key).encode()))
            if key == "bad-package":
                item["signature"] = b64(sign(b"other package", asset_key).encode())
            payload = json.dumps(dict(schema_version=1, application_id="site.djhx.memo.cli", channel="stable",
                                      issued_at=now.isoformat(), expires_at=(now+timedelta(days=2)).isoformat(),
                                      sequence=str(seq), targets={} if key == "unavailable" else {target: item})).encode()
            sig = sign(payload + (b"X" if key == "bad-feed" else b""), catalog_key)
            (out / (key+".json")).write_text(json.dumps(dict(envelope_version=1, key_id="qa", payload_base64=b64(payload), signature=sig)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("init").add_argument("keys", type=Path)
    g = sub.add_parser("generate")
    g.add_argument("keys", type=Path)
    g.add_argument("packages", type=Path)
    g.add_argument("old")
    g.add_argument("new")
    args = parser.parse_args()
    if args.command == "init":
        init(args.keys)
    else:
        generate(args.keys, args.packages, args.old, args.new)
