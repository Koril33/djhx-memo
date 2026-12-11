#!/usr/bin/env python3
"""Package Web assets or verify embedded release identities; never publish/deploy.

Verification invokes platform tools on CI-built artifacts only. JSON source and
metadata use Python's standard library; existing platform SDKs remain required.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys
import tarfile

ROOT = Path(__file__).resolve().parent.parent


def run(*command):
    return subprocess.check_output(command, text=True, encoding="utf-8").strip()


def metadata(commit):
    release = json.loads((ROOT / "config/release.json").read_text(encoding="utf-8"))
    version, code = release["version"], release["android_version_code"]
    if not isinstance(version, str) or not re.fullmatch(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)", version):
        raise ValueError("expected stable release version in config/release.json")
    if type(code) is not int or not 1 <= code <= 2100000000:
        raise ValueError("invalid Android release code")
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError("expected full source commit")
    return {"version": release["version"], "commit": commit,
            "android_version_code": release["android_version_code"]}


def archive_members(archive):
    members = {}
    for member in archive.getmembers():
        path = PurePosixPath(member.name)
        if (path.is_absolute() or ".." in path.parts or "\\" in member.name
                or not (member.isfile() or member.isdir())):
            raise ValueError("unsafe or unsupported archive member")
        if member.name in members:
            raise ValueError("duplicate archive member")
        members[member.name] = member
    return members


def package_web(directory, output, expected):
    directory = directory.resolve()
    if not (directory / "index.html").is_file() or not (directory / "THIRD_PARTY_NPM_NOTICES.txt").is_file():
        raise ValueError("Web build must include index.html and license notices")
    if any(path.is_symlink() for path in directory.rglob("*")):
        raise ValueError("Web package cannot contain symlinks")
    # Metadata is added to build output only, never to source or deployed assets.
    (directory / "release.json").write_text(
        json.dumps({"version": expected["version"], "commit": expected["commit"]}, indent=2) + "\n",
        encoding="utf-8")
    output.mkdir(parents=True, exist_ok=True)
    path = output / f"djhx-memo-{expected['version']}-web.tar.gz"
    with tarfile.open(path, "x:gz") as archive:
        for file in sorted(directory.rglob("*")):
            if file.is_file():
                archive.add(file, arcname=file.relative_to(directory).as_posix(), recursive=False)
    verify("web", path, expected)
    print(path)


def check_deb_members(archive):
    required = {
        "usr/bin/djhx-memo": True,
        "usr/libexec/djhx-memo/install-deb": True,
        "usr/libexec/djhx-memo/check-apt-plan": True,
        "usr/share/polkit-1/actions/site.djhx.memo.install-deb.policy": False,
    }
    directories = {str(parent) for name in required for parent in PurePosixPath(name).parents}
    seen = set()
    for entry in archive:
        path = PurePosixPath(entry.name)
        if path.is_absolute() or ".." in path.parts:
            raise ValueError("unsafe DEB member path")
        name = str(path)
        if name not in required and name not in directories:
            continue
        if name in seen:
            raise ValueError(f"duplicate DEB component: {name}")
        seen.add(name)
        directory = name in directories
        if ((directory and not entry.isdir()) or (not directory and not entry.isfile())
                or entry.uid != 0 or entry.gid != 0 or entry.mode & 0o7022
                or not entry.mode & 0o004
                or ((directory or required[name]) and entry.mode & 0o111 != 0o111)):
            raise ValueError(f"unsafe DEB component: {name}")
    if required.keys() - seen:
        raise ValueError("incomplete DEB updater components")


def verify_deb_components(path):
    with subprocess.Popen(["dpkg-deb", "--fsys-tarfile", str(path)], stdout=subprocess.PIPE) as proc:
        try:
            with tarfile.open(fileobj=proc.stdout, mode="r|") as archive:
                check_deb_members(archive)
        finally:
            proc.stdout.close()
        if proc.wait():
            raise ValueError("invalid DEB updater archive")


def verify(kind, path, expected, build_tools=None, binary=None):
    version, commit = expected["version"], expected["commit"]
    suffix = {"web": "web.tar.gz", "server": "linux-amd64.tar.gz",
              "linux": "linux-amd64.deb", "windows": "windows-x64-setup.exe",
              "android": "android.apk"}[kind]
    prefix = "djhx-memo-server" if kind == "server" else "djhx-memo"
    if path.name != f"{prefix}-{version}-{suffix}" or not path.is_file():
        raise ValueError("missing artifact or unexpected release filename")
    if kind in {"web", "server"}:
        with tarfile.open(path, "r:gz") as archive:
            members = archive_members(archive)
            if kind == "web":
                if not {"index.html", "release.json", "THIRD_PARTY_NPM_NOTICES.txt"} <= members.keys():
                    raise ValueError("incomplete Web archive")
                value = json.load(archive.extractfile(members["release.json"]))
                if value != {"version": version, "commit": commit}:
                    raise ValueError("Web embedded release metadata mismatch")
            else:
                base = f"djhx-memo-server-{version}-linux-amd64"
                name = base + "/BUILD.txt"
                if name not in members:
                    raise ValueError("server archive lacks BUILD.txt")
                value = archive.extractfile(members[name]).read().decode("utf-8")
                if value != f"version={version}\nsource_commit={commit}\n":
                    raise ValueError("server BUILD.txt mismatch")
                name = base + "/memo-server-linux-amd64"
                if name not in members or binary is None:
                    raise ValueError("server archive lacks executable or --binary")
                with archive.extractfile(members[name]) as packaged, binary.open("rb") as built:
                    if hashlib.file_digest(packaged, "sha256").digest() != hashlib.file_digest(built, "sha256").digest():
                        raise ValueError("server packaged executable differs from checked binary")
        if kind == "server":
            if binary is None or run(str(binary.resolve()), "version") != f"djhx-memo-server {version} ({commit})":
                raise ValueError("server executable version mismatch")
    elif kind == "linux":
        for field, value in [("Package", "djhx-memo"), ("Version", version), ("Architecture", "amd64")]:
            if run("dpkg-deb", "--field", str(path), field) != value:
                raise ValueError(f"DEB embedded {field} mismatch")
        verify_deb_components(path)
    elif kind == "windows":
        # Path is data in an environment variable, never PowerShell source.
        code = ("$v=(Get-Item -LiteralPath $env:DJHX_RELEASE_ARTIFACT_PATH).VersionInfo; "
                "[ordered]@{file=$v.FileVersion;product=$v.ProductVersion;"
                "file_parts=@($v.FileMajorPart,$v.FileMinorPart,$v.FileBuildPart,$v.FilePrivatePart);"
                "product_parts=@($v.ProductMajorPart,$v.ProductMinorPart,$v.ProductBuildPart,$v.ProductPrivatePart)}"
                " | ConvertTo-Json -Compress")
        values = json.loads(subprocess.check_output(
            ["pwsh", "-NoProfile", "-Command", code], text=True, encoding="utf-8",
            env={**os.environ, "DJHX_RELEASE_ARTIFACT_PATH": str(path.resolve())}))
        # NSIS VERSION text is SemVer; VERSIONWITHBUILD fixed fields have four parts.
        # Match both independently rather than assuming FileVersion renders fixed fields.
        parts = [int(part) for part in version.split(".")] + [0]
        if (values.get("file") not in {version, version + ".0"}
                or values.get("product") not in {version, version + ".0"}
                or values.get("file_parts") != parts or values.get("product_parts") != parts):
            raise ValueError("Windows installer textual/fixed file/product version mismatch")
        print("Windows version metadata: " + json.dumps(values, sort_keys=True))
    elif kind == "android":
        if build_tools is None:
            raise ValueError("Android verification requires --build-tools")
        text = run(str(build_tools / "aapt"), "dump", "badging", str(path))
        match = re.search(r"^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'", text, re.MULTILINE)
        if not match or match.groups() != ("site.djhx.memo", str(expected["android_version_code"]), version):
            raise ValueError("APK application ID/versionName/versionCode mismatch")
        run(str(build_tools / "apksigner"), "verify", str(path))
    print(f"PASS {kind}: {path.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("package-web")
    command.add_argument("--directory", required=True, type=Path)
    command.add_argument("--output", required=True, type=Path)
    command.add_argument("--commit", required=True)
    command = commands.add_parser("verify")
    command.add_argument("--kind", required=True, choices=["web", "server", "linux", "windows", "android"])
    command.add_argument("--path", required=True, type=Path)
    command.add_argument("--commit", required=True)
    command.add_argument("--build-tools", type=Path)
    command.add_argument("--binary", type=Path)
    args = parser.parse_args()
    try:
        expected = metadata(args.commit)
        if args.command == "package-web":
            package_web(args.directory, args.output, expected)
        else:
            verify(args.kind, args.path, expected, args.build_tools, args.binary)
    except (ValueError, OSError, KeyError, tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"Release artifact check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
