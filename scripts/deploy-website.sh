#!/usr/bin/env bash
# Semi-automatic website + update-catalog deployment (orchestration, runs on the
# maintainer's machine). CI builds new releases. A byte-identical live catalog
# selects static-only refresh from reviewed main instead of replaying promotion.
# Neither path sends server credentials to CI.
set -Eeuo pipefail

# Report the stage, never the command: later commands contain the sudo password.
DEPLOY_STAGE="preflight"
deployment_error() {
    local deploy_exit_code="$1"
    printf 'ERROR: Deployment stopped during "%s" (exit %s).\n' "$DEPLOY_STAGE" "$deploy_exit_code" >&2
    exit "$deploy_exit_code"
}
trap 'deployment_error "$?"' ERR

# WindowsApps may expose a python3 stub that exists but exits silently. Probe
# execution, not just PATH; keep this local choice separate from server python3.
LOCAL_PYTHON=()
python_usable() {
    "$@" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 9) else 1)' >/dev/null 2>&1
}
select_local_python() {
    if [[ -n "${DJHX_DEPLOY_PYTHON:-}" ]]; then
        if python_usable "$DJHX_DEPLOY_PYTHON"; then
            LOCAL_PYTHON=("$DJHX_DEPLOY_PYTHON")
            return
        fi
    else
        local candidate
        for candidate in python3 python; do
            if python_usable "$candidate"; then LOCAL_PYTHON=("$candidate"); return; fi
        done
        if python_usable py -3; then LOCAL_PYTHON=(py -3); return; fi
    fi
    printf 'ERROR: Working Python 3.9+ required; set DJHX_DEPLOY_PYTHON to its executable path.\n' >&2
    return 1
}
select_local_python

# Bound dead-connection detection for every SSH channel. A staging upload can be
# overwritten safely; the privileged promotion cannot be replayed after a lost ACK.
SSH_OPTIONS=(-o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=15
    -o ServerAliveInterval=15 -o ServerAliveCountMax=3)
retry_staging() {
    local description="$1" attempt upload_status=1
    shift
    for attempt in 1 2 3; do
        if "$@"; then return 0; else upload_status=$?; fi
        if [[ "$attempt" -lt 3 ]]; then
            printf 'WARNING: %s failed (attempt %s/3, exit %s); retrying.\n' "$description" "$attempt" "$upload_status" >&2
            sleep "$attempt"
        fi
    done
    printf 'ERROR: %s failed after 3 attempts; private staging retained for diagnosis.\n' "$description" >&2
    return "$upload_status"
}

TAG="${1:?usage: deploy-website.sh <tag> [--site-only]}"
[[ $# == 1 || ( $# == 2 && $2 == --site-only ) ]] || { echo 'unexpected deployment arguments' >&2; exit 1; }
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo 'expected vX.Y.Z' >&2; exit 1; }
VERSION="${TAG#v}"
SSH_TARGET="${DJHX_DEPLOY_SSH_TARGET:?set DJHX_DEPLOY_SSH_TARGET (e.g. deploy@memo.djhx.site)}"
WWW_ROOT="${DJHX_DEPLOY_WWW_ROOT:-/var/www}"
[[ "$WWW_ROOT" =~ ^/[a-zA-Z0-9/_-]+$ ]] || { echo 'invalid web root' >&2; exit 1; }
BUNDLE="deploy-bundle-${VERSION}.tar.gz"

WORK_BASE="$(cd "${TMPDIR:-/tmp}" && pwd -P)"
WORK="$(mktemp -d "$WORK_BASE/djhx-deploy.XXXXXXXX")"
cleanup() {
    if [[ "$(dirname -- "$WORK")" == "$WORK_BASE" && "$(basename -- "$WORK")" == djhx-deploy.* && ! -L "$WORK" ]]; then
        rm -rf -- "$WORK"
    fi
}
trap cleanup EXIT

echo "==> local Python: $("${LOCAL_PYTHON[@]}" -c 'import sys; print(sys.version.split()[0])')"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
DEPLOY_STAGE="download release catalog"
CATALOG="$WORK/current.json"
gh release download "$TAG" --repo Koril33/djhx-memo --pattern current.json --dir "$WORK"
DEPLOY_STAGE="identify live catalog"
curl -fsS --max-time 30 https://memo.djhx.site/updates/stable/current.json -o "$WORK/live-current.json"
MODE=full
REMOTE_ENTRY=deploy-remote-v2.sh
if cmp -s "$CATALOG" "$WORK/live-current.json"; then
    # A byte-identical live catalog is not a new release. Resolve the reviewed
    # main once; archive tracked build inputs only (never the caller's worktree).
    MODE=site-only
    REMOTE_ENTRY=deploy-remote-site-only.sh
    DEPLOY_STAGE="build current homepage"
    git -C "$SCRIPT_DIR" fetch --no-tags origin refs/heads/main
    SITE_REV=$(git -C "$SCRIPT_DIR" rev-parse 'FETCH_HEAD^{commit}')
    echo "==> building static website from origin/main $SITE_REV for $TAG"
    mkdir "$WORK/src"
    git -C "$SCRIPT_DIR/.." archive "$SITE_REV" website LICENSE assets/ui-icons/LICENSE.txt | tar -x -C "$WORK/src"
    curl -fsS --max-time 30 https://memo.djhx.site/downloads.json -o "$WORK/src/website/downloads.json"
    (cd "$WORK/src/website" && npm ci --no-audit --no-fund && npm run build)
    mv "$WORK/src/website/dist" "$WORK/site"
else
    [[ ${2:-} != --site-only ]] || { echo 'catalog differs; refusing full promotion in site-only mode' >&2; exit 1; }
    DEPLOY_STAGE="download bundle"
    gh release download "$TAG" --repo Koril33/djhx-memo --pattern "$BUNDLE" --dir "$WORK"
    DEPLOY_STAGE="extract and verify bundle"
    "${LOCAL_PYTHON[@]}" "$SCRIPT_DIR/prepare-download-assets.py" --extract "$WORK/$BUNDLE" "$WORK"
    "${LOCAL_PYTHON[@]}" "$SCRIPT_DIR/prepare-download-assets.py" --verify "$WORK/downloads"
    cmp "$CATALOG" "$WORK/updates/stable/current.json"
    DEPLOY_STAGE="validate signed catalog"
    # Older frozen releases contain only the Windows and Android targets.
    extra_assets=()
    if "${LOCAL_PYTHON[@]}" -c 'import sys; sys.exit(tuple(map(int, sys.argv[1].split("."))) < (0, 3, 2))' "$VERSION"; then
        extra_assets+=(--asset linux-x86_64-deb "$WORK/downloads/releases/$TAG/djhx-memo-$VERSION-linux-amd64.deb")
    fi
    cargo run --offline --locked --release --manifest-path "$SCRIPT_DIR/../core/Cargo.toml" \
      --bin validate-update-catalog -- "$CATALOG" \
      --asset windows-x86_64-nsis "$WORK/downloads/releases/$TAG/djhx-memo-$VERSION-windows-x64-setup.exe" \
      --asset android-universal-apk "$WORK/downloads/releases/$TAG/djhx-memo-$VERSION-android.apk" "${extra_assets[@]}"
fi
DEPLOY_STAGE="validate static homepage"
"${LOCAL_PYTHON[@]}" "$SCRIPT_DIR/check-deploy-site.py" "$WORK/site" "$TAG"

echo ""
echo "Deploy summary for ${TAG} (mode: ${MODE}):"
echo "  version:       ${VERSION}"
echo "  server target: ${SSH_TARGET}"
echo "  site root:     ${WWW_ROOT}/memo.djhx.site"
echo "  site files:    $(find "$WORK/site" -type f | wc -l)"
if [[ "$MODE" == full ]]; then
    echo "  catalog:       $(find "$WORK/updates" -type f -printf '%f ')"
    echo "  new sequence:  $("${LOCAL_PYTHON[@]}" -c 'import json,base64,sys; e=json.load(open(sys.argv[1],encoding="utf-8")); print(json.loads(base64.b64decode(e["payload_base64"]))["sequence"])' "$WORK/updates/stable/current.json")"
fi

DEPLOY_STAGE="confirmation"
read -r -p "Continue? Type 'yes' to deploy: " CONFIRM
[[ "$CONFIRM" == "yes" ]] || { echo "aborted."; exit 0; }
read -r -s -p "sudo password for ${SSH_TARGET}: " SUDO_PASSWORD
echo ""

STAMP="$(date -u +%Y%m%dT%H%M%SZ)-${TAG}-${MODE}-${WORK##*.}"
REMOTE_STAGING="/tmp/djhx-deploy/${STAMP}"

echo "==> uploading bundle to ${SSH_TARGET} staging"
DEPLOY_STAGE="upload staging"
retry_staging "create private staging" ssh "${SSH_OPTIONS[@]}" "$SSH_TARGET" "umask 077; mkdir -p '${REMOTE_STAGING}'"
if [[ "$MODE" == site-only ]]; then
    retry_staging "upload static site" scp "${SSH_OPTIONS[@]}" -r "$WORK/site" "$CATALOG" "${SSH_TARGET}:${REMOTE_STAGING}/"
else
    retry_staging "upload bundle files" scp "${SSH_OPTIONS[@]}" -r "$WORK/site" "$WORK/updates" "$WORK/downloads" "${SSH_TARGET}:${REMOTE_STAGING}/"
    retry_staging "upload verification tools" scp "${SSH_OPTIONS[@]}" "$SCRIPT_DIR/prepare-download-assets.py" "$SCRIPT_DIR/publish-download-assets.py" "${SSH_TARGET}:${REMOTE_STAGING}/"
    DEPLOY_STAGE="verify remote staging"
    retry_staging "verify uploaded mirror" ssh "${SSH_OPTIONS[@]}" "$SSH_TARGET" \
        "python3 '${REMOTE_STAGING}/prepare-download-assets.py' --verify '${REMOTE_STAGING}/downloads'"
fi
retry_staging "upload deployment entry" scp "${SSH_OPTIONS[@]}" "$SCRIPT_DIR/$REMOTE_ENTRY" "${SSH_TARGET}:${REMOTE_STAGING}/deploy-remote.sh"

echo "==> switching site (sudo)"
DEPLOY_STAGE="remote deployment"
# sudo password passes on stdin only; the remote script is a file, not stdin.
printf '%s\n' "$SUDO_PASSWORD" | ssh "${SSH_OPTIONS[@]}" "$SSH_TARGET" \
    "sudo -S -p '' bash '${REMOTE_STAGING}/deploy-remote.sh' '${STAMP}' '${REMOTE_STAGING}' '${WWW_ROOT}'"
unset SUDO_PASSWORD

DEPLOY_STAGE="clean remote staging"
ssh "${SSH_OPTIONS[@]}" "$SSH_TARGET" "rm -rf '${REMOTE_STAGING}'"
echo ""
echo "Deploy complete. The previous release directory is kept for manual rollback; verify then clean up."
