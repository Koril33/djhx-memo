#!/usr/bin/env bash
# Run as the data owner, with this instance and all other writers stopped.
# This namespace is intentionally NOT consumed by the legacy SQLite pull job.
set -euo pipefail
umask 077
export LC_ALL=C TZ=UTC
bin=/usr/local/bin/memo-server
root=/var/lib/djhx-memo
work=$root/backups
out=/var/lib/djhx-memo-export
cert=/etc/djhx-memo-backup/recipient.pem
[[ ! -L $work && $(stat -c %a "$work") == 700 && ! -L $out && $(stat -c %a "$out") == 2750 ]]
openssl x509 -in "$cert" -noout -checkend 86400 >/dev/null
exec 9>"$work/.backup.lock"
flock -n 9
stage=$(mktemp -d "$work/.pair.XXXXXXXX")
tmp=''
finish() {
    local rc=$?
    trap - EXIT
    rm -rf -- "$stage"
    [[ -z $tmp ]] || rm -f -- "$tmp"
    exit "$rc"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"$bin" attachments-backup --db "$root/db/memo.db" --epoch-file "$root/runtime/epoch" \
    --attachments-dir "$root/attachments" --output "$stage/paired"
"$bin" attachments-verify --archive "$stage/paired"
tmp=$(mktemp "$out/.paired-cms.XXXXXXXX")
tar -C "$stage" -cf - paired | openssl cms -encrypt -aes-256-gcm -binary -outform DER \
    -out "$tmp" -recip "$cert" -keyopt rsa_padding_mode:oaep -keyopt rsa_oaep_md:sha256
[[ -s $tmp ]]
openssl cms -cmsout -inform DER -in "$tmp" -noout
chmod 0640 "$tmp"
day=$(date +%F)
monday=$(date -d "$day -$(( $(date -d "$day" +%u) - 1 )) days" +%F)
daily="$out/memo-paired-daily-$day.cms"
weekly="$out/memo-paired-weekly-$monday.cms"
mv -fT -- "$tmp" "$daily"
tmp=''
[[ -e $weekly ]] || ln -- "$daily" "$weekly"
# Only prune the new namespace, and only after both publications succeeded.
shopt -s nullglob
for kind in daily weekly; do
    keep=7; [[ $kind == daily ]] || keep=4
    files=()
    for f in "$out"/memo-paired-"$kind"-????-??-??.cms; do
        [[ -f $f && ! -L $f ]] || continue
        stamp=${f##*-$kind-}; stamp=${stamp%.cms}
        [[ $stamp =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ && $(date -d "$stamp" +%F) == "$stamp" ]] || continue
        [[ $kind == daily || $(date -d "$stamp" +%u) == 1 ]] || continue
        files+=("$f")
    done
    for ((i=0; i<${#files[@]}-keep; ++i)); do rm -- "${files[i]}"; done
done
printf '%s\n' 'Verified paired archive encrypted and published.'
