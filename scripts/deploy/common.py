"""Bounded identity, JSON, archive and filesystem primitives for deployment."""
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import stat
import tarfile
import tempfile

VERSION = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
MAX_FILE = 512 * 1024 * 1024
MAX_BUNDLE = 2 * 1024 * 1024 * 1024


class DeployError(Exception):
    """Safe public error category; never wrap raw subprocess output."""
    def __init__(self, code):
        super().__init__(code)
        self.code = code


def require(condition, code):
    if not condition:
        raise DeployError(code)


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "DUPLICATE_JSON_KEY")
        result[key] = value
    return result


def loads(data, limit=65536):
    require(len(data) <= limit, "JSON_TOO_LARGE")
    try:
        return json.loads(data, object_pairs_hook=unique)
    except (ValueError, UnicodeError) as exc:
        raise DeployError("INVALID_JSON") from exc


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def sync_dir(path):
    if os.name == "posix":
        fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def atomic_bytes(path, data, mode=0o600):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    require(not path.is_symlink(), "SYMLINK_DESTINATION")
    fd, name = tempfile.mkstemp(prefix=".deploy-", dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            if os.name == "posix":
                os.fchmod(stream.fileno(), mode)
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(name, path)
        sync_dir(path.parent)
    finally:
        if os.path.exists(name):
            os.unlink(name)


def atomic_json(path, value):
    atomic_bytes(path, canonical(value) + b"\n")


def deployed_asset_names(version):
    """Original service, Web and native update inputs staged on the production host."""
    return {f"djhx-memo-{version}-{suffix}" for suffix in (
        "windows-x64-setup.exe", "windows-x64-setup.exe.sig", "android.apk",
        "linux-amd64.deb", "web.tar.gz",
    )} | {f"djhx-memo-server-{version}-linux-amd64.tar.gz"}


def release_asset_names(version):
    """Keep the issued pre-CLI manifest contract for recovery of existing tags."""
    require(isinstance(version, str) and re.fullmatch(VERSION, version), "INVALID_VERSION")
    names = deployed_asset_names(version)
    if tuple(map(int, version.split("."))) >= (0, 3, 3):
        for suffix in ("windows-x64.zip", "linux-x64.tar.gz"):
            package = f"mxm-{version}-{suffix}"
            names.update((package, package + ".sig"))
        names.update(("djhx-memo-linux-amd64.deb", "mxm-current.json", "install.ps1", "install.sh", "SHA256SUMS"))
    return names


def identity(manifest):
    require(isinstance(manifest, dict), "INVALID_MANIFEST")
    require(set(manifest) == {"version", "tag", "commit", "source_run", "files", "server_migrations", "protocols"}, "MANIFEST_FIELDS")
    version, commit = manifest["version"], manifest["commit"]
    require(isinstance(version, str) and re.fullmatch(VERSION, version), "INVALID_VERSION")
    require(isinstance(commit, str) and re.fullmatch(r"[a-f0-9]{40}", commit), "INVALID_COMMIT")
    require(manifest["tag"] == "v" + version, "TAG_MISMATCH")
    require(isinstance(manifest["source_run"], str) and re.fullmatch(r"[1-9][0-9]*", manifest["source_run"]), "INVALID_RUN")
    require(manifest["protocols"] == [2], "UNSUPPORTED_PROTOCOL")
    expected = release_asset_names(version)
    require(isinstance(manifest["files"], dict) and set(manifest["files"]) == expected, "INCOMPLETE_ASSETS")
    for item in manifest["files"].values():
        require(isinstance(item, dict) and set(item) == {"size", "sha256"}, "INVALID_ASSET")
        require(type(item["size"]) is int and 0 < item["size"] <= MAX_FILE, "INVALID_ASSET_SIZE")
        require(isinstance(item["sha256"], str) and re.fullmatch(r"[a-f0-9]{64}", item["sha256"]), "INVALID_ASSET_DIGEST")
    migrations = manifest["server_migrations"]
    require(isinstance(migrations, list) and 0 < len(migrations) < 1000, "INVALID_MIGRATIONS")
    for i, item in enumerate(migrations, 1):
        require(isinstance(item, dict) and set(item) == {"version", "sha256"} and type(item["version"]) is int and item["version"] == i, "INVALID_MIGRATIONS")
        require(isinstance(item["sha256"], str) and re.fullmatch(r"[a-f0-9]{64}", item["sha256"]), "INVALID_MIGRATIONS")
    return manifest["tag"] + "-" + commit


def check_publication_inventory(manifest, assets):
    """The draft exposes exactly the bound files, its marker and the frozen bundle."""
    expected = set(manifest["files"]) | {
        "deployment-manifest.json", "deployment-bundle-" + identity(manifest) + ".tar.gz",
    }
    require(isinstance(assets, list) and len(assets) == len(expected) and
            all(isinstance(item, dict) and isinstance(item.get("name"), str) and
                item.get("state") == "uploaded" and type(item.get("size")) is int and item["size"] > 0 for item in assets) and
            {item["name"] for item in assets} == expected, "RELEASE_INVENTORY_MISMATCH")


def valid_id(value):
    require(isinstance(value, str) and re.fullmatch("v" + VERSION + r"-[a-f0-9]{40}", value), "INVALID_RELEASE_ID")
    return value


def checked_file(path, expected):
    path = Path(path)
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and not path.is_symlink() and info.st_nlink == 1, "UNSAFE_ASSET")
    require(info.st_size == expected["size"] and digest(path) == expected["sha256"], "ASSET_MISMATCH")


def extract(archive_path, destination, max_size=MAX_BUNDLE):
    """Only regular files/directories into a new root-private tree; never links."""
    destination = Path(destination)
    require(not destination.exists(), "EXTRACTION_DESTINATION_EXISTS")
    with tarfile.open(archive_path, "r:gz") as archive:
        members = []
        seen = set()
        total = 0
        for member in archive:
            require(len(members) < 30000, "ARCHIVE_TOO_MANY_FILES")
            members.append(member)
            require(len(member.name) <= 4096, "ARCHIVE_NAME_TOO_LONG")
            p = PurePosixPath(member.name)
            require(not p.is_absolute() and p.parts and ".." not in p.parts and "\\" not in member.name and ":" not in member.name, "UNSAFE_ARCHIVE_PATH")
            name = p.as_posix()
            require(name not in seen and name != ".", "DUPLICATE_ARCHIVE_PATH")
            seen.add(name)
            require(member.isfile() or member.isdir(), "UNSAFE_ARCHIVE_TYPE")
            require(0 <= member.size <= MAX_FILE, "ARCHIVE_FILE_TOO_LARGE")
            total += member.size
            require(total <= max_size, "ARCHIVE_TOO_LARGE")
        destination.mkdir(mode=0o700)
        for member in members:
            p = destination.joinpath(*PurePosixPath(member.name).parts)
            p.parent.mkdir(parents=True, exist_ok=True)
            require(not any(parent.is_symlink() for parent in [p, *p.parents] if parent.is_relative_to(destination)), "ARCHIVE_PATH_CONFLICT")
            if member.isdir():
                p.mkdir(exist_ok=True)
            else:
                fd = os.open(p, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0), 0o600)
                with os.fdopen(fd, "wb") as out, archive.extractfile(member) as source:
                    while chunk := source.read(1024 * 1024):
                        out.write(chunk)
                    out.flush()
                    os.fsync(out.fileno())
        sync_dir(destination)


def public_tree(path):
    for p in [Path(path), *Path(path).rglob("*")]:
        require(not p.is_symlink(), "UNSAFE_TREE_LINK")
        p.chmod(0o755 if p.is_dir() else 0o644)


def copy_tree(source, destination):
    """Open every component via directory FDs; an app-owned tree cannot redirect root."""
    source, destination = Path(source), Path(destination)
    destination.mkdir(mode=0o755)
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    total = 0
    def visit(fd, target):
        nonlocal total
        for name in os.listdir(fd):
            require(name not in {".", ".."}, "UNSAFE_TREE_NAME")
            child = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)
            try:
                info = os.fstat(child)
                dest = target / name
                if stat.S_ISDIR(info.st_mode):
                    dest.mkdir(mode=0o755)
                    visit(child, dest)
                else:
                    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "UNSAFE_TREE_TYPE")
                    total += info.st_size
                    require(total <= MAX_BUNDLE, "TREE_TOO_LARGE")
                    with os.fdopen(os.dup(child), "rb") as src, dest.open("xb") as out:
                        while chunk := src.read(1024 * 1024):
                            out.write(chunk)
                        out.flush()
                        os.fsync(out.fileno())
                    dest.chmod(0o644)
            finally:
                os.close(child)
    fd = os.open(source, flags)
    try:
        visit(fd, destination)
    finally:
        os.close(fd)
    sync_dir(destination)
