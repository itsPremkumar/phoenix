#!/usr/bin/env bash
# Environment bootstrap for the PHOENIX Rust workspace on Windows/MinGW.
# Usage:  bash -c 'source .cargo-env.sh && cargo check ...'
export PATH="$HOME/.cargo/bin:/c/ProgramData/mingw64/mingw64/bin:$PATH"
export CARGO_HOME="/c/cargo_home"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${TEMP:-/tmp}/phoenix_target}"
cd "$(dirname "${BASH_SOURCE[0]}")" || return 1
