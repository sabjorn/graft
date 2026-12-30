//! The extension itself: Oxichrome entry points, the Leptos mount and WebMCP tool
//! registration.
//!
//! Compiled to a `cdylib` for `wasm32-unknown-unknown` and packaged by `cargo oxichrome build`.

#![cfg(target_arch = "wasm32")]
