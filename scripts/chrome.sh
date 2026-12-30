#!/usr/bin/env bash
# Launches the dedicated debug Chrome for Graft.
#
# A non-default profile is required: recent Chrome refuses remote debugging on the default
# one. The extension is loaded once by hand (see README) and persists in this profile.
set -euo pipefail

cd "$(dirname "$0")/.."

exec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
  --user-data-dir="$PWD/.chrome-profile" \
  --remote-debugging-port=9222 \
  --enable-blink-features=WebMCP \
  --no-first-run \
  --no-default-browser-check \
  "$@"
