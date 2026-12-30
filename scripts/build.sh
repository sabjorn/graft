#!/usr/bin/env bash
# Builds the unpacked extension into dist/chromium/.
#
# Oxichrome cannot emit content scripts (no `#[content_script]` macro, no `content_scripts`
# key in its generated manifest), and Graft is a content script by definition, so the
# manifest and the two bootstraps in extension/ are hand-written and this script does the
# packaging Oxichrome would otherwise have done.
set -euo pipefail

cd "$(dirname "$0")/.."

PROFILE="${1:-dev}"
case "$PROFILE" in
  dev) WASM_PACK_PROFILE=--dev ;;
  release) WASM_PACK_PROFILE=--release ;;
  *) echo "usage: $0 [dev|release]" >&2; exit 2 ;;
esac

OUT=dist/chromium
rm -rf "$OUT"
mkdir -p "$OUT/wasm"

wasm-pack build crates/graft-extension \
  --target web \
  --no-typescript \
  --out-dir "$PWD/$OUT/wasm" \
  --out-name graft_extension \
  "$WASM_PACK_PROFILE"

# wasm-pack drops a package.json and .gitignore in the out dir; neither belongs in a loaded
# extension.
rm -f "$OUT/wasm/package.json" "$OUT/wasm/.gitignore"

cp extension/manifest.json extension/background.js extension/content-loader.js extension/content.js "$OUT/"

echo "built $OUT"
