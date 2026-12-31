//! DOM traversal: walks a live document into [`graft_core`]'s page model.
//!
//! This crate is wasm-only — everything in it talks to `web-sys`. It deliberately does no
//! classification: it produces a [`RawNode`] tree and hands it to `graft-core`, so that every
//! judgement about what a page *means* stays unit-testable on the host.

#![cfg(target_arch = "wasm32")]

mod settle;
mod walk;

pub use settle::{
    SettleOptions, Settled, current_url, sleep_ms, wait_for_change, wait_for_settled_dom,
};
pub use walk::{extract, walk_document};
