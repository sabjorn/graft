# Graft

## About

A browser extension for replacing the UI and UX on any website using
[A2UI](https://a2ui.org). Graft extracts a semantic model of the page, re-expresses it as an
A2UI surface, and renders that in place of the site — and the whole thing can be driven from
an external Claude Code session over Chrome's native CDP WebMCP domain.

## Try it

```sh
./scripts/build.sh                # -> dist/chromium/
python3 scripts/dev-chrome.py     # launch Chrome and load the extension
python3 scripts/webmcp.py --url https://bandcamp.com list
python3 scripts/webmcp.py --url https://bandcamp.com invoke graft_take_over '{}'
```

Right-click anything on the re-rendered page to remove, move, save, export or import.

See [CLAUDE.md](CLAUDE.md) for the layout, the verification setup, and the parts of A2UI and
WebMCP that are not what the documentation suggests.

## Status

MVP, tracked in [#1](https://github.com/sabjorn/graft/issues/1). Chromium only.
