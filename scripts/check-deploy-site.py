#!/usr/bin/env python3
"""Reject a stale homepage or cross-version download links before promotion."""
import json
import sys
from html.parser import HTMLParser
from pathlib import Path


class Home(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []
        self.releases = []
        self.packages = []
        self.installers = []
        self.editors = set()

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == 'a' and 'data-platform' in a:
            self.links.append((a['data-platform'], a.get('href')))
        if tag == 'a' and 'data-release-link' in a:
            self.releases.append(a.get('href'))
        if tag == 'a' and 'data-package' in a:
            self.packages.append(a.get('href'))
        if tag == 'a' and 'data-script' in a:
            self.installers.append(a.get('href'))
        if tag == 'textarea':
            self.editors.add(a.get('id'))


def verify(site, tag):
    manifest = json.loads((site / 'downloads.json').read_text(encoding='utf-8'))
    if 'v' + manifest['version'] != tag:
        raise ValueError('site version differs from deployment tag')
    page = Home()
    page.feed((site / 'index.html').read_text(encoding='utf-8'))
    if tuple(map(int, tag[1:].split('.'))) >= (0, 3, 7):
        urls = [f'https://memo.djhx.site/downloads/releases/{tag}/mxm-{tag[1:]}-{suffix}'
                for suffix in ('linux-x64.tar.gz', 'windows-x64.zip')]
        if (sorted(page.packages) != sorted(urls) or
                sorted(page.installers) != ['https://memo.djhx.site/install.ps1', 'https://memo.djhx.site/install.sh']):
            raise ValueError('CLI links differ from deployment tag')
    expected = []
    for platform, suffix in [('windows', 'windows-x64-setup.exe'), ('linux', 'linux-amd64.deb'), ('android', 'android.apk')]:
        entry = manifest['platforms'][platform]
        v = entry['version']
        asset = f'djhx-memo-{v}-{suffix}'
        if entry['asset'] != asset:
            raise ValueError('unexpected download asset')
        expected.append((platform, f'https://memo.djhx.site/downloads/releases/v{v}/{asset}'))
    if (sorted(page.links) != sorted(expected) or page.releases != [f'https://github.com/Koril33/djhx-memo/releases/tag/{tag}']
            or not {'desktop-editor', 'phone-editor'} <= page.editors):
        raise ValueError('stale homepage or download destinations; not deploying')


if __name__ == '__main__':
    verify(Path(sys.argv[1]), sys.argv[2])
