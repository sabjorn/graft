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

Recent Chrome refuses remote debugging on the default profile, so use a dedicated instance and
reuse it throughout:

```sh
/Applications/Google\ Chrome.app/Contents/MacOS/Google\ Chrome \
  --user-data-dir=.chrome-profile \
  --remote-debugging-port=9222 \
  --enable-features=WebMCPTesting,DevToolsWebMCPSupport \
  --load-extension=dist/chromium
```

Build the extension with `cargo oxichrome build` (output: `dist/chromium/`).
