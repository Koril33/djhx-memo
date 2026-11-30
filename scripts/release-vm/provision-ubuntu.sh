#!/usr/bin/env bash
# Run inside the dedicated Ubuntu guest as root, passing only the GUI username.
set -euo pipefail
user=${1:?GUI username required}
[[ $user =~ ^[a-z][a-z0-9_-]{0,30}$ && $user != vagrant && $user != root ]]
if ! id "$user" >/dev/null 2>&1; then
    useradd --create-home --shell /bin/bash "$user"
fi
export DEBIAN_FRONTEND=noninteractive
apt-get update
apt-get install -y ubuntu-desktop-minimal python3-pyatspi mousepad fonts-noto-cjk \
    ibus-libpinyin gnome-shell-extension-appindicator gnome-keyring
# GNOME switches this box to NetworkManager. Its wait-online service remains active;
# leaving the unused networkd wait unit enabled delayed the first reboot by 120s.
if [[ $(netplan get renderer) == NetworkManager ]]; then
    systemctl disable systemd-networkd-wait-online.service
fi
# Use a real GDM login (not a separate D-Bus session for automation).
python3 - "$user" <<'PY'
import re
import sys
from pathlib import Path

path = Path('/etc/gdm3/custom.conf')
text = path.read_text()
text = re.sub(r'^\s*(?!#)(?:AutomaticLoginEnable|AutomaticLogin)\s*=.*\n', '', text, flags=re.M)
if '[daemon]\n' not in text:
    raise SystemExit('GDM configuration is missing [daemon]')
path.write_text(text.replace('[daemon]\n', f'[daemon]\nAutomaticLoginEnable=true\nAutomaticLogin={sys.argv[1]}\n', 1))
PY
systemctl set-default graphical.target
