#!/usr/bin/env python3
"""Prepare and independently verify a CLI catalog for the immutable release assets."""
import argparse
import base64
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def write_installers(payload, assets):
    """Render the bootstrap pins from the same payload verified with both release archives."""
    for target, script in (("windows-x86_64-zip", "install.ps1"), ("linux-x86_64-tar-gz", "install.sh")):
        item = payload["targets"][target]
        version = item["version"]
        suffix = "windows-x64.zip" if script.endswith(".ps1") else "linux-x64.tar.gz"
        url = f"https://github.com/Koril33/djhx-memo/releases/download/v{version}/mxm-{version}-{suffix}"
        if (not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) or item["url"] != url
                or not re.fullmatch("[0-9a-f]{64}", item["sha256"])
                or type(item["size"]) is not int or item["size"] <= 0):
            raise ValueError("invalid installer release pins")
        template = (ROOT / "cli/install" / (script + ".in")).read_text(encoding="ascii")
        mirror = f"https://memo.djhx.site/downloads/releases/v{version}/mxm-{version}-{suffix}"
        for key, value in (("VERSION", version), ("MIRROR_URL", mirror), ("ARCHIVE_URL", url),
                           ("SIZE", str(item["size"])), ("SHA256", item["sha256"])):
            template = template.replace(f"@{key}@", value)
        with (assets / script).open("xb") as out:
            out.write(template.encode("ascii"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", required=True, type=Path)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--sequence", required=True, type=int)
    args = parser.parse_args()
    if not re.fullmatch("[0-9a-f]{40}", args.commit) or not 0 < args.sequence < 2**64:
        parser.error("expected a source commit and positive sequence")
    assets = args.assets.resolve()
    version = json.loads((ROOT / "config/release.json").read_text())["version"]
    trust = json.loads((ROOT / "config/update-trust.json").read_text())
    targets = {}
    for target, suffix in (("windows-x86_64-zip", "windows-x64.zip"),
                           ("linux-x86_64-tar-gz", "linux-x64.tar.gz")):
        name = f"mxm-{version}-{suffix}"
        targets[target] = dict(version=version, commit=args.commit, file=str(assets / name),
                               url=f"https://github.com/Koril33/djhx-memo/releases/download/v{version}/{name}",
                               signature_file=str(assets / (name + ".sig")),
                               package_key_id=next(iter(trust["package_keys"])))
    with tempfile.TemporaryDirectory() as tmp:
        manifest = Path(tmp) / "manifest.json"
        manifest.write_text(json.dumps(dict(sequence=str(args.sequence), targets=targets)))
        subprocess.run([sys.executable, ROOT / "scripts/prepare-update-catalog.py", manifest,
                        "--cli", "--output", tmp], check=True)
        catalog = (Path(tmp) / "current.json").read_bytes()
        write_installers(json.loads(base64.b64decode(json.loads(catalog)["payload_base64"])), assets)
        with (assets / "mxm-current.json").open("xb") as out:
            out.write(catalog)


if __name__ == "__main__":
    main()
