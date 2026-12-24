#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
test "$(uname -sm)" = "Darwin arm64"
sandbox=$(mktemp -d /private/tmp/ConfideTest.XXXXXX)
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export MACOSX_DEPLOYMENT_TARGET=12.0 CONFIDE_HOME="$sandbox/data"
export CONFIDE_PYTHON="${CONFIDE_PYTHON:-$(command -v python3)}"
unset PYTHONPATH PYTHONHOME CONFIDE_ENGINE CONFIDE_ROOT
export HOME="$sandbox"
"$CONFIDE_PYTHON" -c 'import sys; assert sys.version_info[:2] == (3, 11)'
"$CONFIDE_PYTHON" -m pytest -q app/backend/tests
cd app/desktop
cargo build --release --locked
cargo test --release --locked
cargo test --release --locked --test engine_e2e -- --ignored --test-threads=1
cargo test --release --locked --test offscreen live_ -- --ignored --test-threads=1
file target/release/confide
otool -l target/release/confide | grep -A4 LC_BUILD_VERSION
LC_ALL=C shasum -a 256 target/release/confide
