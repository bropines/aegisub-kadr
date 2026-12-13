#!/usr/bin/env bash
set -eu
prefix=$(cd "$(dirname "$0")/.." && pwd)
export KADR_BRIDGE="${KADR_BRIDGE:-$HOME/.local/state/kadr/bridge}"
umask 077
mkdir -p "$KADR_BRIDGE"
export LD_LIBRARY_PATH="$prefix/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$prefix/bin/aegisub" "$@"
