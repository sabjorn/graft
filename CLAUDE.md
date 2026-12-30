# Graft

A browser extension that re-skins any website using [A2UI](https://github.com/a2ui-project/a2ui).
In the MVP the design is driven from an external Claude Code session over Chrome's native CDP
WebMCP domain.

## Layout

| Crate | Target | Role |
|---|---|---|
| `graft-core` | host + wasm | Page model, classifier, A2UI emitter, storage records + migrations. Pure Rust, unit-testable. |
| `graft-dom` | wasm only | DOM traversal to page model (`web-sys`). |
| `graft-extension` | wasm `cdylib` | Oxichrome entry point, Leptos mount, WebMCP registration. |

Interesting logic belongs in `graft-core` so it can be tested with `cargo test` rather than a
browser.

## Target sites

The MVP is verified against three real pages, chosen for their different DOM shapes:

- **bandcamp.com** — server-rendered, the primary end-to-end demo target.
- **soundcloud.com** — SPA; URL changes without a reload.
- **reddit.com** — heavy use of `shreddit-*` custom elements and shadow roots.

## Lint policy

Clippy runs at `pedantic` (configured in `[workspace.lints.clippy]` at the workspace root;
member crates opt in with `[lints] workspace = true`). No `nursery`, no `restriction`.

Pedantic is noisy against Leptos and `wasm-bindgen`. When a lint is genuinely wrong for the
code, **allow the named lint with a one-line reason comment**, as narrowly scoped as possible:

```rust
// `web_sys` returns `Option` here for DOM reasons we cannot influence.
#[allow(clippy::missing_panics_doc, reason = "...")]
```

**Never blanket-allow `clippy::pedantic`** — not at the crate root, not in a module.

## Checks

Run before every commit (`pre-commit install` wires the first one into the git hook):

```sh
pre-commit run --all-files
cargo test --workspace
```

Tests are deliberately *not* a pre-commit hook, so commits stay fast and the hooks do not get
bypassed with `--no-verify`.

## Chrome for verification

Build, then launch the dedicated debug instance and install the unpacked extension:

```sh
./scripts/build.sh                # -> dist/chromium/
python3 scripts/dev-chrome.py     # launch + load; --reload for a running instance
```

Two things about this that are easy to get wrong:

- **`--load-extension` does not work.** Chrome 159 ignores it silently — no log line, no
  entry in `Secure Preferences`, nothing. `--disable-features=DisableLoadExtensionCommandLineSwitch`
  and `--enable-unsafe-extension-debugging` do not revive it. The extension is installed over
  CDP with `Extensions.loadUnpacked` instead, which is what `dev-chrome.py` does.
- **Remote debugging needs a non-default profile**, hence `--user-data-dir=.chrome-profile`.

Content-script `console` output lands in an isolated world that CDP does not surface, so
probes that need to be observable from a test write to the DOM instead.

## Why the manifest is hand-written

Oxichrome cannot emit content scripts: as of 0.2.0 there is no `#[content_script]` macro
(only `extension`, `background`, `on`, `popup`, `options_page`) and its generated manifest
has no `content_scripts` key or override hook. Graft *is* a content script, so `extension/`
holds a hand-written `manifest.json` plus the two bootstraps, and `scripts/build.sh` does the
packaging Oxichrome would have done. Its CSP choice was still worth having: extension pages
get `script-src 'self' 'wasm-unsafe-eval'`, which is confirmed sufficient for instantiating
wasm in both the service worker and a content script.

## A2UI emitter

Schemas are vendored verbatim from a2ui.org into `vendor/a2ui/` — `common_types.json` and the
Basic Catalog — and the C10/C11 tests validate against those rather than against our reading
of the spec. Re-capture the real-site fixtures with `python3 scripts/capture-fixtures.py`
after any emitter change.

Things the catalog does **not** let you do, each learned from a schema rejection:

- **There is no heading component.** `Text.variant` offers only `caption` and `body`, and
  `weight` is flex-grow within a Row or Column, *not* font weight — `"weight": "bold"` is a
  type error. Heading hierarchy is genuinely unrenderable in the Basic Catalog; the level is
  preserved in `@accessibility.label` so it is not simply discarded. Restoring it visually
  needs a custom catalog.
- **No anchor and no form.** A link is a borderless `Button` whose action context carries the
  href; a form is a `Column` whose submission target is kept as a caption.
- **Children are referenced by id, never nested inline.** The flat adjacency list is what
  makes manipulation a map edit rather than a tree rewrite.
- **Component ids are XID-based** (`^[\p{XID_Start}_][\p{XID_Continue}]*$`): no hyphens, no
  leading digit. Hence `c1`, `c2`, ….
- **Every input requires `value`**, and a literal there would be write-once, so inputs bind
  with `{"@path": "/fields/<name>"}` — which is also what populates `dataModel`.

**Schema validity is necessary but not sufficient.** `a2ui-runtime` enforces rules the schemas
do not — most sharply, it rejects any `@`-prefixed key except `@path` and `@call`, so
`@accessibility` passes the upstream `ComponentCommon` schema and is then refused at render
time. The symptom is a surface that validates, mounts and paints nothing, with the reason
reaching only the `on_error` callback. `tests/catalog/mod.rs` therefore runs every surface
through **both** the schemas and the real runtime.

When a takeover renders blank, read `data-graft-render-error` on `<html>` — renderer errors are
recorded there because content-script console output is invisible to CDP. Walk the error's
source chain; the outer `Display` is usually just "the runtime reported an error".

Two more things the renderer needs that are easy to miss: `HostBuilder::registry` must be given
`RendererRegistry::basic()` (without it every node is "a component type with no renderer" and
the host still reports success), and `on_outbound` is mandatory — the host refuses to build
without one.

## WebMCP

Flag-gated and known to move, so all of it lives in `crates/graft-extension/src/webmcp.rs`
and these are the facts as verified against **Chrome 159**, not as documented:

- The object is **`document.modelContext`**. `navigator.modelContext` does not exist.
  (Reports that `document.modelContext` was removed in Chrome 152 do not hold for 159.)
- It is enabled by the Blink runtime feature **`--enable-blink-features=WebMCP`**. There is
  no `WebMCPTesting` and no `DevToolsWebMCPSupport` feature; `--enable-features` is the wrong
  switch for this.
- **An isolated world shares the page's registry.** A content script can call
  `document.modelContext.registerTool()` and the tool is visible both to the main world and
  to an agent driving the page. This is what makes Graft's tool surface possible at all.

All of Graft's tools, which is the whole agent-facing surface:

| Tool | What it does |
|---|---|
| `graft_read_page_model` | The semantic model of the page — the extraction result, not the DOM. |
| `graft_read_surface` | The generated `createSurface`: component map plus data model. |
| `graft_take_over` | Strips the page and renders the surface in its place. |
| `graft_add_component` | Adds a Basic Catalog component under a parent; Graft allocates the id. |
| `graft_remove_component` | Removes a component, its orphaned subtree, and any parent that required it. |
| `graft_move_component` | Moves a component one position among its siblings. |
| `graft_move_component_to` | Reparents a component at an index. |
| `graft_save_design` / `graft_forget_design` | Persist or drop a design for a URL pattern. |
| `graft_export_design` / `graft_import_design` | A2UI in and out as files. |
| `graft_echo` | Liveness probe. |

Every edit re-renders from the component map, so the DOM is never patched directly.

Drive it with `scripts/webmcp.py`:

```sh
python3 scripts/webmcp.py --url https://example.com list
python3 scripts/webmcp.py --url https://example.com invoke graft_echo '{"text":"hi"}'
```

Quirks of the CDP `WebMCP` domain that cost time to rediscover:

- There is no `getTools` command. `WebMCP.enable` replays the current tools as
  `WebMCP.toolsAdded` events; that is the only way to list them.
- `WebMCP.invokeTool` needs `frameId`, **exactly one** of `toolId`/`toolName`, and an
  `input` **object** — not a JSON string.
- `invokeTool` returns only an `invocationId`. The output arrives separately as a
  `WebMCP.toolResponded` event carrying `status` and `output`.
