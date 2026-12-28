#!/usr/bin/env bash
set -euo pipefail
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo build --locked
bash ci/coverage.sh
python3 tests/tcp.py "${CARGO_TARGET_DIR:-target}/debug/mymedia-subtitles"
