#!/bin/sh
# Stands in for an agent. It asks whether the terminal reads status, as Claude Code does,
# and reports only when that answer comes before the device attributes.
status() { printf '\033]7501;state=%s\033\\' "$1"; }

if [ "$1" = silent ]; then
    echo 'no status here'
    exit 3
fi
stty raw -echo
stty min 0 time 20
if [ "$1" = split ]; then
    printf '\033]75'; sleep 0.1; printf '01;?\033'; sleep 0.1; printf '\\\033['; sleep 0.1; printf 'c'
else
    printf '\033]7501;?\033\\\033[c'
fi
reply=$(dd bs=64 count=1 2>/dev/null)
case "$reply" in
    "$(printf '\033]7501;?')"*) ;;
    *) echo 'status is not supported'; exit 4 ;;
esac
status working:app=stand-in:msg=UmVhZGluZyBmaWxlcw==
case "$1" in
    done | split) status working:id=build; status done:id=build; status done:app=stand-in ;;
    blocked) status blocked:kind=permission:app=stand-in:msg=QWxsb3cgd3JpdGluZz8= ;;
    stuck) ;;
esac
sleep 30
