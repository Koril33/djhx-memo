#!/usr/bin/env python3
"""Package the two native binaries and their locked-dependency notices for this host."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import os
import struct
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def x64(binary, windows):
    if windows:
        if binary[:2] != b"MZ":
            return False
        offset, = struct.unpack_from("<I", binary, 60)
        return binary[offset:offset + 6] == b"PE\0\0\x64\x86"
    return binary.startswith(b"\x7fELF\x02\x01") and binary[18:20] == b"\x3e\0"


def build(bindir, output):
    version = json.loads((ROOT / "config/release.json").read_text())["version"]
    windows = os.name == "nt"
    ext = ".exe" if windows else ""
    engine = bindir / ("mxm" + ext)
    engine_bytes = engine.read_bytes()
    launcher = (bindir / ("mxm-launcher" + ext)).read_bytes()
    if not all(x64(b, windows) for b in (engine_bytes, launcher)):
        raise ValueError("both binaries must be native x86_64")
    if subprocess.check_output([engine.resolve(), "--version"]).decode().strip() != "mxm " + version:
        raise ValueError("CLI version differs from config/release.json")
    digest = hashlib.sha256(engine_bytes).hexdigest()
    suffix = "windows-x64.zip" if windows else "linux-x64.tar.gz"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        notices = Path(tmp) / "notices"
        subprocess.run([sys.executable, ROOT / "scripts/cargo-notices.py", ROOT / "cli/Cargo.toml", notices], check=True)
        members = {
            "mxm" + ext: (launcher, 0o755),
            "mxm-bin-" + digest + ext: (engine_bytes, 0o755),
            "mxm-active": ((digest + "\n").encode(), 0o644),
            "LICENSE": ((ROOT / "LICENSE").read_bytes(), 0o644),
            "THIRD_PARTY_NOTICES.txt": (notices.read_bytes(), 0o644),
        }
        archive = Path(tmp) / f"mxm-{version}-{suffix}"
        if windows:
            with zipfile.ZipFile(archive, "x", zipfile.ZIP_STORED) as z:
                for name, (data, _) in members.items():
                    z.writestr(name, data)
        else:
            with tarfile.open(archive, "x:gz") as tar:
                for name, (data, mode) in members.items():
                    info = tarfile.TarInfo(name)
                    info.size, info.mode = len(data), mode
                    tar.addfile(info, io.BytesIO(data))
        os.link(archive, output / archive.name)
        print(output / archive.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", required=True, type=Path)
    parser.add_argument("--output-dir", required=True, type=Path)
    args = parser.parse_args()
    build(args.bin_dir, args.output_dir)
