#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ -f "$HOME/.cargo/env" ]]; then source "$HOME/.cargo/env"; fi
command -v cargo >/dev/null || { echo "Install stable Rust with Cargo in this WSL distribution first." >&2; exit 1; }
export CARGO_TARGET_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/kadr-build"
cargo test
cargo build --release
mkdir -p target/release
install -m 755 "$CARGO_TARGET_DIR/release/aegisub-kadr" target/release/aegisub-kadr
