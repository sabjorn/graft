//! The extension itself: the service-worker and content-script entry points, the Leptos mount
//! and WebMCP tool registration.
//!
//! Compiled to a single `cdylib` for `wasm32-unknown-unknown`. Both execution contexts share
//! one wasm module and pick their entry point from JS; see `extension/` for the manifest and
//! the two bootstraps.

#![cfg(target_arch = "wasm32")]

use wasm_bindgen::prelude::wasm_bindgen;

/// Marker attribute the content script writes onto `<html>` once its wasm is live.
///
/// Content-script `console` output lands in an isolated world that CDP does not surface, so a
/// DOM marker is what makes "the wasm actually instantiated here" observable from a test.
const CONTENT_MARKER: &str = "data-graft-content";

/// Service-worker entry point. Returns a banner so the caller can prove the module ran.
#[wasm_bindgen]
#[must_use]
pub fn start_background() -> String {
    console_error_panic_hook::set_once();
    format!("graft-background/{}", env!("CARGO_PKG_VERSION"))
}

/// Content-script entry point, run once per page at `document_idle`.
#[wasm_bindgen]
#[must_use]
pub fn start_content() -> String {
    console_error_panic_hook::set_once();
    let banner = format!("graft-content/{}", env!("CARGO_PKG_VERSION"));

    if let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let _ = root.set_attribute(CONTENT_MARKER, &banner);
    }

    banner
}
