#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo +stable fmt --all -- --check
RUSTFLAGS="-D warnings" cargo test --workspace --all-targets
cargo +stable clippy --workspace --all-targets -- -D warnings
cargo +stable clippy -p dldtool-wasm --target wasm32-unknown-unknown -- -D warnings
RUSTFLAGS="-D warnings" cargo +stable build -p dldtool-wasm --target wasm32-unknown-unknown
"${WASM_BINDGEN:-target/wasm-tools/bin/wasm-bindgen}" target/wasm32-unknown-unknown/debug/dldtool_wasm.wasm --target web --out-dir target/web-pkg
node --test crates/dldtool-transport/tests/web_serial.mjs crates/dldtool-wasm/tests/browser.mjs
