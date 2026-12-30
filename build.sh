#!/bin/sh
# Build the WebAssembly core into web/.
set -e
cd "$(dirname "$0")"
# Keep local paths out of the binary.
sep=$(printf '\037')
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home${sep}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo${sep}--remap-path-prefix=$PWD=/x68k-online-rs"
export CARGO_ENCODED_RUSTFLAGS
cargo build --release --locked -p x68k-wasm --target wasm32-unknown-unknown
cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/x68k_wasm.wasm" web/x68k.wasm
