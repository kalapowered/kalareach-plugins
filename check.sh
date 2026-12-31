#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# What a change of the plugins has to pass: the format, the lints, what a module can't have
# (clippy.toml), and the tests. One of those runs a small server in Python 3.
#
#   ./check.sh
set -eu
cd "$(dirname "$0")"
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings \
    -A clippy::disallowed_methods -A clippy::disallowed_types
# These two are in no module: the list of the plugins, and programs for tests.
cargo clippy --workspace --exclude kr-plugins --exclude kr-test-agents --lib --locked \
    --target wasm32-unknown-unknown -- -D warnings -D clippy::print_stderr -D clippy::print_stdout
cargo test --workspace --locked --no-fail-fast
