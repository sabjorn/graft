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

`--enable-features=WebMCPTesting,DevToolsWebMCPSupport` is what exposes WebMCP; it is
flag-gated and has moved before, so check the spelling against the running Chrome rather than
trusting docs.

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
