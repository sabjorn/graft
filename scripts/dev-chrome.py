#!/usr/bin/env python3
"""Launch the dedicated debug Chrome and load dist/chromium into it.

Chrome 159 silently ignores `--load-extension` (and neither
`--disable-features=DisableLoadExtensionCommandLineSwitch` nor
`--enable-unsafe-extension-debugging` revives it), so the extension is installed over CDP
with `Extensions.loadUnpacked` instead. Chrome also refuses remote debugging on the default
profile, hence the dedicated `.chrome-profile`.

Requires `websockets` (`pip install websockets`). Pass `--reload` to install into an
already-running instance instead of starting a new one.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess
import sys
import time
import urllib.error
import urllib.request

from websockets.sync.client import connect

ROOT = pathlib.Path(__file__).resolve().parent.parent
DIST = ROOT / "dist" / "chromium"
PROFILE = ROOT / ".chrome-profile"
PORT = 9222
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"


def browser_ws(timeout: float = 20.0) -> str:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{PORT}/json/version", timeout=2) as fh:
                return json.load(fh)["webSocketDebuggerUrl"]
        except (urllib.error.URLError, TimeoutError, ConnectionError):
            time.sleep(0.25)
    raise SystemExit(f"no CDP endpoint on port {PORT}")


def load_unpacked(path: pathlib.Path) -> str:
    with connect(browser_ws(), max_size=None) as ws:
        ws.send(json.dumps({"id": 1, "method": "Extensions.loadUnpacked", "params": {"path": str(path)}}))
        while True:
            message = json.loads(ws.recv())
            if message.get("id") != 1:
                continue
            if "error" in message:
                raise SystemExit(f"Extensions.loadUnpacked failed: {message['error']}")
            return message["result"]["id"]


def launch() -> None:
    subprocess.Popen(
        [
            CHROME,
            f"--user-data-dir={PROFILE}",
            f"--remote-debugging-port={PORT}",
            # WebMCP is a Blink runtime feature. Note it is *not* `--enable-features`:
            # there is no `WebMCPTesting` or `DevToolsWebMCPSupport` feature in Chrome 159.
            # This switch is what makes `document.modelContext` exist and what enables the
            # CDP `WebMCP` domain.
            "--enable-blink-features=WebMCP",
            "--no-first-run",
            "--no-default-browser-check",
            "about:blank",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reload", action="store_true", help="install into a running instance")
    args = parser.parse_args()

    if not (DIST / "manifest.json").is_file():
        raise SystemExit(f"{DIST} is not built; run scripts/build.sh first")
    if not args.reload:
        launch()

    print(f"loaded {DIST} as extension {load_unpacked(DIST)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
