#!/usr/bin/env bash
# Environment bootstrap for the PHOENIX Rust workspace on Windows/MinGW.
# Usage:  bash -c 'source .cargo-env.sh && cargo check ...'
export PATH="$HOME/.cargo/bin:/c/ProgramData/mingw64/mingw64/bin:$PATH"
export CARGO_HOME="/c/cargo_home"
export CARGO_TARGET_DIR="/c/Users/PREM KUMAR/AppData/Local/Temp/phoenix_target"
cd "/c/Users/PREM KUMAR/Videos/phoenix" || return 1
