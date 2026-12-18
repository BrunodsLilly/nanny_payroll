#!/usr/bin/env bash
# Build the static site into ./site: the core compiled to WebAssembly plus the page shell.
# Needs: rustup target wasm32-unknown-unknown, and wasm-bindgen-cli at the version pinned in
# crates/adapters/web/Cargo.toml (cargo install wasm-bindgen-cli --version 0.2.130 --locked).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p nanny_web --release --target wasm32-unknown-unknown
rm -rf site
mkdir -p site/pkg
wasm-bindgen --target web --no-typescript --out-dir site/pkg \
  target/wasm32-unknown-unknown/release/nanny_web.wasm
cp site-src/* site/
touch site/.nojekyll
echo "Built site/ ($(du -sh site | cut -f1)). Serve it with: python3 -m http.server -d site 8000"
