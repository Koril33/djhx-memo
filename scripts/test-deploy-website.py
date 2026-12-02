#!/usr/bin/env python3
"""Local deployment preflight regression; no network, SSH or sudo is executed."""
import base64
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile
import tarfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
BASH = os.environ.get('DJHX_TEST_BASH') or shutil.which('bash')
mirror_spec = importlib.util.spec_from_file_location('mirror_fixture', ROOT / 'scripts/prepare-download-assets.py')
mirror = importlib.util.module_from_spec(mirror_spec)
mirror_spec.loader.exec_module(mirror)


def shell_path(path):
    value = Path(path).resolve().as_posix()
    return '/' + value[0].lower() + value[2:] if len(value) > 1 and value[1] == ':' else value


class DeployPreflightTests(unittest.TestCase):
    def run_fixture(self, unavailable=False, explicit=False, upload_mode=None, site_only=False):
        self.assertTrue(BASH, 'Bash is required; on Windows set DJHX_TEST_BASH to Git Bash')
        temporary_root = ROOT / '.local'
        temporary_root.mkdir(exist_ok=True)
        self.assertTrue(temporary_root.resolve().is_relative_to(ROOT.resolve()))
        with tempfile.TemporaryDirectory(prefix='deploy-preflight-', dir=temporary_root) as directory:
            fixture = Path(directory)
            binary = fixture / 'bin'
            binary.mkdir()
            (fixture / 'tmp').mkdir()

            def command(name, body):
                path = binary / name
                with path.open('w', encoding='utf-8', newline='\n') as stream:
                    stream.write('#!/usr/bin/env bash\n' + body + '\n')
                path.chmod(0o755)

            command('python3', 'exit 49')  # Executable WindowsApps stub, no output.
            command('py', 'exit 49')
            command('python', 'exit 49' if unavailable else 'exec ' + shlex.quote(shell_path(sys.executable)) + ' "$@"')
            command('custom python', 'exec ' + shlex.quote(shell_path(sys.executable)) + ' "$@"')
            command('gh', 'printf called > "$FIXTURE_ROOT/download-called"\nexit 42')
            for name in ['ssh', 'scp', 'cargo']:
                command(name, 'printf unsafe > "$FIXTURE_ROOT/remote-called"\nexit 88')
            env = dict(os.environ, FIXTURE_ROOT=shell_path(fixture), TMPDIR=shell_path(fixture / 'tmp'),
                       DJHX_DEPLOY_SSH_TARGET='fixture@example.invalid')
            env.pop('DJHX_DEPLOY_PYTHON', None)
            test_secret = hashlib.sha256(b'orchestration-only fixture input').hexdigest()[:20]
            if upload_mode:
                self.prepare_upload_fixture(fixture, command)
                env['FIXTURE_UPLOAD_MODE'] = upload_mode
            if explicit:
                env['DJHX_DEPLOY_PYTHON'] = shell_path(binary / 'custom python')
            result = subprocess.run(
                [BASH, '--noprofile', '--norc', '-c',
                 'export PATH="$1:/usr/bin:/bin"; shift; exec bash "$@"', 'deploy-test',
                 shell_path(binary), shell_path(ROOT / 'scripts/deploy-website.sh'), 'v0.2.2',
                 *(['--site-only'] if site_only else [])],
                env=env, input=('yes\n' + test_secret + '\n').encode() if upload_mode else None,
                capture_output=True, timeout=30,
            )
            result.stdout = result.stdout.decode('utf-8', errors='replace')
            result.stderr = result.stderr.decode('utf-8', errors='replace')
            self.assertFalse((fixture / 'remote-called').exists())
            self.assertEqual(list((fixture / 'tmp').iterdir()), [])
            if upload_mode == 'guarded':
                self.assertFalse((fixture / 'scp-count').exists())
                self.assertFalse((fixture / 'ssh-options').exists())
                return result
            if upload_mode:
                self.assertNotIn(test_secret, result.stdout + result.stderr)
                self.assertTrue((fixture / 'scp-count').exists(), result.stdout + result.stderr)
                count = int((fixture / 'scp-count').read_text())
                invoked = (fixture / 'sudo-stdin').exists()
                if invoked:
                    self.assertEqual((fixture / 'sudo-stdin').read_text(), test_secret + '\n')
                    self.assertEqual((fixture / 'sudo-count').read_text().strip(), '1')
                options = (fixture / 'ssh-options').read_text()
                self.assertIn('StrictHostKeyChecking=yes', options)
                self.assertIn('ServerAliveInterval=15', options)
                return result, count, invoked
            return result, (fixture / 'download-called').exists()

    def prepare_upload_fixture(self, fixture, command):
        # Real extraction/hash checks run on synthetic bytes; cargo/SSH are isolated
        # substitutes so these tests only claim orchestration and receipt behavior.
        assets = fixture / 'assets'
        assets.mkdir()
        names = mirror.names('v0.2.2')
        for name in names:
            (assets / name).write_bytes(name.encode())
        alias = 'djhx-memo-linux-amd64.deb'
        (assets / alias).write_bytes((assets / names[-1]).read_bytes())
        (assets / 'SHA256SUMS').write_text(''.join(
            f'{hashlib.sha256((assets / name).read_bytes()).hexdigest()}  {name}\n'
            for name in names + [alias]), encoding='utf-8')
        bundle = fixture / 'bundle'
        mirror.stage('v0.2.2', assets, bundle / 'downloads')
        (bundle / 'site').mkdir()
        subprocess.run([sys.executable, str(ROOT / 'scripts/build-downloads-manifest.py'), '--tag', 'v0.2.2',
                        '--output', str(bundle / 'site/downloads.json')], check=True, capture_output=True)
        platforms = json.loads((bundle / 'site/downloads.json').read_text())['platforms']
        links = ''.join(f'<a data-platform="{p}" href="https://memo.djhx.site/downloads/releases/v0.2.2/{entry["asset"]}"></a>'
                        for p, entry in platforms.items())
        home = links + '<a data-release-link href="https://github.com/Koril33/djhx-memo/releases/tag/v0.2.2"></a>'
        (bundle / 'site/index.html').write_text(home + '<textarea id="desktop-editor"></textarea><textarea id="phone-editor"></textarea>', encoding='utf-8')
        (bundle / 'updates/stable').mkdir(parents=True)
        envelope = {'payload_base64': base64.b64encode(json.dumps({'sequence': '13'}).encode()).decode()}
        (bundle / 'updates/stable/current.json').write_text(json.dumps(envelope), encoding='utf-8')
        with tarfile.open(fixture / 'bundle.tar.gz', 'w:gz') as archive:
            for name in ['site', 'updates', 'downloads']:
                archive.add(bundle / name, arcname=name)
        command('gh', '''arguments=" $* "
while [[ "$#" -gt 0 ]]; do
 if [[ "$1" == --dir ]]; then destination="$2"; break; fi
 shift
done
if [[ "$arguments" == *' --pattern current.json '* ]]; then
 cp "$FIXTURE_ROOT/bundle/updates/stable/current.json" "$destination/current.json"
else cp "$FIXTURE_ROOT/bundle.tar.gz" "$destination/deploy-bundle-0.2.2.tar.gz"; fi''')
        command('curl', '''if [[ "$FIXTURE_UPLOAD_MODE" == same ]]; then
 if [[ "$*" == *site/downloads.json* ]]; then cp "$FIXTURE_ROOT/bundle/site/downloads.json" "${@: -1}"
 else cp "$FIXTURE_ROOT/bundle/updates/stable/current.json" "${@: -1}"; fi
else printf 'previous catalog' > "${@: -1}"; fi''')
        with tarfile.open(fixture / 'source.tar', 'w') as archive:
            archive.add(bundle / 'site', arcname='website')
        command('git', '''case "$3" in
 fetch) exit 0;; rev-parse) echo fixture-commit;; archive) cat "$FIXTURE_ROOT/source.tar";; *) exit 2;; esac''')
        command('npm', '''case "$1" in
 ci) exit 0;; run) mkdir dist; cp index.html downloads.json dist/;; *) exit 2;; esac''')
        command('cargo', 'exit 0')
        command('scp', '''count=0
if [[ -f "$FIXTURE_ROOT/scp-count" ]]; then count=$(cat "$FIXTURE_ROOT/scp-count"); fi
count=$((count+1)); printf '%s' "$count" > "$FIXTURE_ROOT/scp-count"
if [[ "$FIXTURE_UPLOAD_MODE" == exhausted || ( "$FIXTURE_UPLOAD_MODE" == flaky && "$count" -lt 3 ) ]]; then
 echo 'lost connection' >&2; exit 1
fi''')
        command('ssh', '''printf '%s\\n' "$@" >> "$FIXTURE_ROOT/ssh-options"
if [[ "$*" == *'sudo -S'* ]]; then
 count=0
 if [[ -f "$FIXTURE_ROOT/sudo-count" ]]; then count=$(cat "$FIXTURE_ROOT/sudo-count"); fi
 printf '%s' "$((count+1))" > "$FIXTURE_ROOT/sudo-count"
 cat > "$FIXTURE_ROOT/sudo-stdin"
 if [[ "$FIXTURE_UPLOAD_MODE" == remote-failure ]]; then exit 55; fi
fi''')

    def test_python_alias_falls_back_and_download_failure_names_its_stage(self):
        result, downloaded = self.run_fixture()
        self.assertEqual(result.returncode, 42, result.stderr)
        self.assertTrue(downloaded)
        self.assertIn('==> local Python:', result.stdout)
        self.assertIn('download release catalog', result.stderr)
        self.assertIn('exit 42', result.stderr)
        self.assertNotIn('sudo password', result.stdout + result.stderr)

    def test_no_usable_python_stops_before_any_download_or_remote_work(self):
        result, downloaded = self.run_fixture(unavailable=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(downloaded)
        self.assertIn('Working Python 3.9+ required', result.stderr)

    def test_explicit_executable_path_with_spaces_is_not_split(self):
        result, downloaded = self.run_fixture(unavailable=True, explicit=True)
        self.assertEqual(result.returncode, 42, result.stderr)
        self.assertTrue(downloaded)
        self.assertIn('download release catalog', result.stderr)

    def test_interrupted_upload_retries_and_keeps_sudo_input_private(self):
        result, uploads, promoted = self.run_fixture(upload_mode='flaky')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(uploads, 5)
        self.assertTrue(promoted)
        self.assertIn('Deploy complete', result.stdout)

    def test_exhausted_upload_never_promotes(self):
        result, uploads, promoted = self.run_fixture(upload_mode='exhausted')
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(uploads, 3)
        self.assertFalse(promoted)
        self.assertIn('upload staging', result.stderr)

    def test_remote_promotion_error_is_not_automatically_replayed(self):
        result, uploads, promoted = self.run_fixture(upload_mode='remote-failure')
        self.assertEqual(result.returncode, 55, result.stderr)
        self.assertEqual(uploads, 3)
        self.assertTrue(promoted)
        self.assertIn('remote deployment', result.stderr)

    def test_identical_catalog_uses_static_entry_only(self):
        result, uploads, promoted = self.run_fixture(upload_mode='same')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('mode: site-only', result.stdout)
        self.assertEqual(uploads, 2)  # site + comparison receipt, then entry script
        self.assertTrue(promoted)

    def test_site_only_never_falls_back_to_full_promotion(self):
        result = self.run_fixture(upload_mode='guarded', site_only=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('refusing full promotion', result.stderr)

    def test_site_guard_rejects_old_page_and_wrong_tag(self):
        with tempfile.TemporaryDirectory() as directory:
            fixture = Path(directory)
            self.prepare_upload_fixture(fixture, lambda *_: None)
            site = fixture / 'bundle/site'
            check = [sys.executable, str(ROOT / 'scripts/check-deploy-site.py'), str(site)]
            self.assertNotEqual(subprocess.run(check + ['v0.2.3'], capture_output=True).returncode, 0)
            (site / 'index.html').write_text('<p>previous homepage</p>')
            self.assertNotEqual(subprocess.run(check + ['v0.2.2'], capture_output=True).returncode, 0)

    def test_remote_python_imports_leave_staging_free_of_bytecode(self):
        temporary_root = ROOT / '.local'
        temporary_root.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(prefix='deploy-cache-', dir=temporary_root) as directory:
            fixture = Path(directory)
            self.prepare_upload_fixture(fixture, lambda *_: None)
            tools = fixture / 'tools'
            tools.mkdir()
            for name in ['prepare-download-assets.py', 'publish-download-assets.py']:
                shutil.copyfile(ROOT / 'scripts' / name, tools / name)
            # Execute the actual privileged script's initialization, then the real
            # importer on synthetic assets. Without the export, Python creates a
            # cache here that would belong to root on the production server.
            preamble = (ROOT / 'scripts/deploy-remote-v2.sh').read_text().split('STAMP="$1"', 1)[0]
            result = subprocess.run(
                [BASH, '--noprofile', '--norc', '-c',
                 preamble + '\n"$1" "$2/publish-download-assets.py" --source "$3" --destination "$4"',
                 'cache-test', shell_path(sys.executable), shell_path(tools),
                 shell_path(fixture / 'bundle/downloads'), shell_path(fixture / 'published')],
                capture_output=True, timeout=15,
            )
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors='replace'))
            self.assertFalse((tools / '__pycache__').exists())
            self.assertTrue((fixture / 'published/releases/v0.2.2/SHA256SUMS').is_file())


if __name__ == '__main__':
    unittest.main()
