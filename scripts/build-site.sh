#!/usr/bin/env bash
# Build the static site: the core compiled to WebAssembly plus the page shell.
# Needs: rustup target wasm32-unknown-unknown, and wasm-bindgen-cli at the version pinned in
# crates/adapters/web/Cargo.toml (cargo install wasm-bindgen-cli --version 0.2.130 --locked).
#
#   OUT                     output folder name in the repo root (default: site)
#   NANNY_GDRIVE_CLIENT_ID  Google OAuth client id to build in. Empty or unset: no Google Drive
#                           section and no network calls after loading. Cargo rebuilds when it
#                           changes.
#   NANNY_API_URL, NANNY_COGNITO_DOMAIN, NANNY_COGNITO_CLIENT_ID
#                           The encrypted AWS copy (see infra/README.md). All three set: the
#                           "Cloud copy" section and her page are built in, and the page's
#                           connect-src allows those two origins. Any unset: no cloud code runs.
#   NANNY_MOVED_TO          The site's new address (https://...). Set: the page carries a notice
#                           that it moved, with a link there and a nudge to download a backup.
#                           Used for the old GitHub Pages copy after the move to AWS.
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
export NANNY_API_URL="${NANNY_API_URL:-}" NANNY_COGNITO_DOMAIN="${NANNY_COGNITO_DOMAIN:-}"
export NANNY_COGNITO_CLIENT_ID="${NANNY_COGNITO_CLIENT_ID:-}"
cloud=""
if [[ -n "$NANNY_API_URL" && -n "$NANNY_COGNITO_DOMAIN" && -n "$NANNY_COGNITO_CLIENT_ID" ]]; then
  origin_re='^https://[A-Za-z0-9.-]+$'
  for o in "${NANNY_API_URL%/}" "${NANNY_COGNITO_DOMAIN%/}"; do
    if [[ ! "$o" =~ $origin_re ]]; then
      echo "NANNY_API_URL and NANNY_COGNITO_DOMAIN must be https origins (got '$o')" >&2
      exit 1
    fi
  done
  cloud="${NANNY_API_URL%/} ${NANNY_COGNITO_DOMAIN%/}"
fi
cargo build -p nanny_web --release --target wasm32-unknown-unknown
rm -rf "$OUT"
mkdir -p "$OUT/pkg"
wasm-bindgen --target web --no-typescript --out-dir "$OUT/pkg" \
  target/wasm32-unknown-unknown/release/nanny_web.wasm
cp site-src/* "$OUT/"
if [[ -n "$cloud" ]]; then
  # The page may call the API and Cognito's token endpoint; nothing else is added.
  sed -i.bak "s#connect-src 'self' https://www.googleapis.com;#connect-src 'self' https://www.googleapis.com $cloud;#" "$OUT/index.html"
  rm -f "$OUT/index.html.bak"
  grep -q "$cloud" "$OUT/index.html" || { echo "could not add the cloud origins to the CSP" >&2; exit 1; }
fi
if [[ -n "${NANNY_MOVED_TO:-}" ]]; then
  if [[ ! "$NANNY_MOVED_TO" =~ ^https://[A-Za-z0-9.-]+(/[A-Za-z0-9._/-]*)?$ ]]; then
    echo "NANNY_MOVED_TO must be an https address (got '$NANNY_MOVED_TO')" >&2
    exit 1
  fi
  notice="<p class=\"moved no-print\" role=\"alert\">This page has moved to <a href=\"$NANNY_MOVED_TO\">$NANNY_MOVED_TO</a>. Download a backup on the <a href=\"#/backup\">Backup</a> page, then import it there. Your weeks stay in this browser until you do.</p>"
  # The address is checked above, so it holds no quote, "|" or "&".
  sed -i.bak "s|<div id=\"flash\" class=\"no-print\"></div>|$notice<div id=\"flash\" class=\"no-print\"></div>|" "$OUT/index.html"
  rm -f "$OUT/index.html.bak"
  grep -q 'class="moved' "$OUT/index.html" || { echo "could not add the moved notice" >&2; exit 1; }
fi
touch "$OUT/.nojekyll"
if [[ -n "$NANNY_GDRIVE_CLIENT_ID" ]]; then drive="Google Drive available"; else drive="no Google Drive"; fi
if [[ -n "$cloud" ]]; then drive="$drive, cloud copy at $cloud"; fi
echo "Built $OUT/ ($(du -sh "$OUT" | cut -f1), $drive). Serve it with: python3 -m http.server -d $OUT 8000"
