#!/usr/bin/env python3
"""Capture real surfaces from the target sites into graft-core's test fixtures.

C11 asks that each target site produce a surface with no unmapped components. Capturing the
real output and checking it into a test turns that from an eyeball check into one that fails
in CI when the emitter regresses.

    python3 scripts/capture-fixtures.py            # all target sites
    python3 scripts/capture-fixtures.py bandcamp   # just one

Chrome must be running with the extension loaded; see dev-chrome.py.
"""

from __future__ import annotations

import json
import pathlib
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "crates" / "graft-core" / "tests" / "fixtures"

SITES = {
    "bandcamp": "https://bandcamp.com/",
    "reddit": "https://www.reddit.com/r/rust/",
    "soundcloud": "https://soundcloud.com/discover",
}


def cdp_navigate(url: str) -> None:
    subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "navigate.py"), url],
        check=True,
    )


def capture(name: str, url: str) -> None:
    print(f"==> {name}: {url}")
    cdp_navigate(url)
    # The settle heuristic needs time, and these are the slowest pages we target.
    time.sleep(12)

    origin = "/".join(url.split("/")[:3])
    result = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "webmcp.py"), "--url", origin, "invoke", "graft_read_surface", "{}"],
        check=True,
        capture_output=True,
        text=True,
    )
    payload = json.loads(result.stdout)
    text = payload["output"]["content"][0]["text"]
    if not text.lstrip().startswith("{"):
        raise SystemExit(f"{name}: tool returned an error: {text[:200]}")

    surface = json.loads(text)
    FIXTURES.mkdir(parents=True, exist_ok=True)
    out = FIXTURES / f"{name}.surface.json"
    out.write_text(json.dumps(surface, indent=2, sort_keys=False) + "\n")
    count = len(surface["createSurface"]["components"])
    print(f"    wrote {out.relative_to(ROOT)} ({count} components, {out.stat().st_size // 1024} KiB)")


def main() -> int:
    wanted = sys.argv[1:] or list(SITES)
    for name in wanted:
        if name not in SITES:
            raise SystemExit(f"unknown site {name}; have {list(SITES)}")
        capture(name, SITES[name])
    return 0


if __name__ == "__main__":
    sys.exit(main())
