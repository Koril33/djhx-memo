#!/usr/bin/env python3
"""Run in the dedicated GUI user's active GNOME session, not as root."""
import json
import subprocess
import tempfile
import time
from pathlib import Path

import pyatspi


def descendants(node):
    for child in node:
        if child is not None:
            yield child
            yield from descendants(child)


folder = Path(tempfile.mkdtemp(prefix='djhx-release-'))
file = folder / f'{folder.name}.txt'
file.touch()
marker = 'DJHX release VM Ubuntu UI probe'
# Keep the editor visible after the probe exits, without restoring prior test documents.
subprocess.run(['systemd-run', '--user', '--quiet', '--collect', '--setenv=GSETTINGS_BACKEND=memory',
                'mousepad', '--disable-server', str(file)], check=True, timeout=5)
deadline = time.monotonic() + 20
while time.monotonic() < deadline:
    desktop = pyatspi.Registry.getDesktop(0)
    for app in desktop:
        if app is None or app.name.lower() != 'mousepad':
            continue
        for window in app:
            if window is None or file.name not in window.name:
                continue
            for control in descendants(window):
                if not control.getState().contains(pyatspi.STATE_EDITABLE):
                    continue
                control.queryEditableText().setTextContents(marker)
                actual = control.queryText().getText(0, -1)
                if actual != marker:
                    raise SystemExit('AT-SPI text readback did not match the marker')
                print(json.dumps({'window': window.name, 'role': control.getRoleName(), 'text': actual}))
                raise SystemExit(0)
    time.sleep(0.5)
raise SystemExit('AT-SPI did not find the Mousepad editor in this session')
