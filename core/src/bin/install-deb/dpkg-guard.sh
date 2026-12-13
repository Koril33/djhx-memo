#!/bin/sh
# Generated in the root-private staging area. APT needs these queries before its
# plan hook. No mutating invocation may run without this transaction's approval.
set -eu
if [ "$#" -eq 1 ]; then
    case "$1" in
        --print-architecture|--print-foreign-architectures|--assert-*|--version)
            exec /usr/bin/dpkg "$@" ;;
    esac
fi
[ -f "${0%/*}/approved" ] || exit 91
action=
for arg in "$@"; do
    case "$arg" in
        --pending|-a|--triggers-only|--no-triggers|--remove|--purge) exit 92 ;;
        --unpack|--configure) action=$arg ;;
    esac
done
[ -n "$action" ] || exit 93
exec /usr/bin/dpkg "$@"
