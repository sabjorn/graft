//! The extension itself: the service-worker and content-script entry points, the takeover and
//! WebMCP tool registration.
//!
//! Compiled to a single `cdylib` for `wasm32-unknown-unknown`. Both execution contexts share
//! one wasm module and pick their entry point from JS; see `extension/` for the manifest and
//! the two bootstraps.

#![cfg(target_arch = "wasm32")]

mod menu;
mod state;
mod storage;
mod takeover;
mod transfer;
mod webmcp;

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

    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return banner;
    };

    if let Some(root) = document.document_element() {
        let _ = root.set_attribute(CONTENT_MARKER, &banner);
    }

    // WebMCP is flag-gated, so absence is routine and must not break extraction.
    let _ = webmcp::register();

    // Installed up front rather than at takeover: the handler checks for itself whether the
    // page is ours, and a re-render would otherwise have to re-install it every time.
    let _ = menu::install(&document);

    // Extraction waits for the DOM to settle (B6) and re-runs on change, so it runs as a
    // detached task rather than blocking the entry point.
    wasm_bindgen_futures::spawn_local(state::watch());

    banner
}
