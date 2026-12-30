#!/usr/bin/env python3
"""Navigate the debug Chrome's first page target to a URL over CDP."""

from __future__ import annotations

import json
import sys
import urllib.request

from websockets.sync.client import connect

HOST = "http://127.0.0.1:9222"


def main() -> int:
    url = sys.argv[1]
    with urllib.request.urlopen(f"{HOST}/json", timeout=5) as fh:
        page = next(t for t in json.load(fh) if t["type"] == "page")
    with connect(page["webSocketDebuggerUrl"], max_size=None) as ws:
        ws.send(json.dumps({"id": 1, "method": "Page.navigate", "params": {"url": url}}))
        while json.loads(ws.recv()).get("id") != 1:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
