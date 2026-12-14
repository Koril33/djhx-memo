#!/usr/bin/env bash
# Same release/catalog only. Never write to the persistent feed or download mirror.
set -euo pipefail
STAMP=$1 STAGING=$2 WWW_ROOT=$3
[[ "$STAMP" =~ ^[a-zA-Z0-9._-]+$ && "$WWW_ROOT" =~ ^/[a-zA-Z0-9/_-]+$ && "$STAGING" == "/tmp/djhx-deploy/$STAMP" ]]
link="$WWW_ROOT/memo.djhx.site"; releases="$link-releases"; feed="$link-updates"
new="$releases/$STAMP"; pending="$link.pending-$STAMP"
exec 9>"$WWW_ROOT/.djhx-memo-deploy.lock"
flock -n 9 || { echo 'another deployment is running' >&2; exit 1; }
old=$(readlink -f "$link")
[[ -L "$link" && "$(dirname "$old")" == "$releases" && "$(readlink -f "$old/updates")" == "$feed" ]]
cmp "$feed/stable/current.json" "$STAGING/current.json"
cmp "$old/downloads.json" "$STAGING/site/downloads.json"
[[ -d "$STAGING/site" && ! -L "$STAGING/site" && -z "$(find "$STAGING/site" ! -type d ! -type f -print -quit)" ]]
[[ ! -e "$STAGING/site/updates" && ! -e "$STAGING/site/downloads" && -s "$STAGING/site/index.html" ]]
# Static-only redeploys cannot change or drop verified release bootstraps.
for script in install.sh install.ps1; do
    [[ ! -e "$STAGING/site/$script" && ! -L "$STAGING/site/$script" ]]
    if [[ -f "$old/$script" && ! -L "$old/$script" ]]; then
        cp -- "$old/$script" "$STAGING/site/$script"
    fi
done
if diff -qr --exclude=updates "$old" "$STAGING/site" >/dev/null; then
    echo 'Identical static site already live; no switch.'; exit 0
fi
mkdir -m 0755 "$new"
cp -R --no-preserve=ownership,mode "$STAGING/site/." "$new/"
find "$new" -type d -exec chmod 0755 {} +
find "$new" -type f -exec chmod 0644 {} +
ln -s "$feed" "$new/updates"
switch() { ln -s "$1" "$pending" && mv -Tf "$pending" "$link"; }
restore_on_error() {
    local status=$?
    if [[ $status != 0 && "$(readlink -f "$link")" == "$new" ]]; then
        switch "$old" || { echo 'ERROR: static site rollback failed' >&2; exit 1; }
        echo 'Restored previous static site.' >&2
    fi
    exit "$status"
}
trap restore_on_error EXIT
trap 'exit 1' HUP INT TERM
switch "$new"
# Check the actual public bytes, not just an HTTP 200 from an old release.
while IFS= read -r -d '' file; do
    path=${file#"$new/"}; [[ "$path" != index.html ]] || path=''
    curl -fsS --max-time 25 "https://memo.djhx.site/$path" | cmp - "$file"
done < <(find "$new" -type f -print0)
curl -fsS --max-time 25 https://memo.djhx.site/updates/stable/current.json | cmp - "$STAGING/current.json"
curl -fsS --max-time 15 https://memo.djhx.site/healthz >/dev/null
echo "Static site switched to $STAMP; previous site: $(basename "$old"); feed and mirror unchanged."
