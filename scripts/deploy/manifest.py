"""Derive deployment identity and ordered migration hashes from reviewed source."""
from pathlib import Path
import re

from deploy.common import digest, identity, require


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
    names = [f"djhx-memo-{version}-{s}" for s in ["windows-x64-setup.exe", "windows-x64-setup.exe.sig", "android.apk", "linux-amd64.deb", "web.tar.gz"]]
    names += [f"djhx-memo-server-{version}-linux-amd64.tar.gz"]
    result = {"version": version, "tag": "v" + version, "commit": commit, "source_run": str(source_run),
              "files": {name: {"size": (assets / name).stat().st_size, "sha256": digest(assets / name)} for name in names},
              "server_migrations": migrations, "protocols": [2]}
    identity(result)
    return result
