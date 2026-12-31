# Graft

## About

A browser extension for replacing the UI and UX on any website using
[A2UI](https://a2ui.org). Graft extracts a semantic model of the page, re-expresses it as an
A2UI surface, and renders that in place of the site.

The design is driven from Claude Code. Graft registers its tools on the page with WebMCP;
Chrome publishes them over its CDP `WebMCP` domain; `chrome-devtools-mcp` surfaces them as
MCP tools. There is no server, bridge or transport of Graft's own.

## Running it

```sh
./scripts/build.sh      # -> dist/chromium/
./scripts/chrome.sh     # dedicated debug profile on port 9222
```

First run only — install the extension:
`chrome://extensions` → Developer mode → **Load unpacked** → pick `dist/chromium`.
It persists in `.chrome-profile`, so later runs just need `chrome.sh`.

Then open a site and ask Claude Code:

```
list the webmcp tools on the page
take over the page
remove component c42
add a Text saying "hello" under root at index 0
save the design
```

Right-clicking a rendered component also offers Remove, Move, Save, Export and Import.

`.mcp.json` configures `chrome-devtools-mcp` with `--categoryExperimentalWebmcp=true`, which
is what exposes `list_webmcp_tools` and `execute_webmcp_tool`. Without that flag the tools
are registered but invisible.

## Status

MVP, tracked in [#1](https://github.com/sabjorn/graft/issues/1). Chromium only.

See [CLAUDE.md](CLAUDE.md) for the layout and for the parts of A2UI and WebMCP that are not
what the documentation suggests.
