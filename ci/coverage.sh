#!/usr/bin/env bash
set -euo pipefail
export PATH="$(dirname "$(rustup which --toolchain nightly-2026-12-20 rustc)"):$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}/instrumented"
mkdir -p coverage
vars=$(cargo llvm-cov show-env --branch --sh)
eval "$vars"
cargo llvm-cov clean --workspace
cargo test --workspace --all-features --locked | tee coverage/tests.log
grep -Fxq "test tests::render_contract ... ok" coverage/tests.log
cargo build --locked
python3 tests/download.py "$CARGO_TARGET_DIR/debug/mymedia-subtitles"
python3 tests/scenarios.py "$CARGO_TARGET_DIR/debug/mymedia-subtitles"
cargo llvm-cov report -p mymedia-subtitles -p subtitle-core --lcov --output-path coverage/results.lcov --ignore-filename-regex '/tests/'
cargo llvm-cov report -p mymedia-subtitles -p subtitle-core --json --output-path coverage/results.json --ignore-filename-regex '/tests/'
python3 ci/check.py
