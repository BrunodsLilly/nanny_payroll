#!/usr/bin/env bash
# Build the static site: the core compiled to WebAssembly plus the page shell.
# Needs: rustup target wasm32-unknown-unknown, and wasm-bindgen-cli at the version pinned in
# crates/adapters/web/Cargo.toml (cargo install wasm-bindgen-cli --version 0.2.130 --locked).
#
#   OUT                     output folder name in the repo root (default: site)
#   NANNY_GDRIVE_CLIENT_ID  Google OAuth client id to build in. Empty or unset: no Google Drive
#                           section and no network calls after loading. Cargo rebuilds when it
#                           changes.
#
# Examples: ./scripts/build-site.sh
#           OUT=site-drive NANNY_GDRIVE_CLIENT_ID=test-client-id.apps.googleusercontent.com ./scripts/build-site.sh
set -euo pipefail
cd "$(dirname "$0")/.."
OUT="${OUT:-site}"
if [[ ! "$OUT" =~ ^site[A-Za-z0-9_-]*$ ]]; then
  echo "OUT must be a folder name starting with 'site' (got '$OUT')" >&2
  exit 1
fi
export NANNY_GDRIVE_CLIENT_ID="${NANNY_GDRIVE_CLIENT_ID:-}"
cargo build -p nanny_web --release --target wasm32-unknown-unknown
rm -rf "$OUT"
mkdir -p "$OUT/pkg"
wasm-bindgen --target web --no-typescript --out-dir "$OUT/pkg" \
  target/wasm32-unknown-unknown/release/nanny_web.wasm
cp site-src/* "$OUT/"
touch "$OUT/.nojekyll"
if [[ -n "$NANNY_GDRIVE_CLIENT_ID" ]]; then drive="Google Drive available"; else drive="no Google Drive"; fi
echo "Built $OUT/ ($(du -sh "$OUT" | cut -f1), $drive). Serve it with: python3 -m http.server -d $OUT 8000"
