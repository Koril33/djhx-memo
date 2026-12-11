#!/usr/bin/env python3
"""Read locally downloaded release assets without installing or executing them."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile


def run(*args):
    return subprocess.check_output(args, stderr=subprocess.PIPE, timeout=60)


def check(folder, tag, commit, version, code, build_tools):
    expected = {
        f'djhx-memo-{version}-android.apk',
        f'djhx-memo-{version}-linux-amd64.deb',
        f'djhx-memo-{version}-windows-x64-setup.exe',
    }
    sums = {}
    for line in (folder / 'SHA256SUMS').read_text(encoding='utf-8-sig').splitlines():
        match = re.fullmatch(r'([a-fA-F0-9]{64}) [ *](.+)', line)
        if not match or match[2] not in expected:
            continue
        if match[2] in sums:
            raise ValueError(f'Duplicate checksum: {match[2]}')
        sums[match[2]] = match[1].lower()
    if sums.keys() != expected:
        raise ValueError(f'Missing checksum for {expected - sums.keys()}')
    for name, sha in sums.items():
        with (folder / name).open('rb') as asset:
            if hashlib.file_digest(asset, 'sha256').hexdigest() != sha:
                raise ValueError(f'Checksum mismatch: {name}')
    apk = folder / f'djhx-memo-{version}-android.apk'
    cert = run(str(build_tools / 'apksigner.bat'), 'verify', '--print-certs', str(apk)).decode()
    certs = sorted(re.findall(r'certificate SHA-256 digest: ([a-f0-9]{64})', cert))
    apk_info = run(str(build_tools / 'aapt.exe'), 'dump', 'badging', str(apk)).decode('utf-8', 'replace')
    package = re.search(r"^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'", apk_info, re.M)
    abi = re.search(r'^native-code: (.*)$', apk_info, re.M)
    abis = re.findall(r"'([^']+)'", abi[1]) if abi else []
    application_id = 'site.djhx.memo' if tuple(map(int, version.split('.'))) >= (0, 3, 0) else 'app.djhx.memo'
    if not certs or not package or package.groups() != (application_id, code, version) or not {'x86_64', 'arm64-v8a'} <= set(abis):
        raise ValueError(f'Android identity mismatch: {apk.name}')
    deb = folder / f'djhx-memo-{version}-linux-amd64.deb'
    members = run('tar.exe', '-tf', str(deb)).decode().splitlines()
    control_names = [name for name in members if re.fullmatch(r'control\.tar(?:\.(?:gz|xz|bz2))?', name)]
    if len(control_names) != 1:
        raise ValueError('Unsupported or ambiguous DEB control archive; check with dpkg-deb')
    raw_control = run('tar.exe', '-xOf', str(deb), control_names[0])
    with tarfile.open(fileobj=io.BytesIO(raw_control), mode='r:*') as tar:
        item = next(item for item in tar if item.isfile() and item.name in ('control', './control'))
        values = dict(re.findall(r'^(Package|Version|Architecture):\s*(.+)$', tar.extractfile(item).read().decode(), re.M))
    if values != {'Package': 'djhx-memo', 'Version': version, 'Architecture': 'amd64'}:
        raise ValueError(f'DEB identity mismatch: {values}')
    exe = folder / f'djhx-memo-{version}-windows-x64-setup.exe'
    path = "'" + str(exe).replace("'", "''") + "'"
    signature = run('pwsh.exe', '-NoProfile', '-NonInteractive', '-Command', f'(Get-AuthenticodeSignature -LiteralPath {path}).Status.ToString()').decode().strip()
    return {'tag': tag, 'commit': commit, 'sha256': sums,
            'android': {'package': package[1], 'versionCode': int(code), 'abis': abis, 'certificatesSha256': certs},
            'ubuntu': values, 'windows': {'authenticode': signature}}


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--build-tools', type=Path, required=True)
parser.add_argument('--release', nargs=5, action='append', required=True, metavar=('DIR', 'TAG', 'COMMIT', 'VERSION', 'CODE'))
parser.add_argument('--output', type=Path, required=True)
args = parser.parse_args()
if os.name != 'nt':
    parser.error('Run on the Windows validation host')
reports = [check(Path(folder).resolve(), tag, commit, version, code, args.build_tools.resolve())
           for folder, tag, commit, version, code in args.release]
if len({tuple(item['android']['certificatesSha256']) for item in reports}) != 1:
    raise SystemExit('Old and new APK signing certificates differ')
with args.output.open('x', encoding='utf-8') as output:
    json.dump(reports, output, indent=2)
    output.write('\n')
