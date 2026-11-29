#!/usr/bin/env bash

# runner.sh
#  spawns a program
#  profiles it with view_alloc until it exits or ctrl-c
#  program output goes to stderr, view_alloc output to stdout

# usage
#  runner.sh [view_alloc args...] -- <program> [args...]
#  pid flag is set by runner
#  expects view_alloc to be built already
#  run with sudo

set -euo pipefail
view_alloc="$(dirname "$0")/../../target/debug/view_alloc"

args=()
while [[ $# -gt 0 && "$1" != "--" ]]; do
    [[ "$1" == --pid=* ]] && echo "error: --pid is set by runner" >&2 && exit 1
    args+=("$1")
    shift
done

[[ $# -lt 2 ]] && echo "usage: $0 [view_alloc args...] -- <program> [args...]" >&2 && exit 1
shift
[[ ! -x "$view_alloc" ]] && echo "error: binary not found" >&2 && exit 1

tmp="$(mktemp -d)"
mkfifo "$tmp/stdin"
"$@" >&2 &
pid=$!

trap 'kill "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
trap 'kill "$pid" 2>/dev/null || true' INT

(
    trap '' INT
    exec "$view_alloc" --pid="$pid" "${args[@]}" <>"$tmp/stdin"
) &
profiler=$!

status=0
wait "$profiler" || status=$?
if ((status > 128)); then
    status=0
    wait "$profiler" || status=$?
fi

exit "$status"
