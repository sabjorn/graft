//! DOM traversal: walks a live document into [`graft_core`]'s page model.
//!
//! This crate is wasm-only — everything in it talks to `web-sys`. Logic that does not need a
//! live document belongs in `graft-core`, where it can be unit-tested on the host.

#![cfg(target_arch = "wasm32")]
