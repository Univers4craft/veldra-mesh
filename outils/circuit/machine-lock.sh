#!/bin/sh
# Same lock as machine-lock.ps1, for the WSL runners of the Windows test
# machine: one heavy job at a time on the whole machine.
#   sh machine-lock.sh take "<who>"   ...   sh machine-lock.sh give "<who>"
set -u
action=$1
who=$2
lock=/mnt/c/ci/machine-lock
owner=$lock/owner
wait_max=${WAIT_MAX:-300}      # minutes
stale=$(( ${STALE_HOURS:-6} * 3600 ))

if [ "$action" = give ]; then
    current=$(tr -d '\r' < "$owner" 2>/dev/null || true)
    case "$current" in
        "" | "$who|"*) rm -rf "$lock"; echo "Machine lock given back." ;;
        *) echo "Lock held by someone else ($current): left alone." ;;
    esac
    exit 0
fi

deadline=$(( $(date +%s) + wait_max * 60 ))
said=
while :; do
    if mkdir "$lock" 2>/dev/null; then
        printf '%s|%s' "$who" "$(date +%s)" > "$owner"
        echo "Machine lock taken: $who"
        exit 0
    fi
    current=$(tr -d '\r' < "$owner" 2>/dev/null || true)
    since=${current##*|}
    case "$since" in '' | *[!0-9]*) since=$(stat -c %Y "$lock" 2>/dev/null || date +%s) ;; esac
    if [ $(( $(date +%s) - since )) -gt "$stale" ]; then
        echo "Stale lock ($current), taken over."
        rm -rf "$lock"
        continue
    fi
    if [ "$(date +%s)" -gt "$deadline" ]; then
        echo "Machine still busy after $wait_max min ($current)."
        exit 1
    fi
    if [ "$said" != "$current" ]; then echo "Machine busy (${current%|*}): waiting."; said=$current; fi
    sleep 30
done
