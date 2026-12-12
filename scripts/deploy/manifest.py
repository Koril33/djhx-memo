"""Derive deployment identity and ordered migration hashes from reviewed source."""
from pathlib import Path
import re

from deploy.common import MAX_FILE, digest, identity, release_asset_names, require


def release_files(assets, version):
    files = {}
    for name in sorted(release_asset_names(version)):
        path = assets / name
        require(path.is_file() and not path.is_symlink(), "INCOMPLETE_ASSETS")
        size = path.stat().st_size
        limit = 16384 if name == "SHA256SUMS" else MAX_FILE
        require(0 < size <= limit, "INVALID_ASSET_SIZE")
        files[name] = {"size": size, "sha256": digest(path)}
    if "SHA256SUMS" in files:
        require(files["djhx-memo-linux-amd64.deb"] == files[f"djhx-memo-{version}-linux-amd64.deb"], "DEB_ALIAS_MISMATCH")
        expected = {f"{item['sha256']}  {name}".encode("ascii") for name, item in files.items() if name != "SHA256SUMS"}
        lines = (assets / "SHA256SUMS").read_bytes().splitlines()
        require(len(lines) == len(expected) and set(lines) == expected, "RELEASE_CHECKSUMS_MISMATCH")
    return files


def build(root, assets, commit, source_run):
    import json
    root, assets = Path(root), Path(assets)
    version = json.loads((root / "config/release.json").read_text(encoding="utf-8"))["version"]
    text = (root / "server/store.go").read_text(encoding="utf-8")
    match = re.search(r'var migrationNames = \[\.\.\.\]string\{([^}]+)\}', text)
    require(match, "MIGRATION_LIST_NOT_FOUND")
    migrations = []
    for i, name in enumerate(re.findall(r'"(migrations/[^"\\]+\.sql)"', match[1]), 1):
        migrations.append({"version": i, "sha256": digest(root / "server" / name)})
    result = {"version": version, "tag": "v" + version, "commit": commit, "source_run": str(source_run),
              "files": release_files(assets, version),
              "server_migrations": migrations, "protocols": [2]}
    identity(result)
    return result
