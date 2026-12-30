#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Builds the plugins that are code, each as <folder>/<id>.wasm.
#
#   plugins/build.sh <folder>
#
# On computers of one kind the same sources give the same bytes, wherever they lie and whoever builds
# them. So anybody can check that a module which KalaReach downloads was built from these.
set -eu
[ $# = 1 ] || {
    echo "usage: plugins/build.sh <folder>" >&2
    exit 2
}
mkdir -p "$1"
into=$(cd "$1" && pwd -P)
cd "$(dirname "$0")"
here=$(pwd -P)
target=${CARGO_TARGET_DIR:-$here/target}

# The name of the crate in a folder.
crate() {
    sed -n 's/^name = "\(.*\)"/\1/p' "$1/Cargo.toml" | head -n 1
}

# A plugin that is code is a crate in the folder of its id, with its manifest beside it. The others
# are libraries.
ids=$(for id in *; do [ ! -f "$id/Cargo.toml" ] || [ ! -f "$id/$id.toml" ] || echo "$id"; done)
set --
for id in $ids; do set -- "$@" --package "$(crate "$id")"; done
[ $# != 0 ] || {
    echo "no plugin here is code" >&2
    exit 1
}

# For what a module says when it fails, it holds the paths of its sources and of its libraries. Here
# they are the same everywhere, and tell nothing about the computer.
rust=/rustc/$(rustc -vV | sed -n 's/^commit-hash: //p')
between=$(printf '\037')
flags=--remap-path-prefix=$(rustc --print sysroot)/lib/rustlib/src/rust=$rust
flags=$flags$between--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry/src=/crates
flags=$flags$between--remap-path-prefix=$here=/plugins
flags=$flags$between--remap-path-prefix=$target=/target
CARGO_TARGET_DIR=$target CARGO_ENCODED_RUSTFLAGS=$flags \
    cargo build --release --locked --target wasm32-unknown-unknown "$@"

for id in $ids; do
    cp "$target/wasm32-unknown-unknown/release/$(crate "$id" | tr - _).wasm" "$into/$id.wasm"
done
