#!/usr/bin/env bash
# Fails if anything outside graft-extension/src/webmcp.rs touches the WebMCP API.
#
# WebMCP is flag-gated and has already moved once (navigator -> document). Confining it to one
# file is what keeps the next move a single-file edit; this stops that eroding quietly.
set -euo pipefail

cd "$(dirname "$0")/.."

strays=$(grep -rln -e 'modelContext' -e 'registerTool' \
  --include='*.rs' crates/ \
  | grep -v '^crates/graft-extension/src/webmcp.rs$' || true)

if [ -n "$strays" ]; then
  echo "WebMCP references outside crates/graft-extension/src/webmcp.rs:" >&2
  echo "$strays" >&2
  exit 1
fi
