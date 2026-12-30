#!/usr/bin/env python3
"""Drive the CDP `WebMCP` domain against the page Graft is running on.

This is the verification harness for H23/H24: list the tools a page has registered, and
invoke one. Chrome must be running with `--enable-blink-features=WebMCP` (see dev-chrome.py).

    python3 scripts/webmcp.py list
    python3 scripts/webmcp.py invoke <tool-name> '{"some": "input"}'

Requires `websockets` (`pip install websockets`).
"""

from __future__ import annotations

import argparse
import json
import sys
import time
import urllib.request
from typing import Any

from websockets.sync.client import connect

HOST = "http://127.0.0.1:9222"


class Cdp:
    """A CDP connection to the browser target, with flat sessions onto page targets."""

    def __init__(self) -> None:
        with urllib.request.urlopen(f"{HOST}/json/version", timeout=5) as fh:
            self.ws = connect(json.load(fh)["webSocketDebuggerUrl"], max_size=None)
        self.counter = 0
        self.events: list[dict[str, Any]] = []

    def send(self, method: str, params: dict | None = None, session: str | None = None) -> dict:
        self.counter += 1
        message = {"id": self.counter, "method": method, "params": params or {}}
        if session:
            message["sessionId"] = session
        self.ws.send(json.dumps(message))
        while True:
            reply = json.loads(self.ws.recv())
            if reply.get("id") != self.counter:
                self.events.append(reply)
                continue
            if "error" in reply:
                raise SystemExit(f"{method}: {reply['error']}")
            return reply.get("result", {})

    def await_event(self, method: str, match: dict, timeout: float = 10.0) -> dict:
        for event in self.events:
            if event.get("method") == method and all(event["params"].get(k) == v for k, v in match.items()):
                return event["params"]
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            event = json.loads(self.ws.recv())
            self.events.append(event)
            if event.get("method") == method and all(event["params"].get(k) == v for k, v in match.items()):
                return event["params"]
        raise SystemExit(f"timed out waiting for {method}")


def attach_to_page(cdp: Cdp, url_prefix: str | None) -> str:
    with urllib.request.urlopen(f"{HOST}/json", timeout=5) as fh:
        pages = [t for t in json.load(fh) if t["type"] == "page"]
    if url_prefix:
        pages = [t for t in pages if t["url"].startswith(url_prefix)]
    if not pages:
        raise SystemExit("no matching page target")
    return cdp.send("Target.attachToTarget", {"targetId": pages[0]["id"], "flatten": True})["sessionId"]


def tools(cdp: Cdp, session: str) -> list[dict]:
    """Tools arrive as `WebMCP.toolsAdded` events replayed on enable, not as a return value."""
    cdp.send("WebMCP.enable", {}, session=session)
    found: list[dict] = []
    for event in cdp.events:
        if event.get("method") == "WebMCP.toolsAdded":
            found.extend(event["params"]["tools"])
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", help="only consider pages whose URL starts with this")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("list")
    invoke = sub.add_parser("invoke")
    invoke.add_argument("tool")
    invoke.add_argument("input", nargs="?", default="{}")
    args = parser.parse_args()

    cdp = Cdp()
    session = attach_to_page(cdp, args.url)
    registered = tools(cdp, session)

    if args.command == "list":
        print(json.dumps([{k: t[k] for k in ("name", "description", "inputSchema")} for t in registered], indent=2))
        return 0

    match = next((t for t in registered if t["name"] == args.tool), None)
    if match is None:
        raise SystemExit(f"no tool named {args.tool}; have {[t['name'] for t in registered]}")

    # `invokeTool` wants exactly one of toolId/toolName, an object (not a string) for `input`,
    # and the frameId the tool was registered from. It returns only an invocationId; the
    # actual output arrives as a `WebMCP.toolResponded` event.
    invocation = cdp.send(
        "WebMCP.invokeTool",
        {"frameId": match["frameId"], "toolId": match["toolId"], "input": json.loads(args.input)},
        session=session,
    )["invocationId"]
    print(json.dumps(cdp.await_event("WebMCP.toolResponded", {"invocationId": invocation}), indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
