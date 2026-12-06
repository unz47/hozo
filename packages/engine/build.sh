#!/bin/sh
# 変換の中身を WASM にして、エディタの画面から読める場所に置く。
# 要るもの：rustup target add wasm32-unknown-unknown、cargo install wasm-bindgen-cli --version 0.2.130
set -eu
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown --lib
wasm-bindgen --target web --out-dir ../../apps/web/src/engine-pkg \
  target/wasm32-unknown-unknown/release/engine.wasm
