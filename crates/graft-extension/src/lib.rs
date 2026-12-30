//! The extension itself: the service-worker and content-script entry points, the Leptos mount
//! and WebMCP tool registration.
//!
//! Compiled to a single `cdylib` for `wasm32-unknown-unknown`. Both execution contexts share
//! one wasm module and pick their entry point from JS; see `extension/` for the manifest and
//! the two bootstraps.

#![cfg(target_arch = "wasm32")]

mod state;
mod webmcp;

use leptos::prelude::*;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::wasm_bindgen;

/// Marker attribute the content script writes onto `<html>` once its wasm is live.
///
/// Content-script `console` output lands in an isolated world that CDP does not surface, so a
/// DOM marker is what makes "the wasm actually instantiated here" observable from a test.
const CONTENT_MARKER: &str = "data-graft-content";

/// Id of the host element the Leptos tree is mounted into.
///
/// The takeover (D12-D14) replaces the page wholesale; until then the mount is a self-contained
/// element appended to `<body>` so it cannot be confused with site markup.
const MOUNT_ID: &str = "graft-root";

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

    mount(&document);
    // WebMCP is flag-gated, so absence is routine and must not break the mount above.
    let _ = webmcp::register();

    // Extraction waits for the DOM to settle (B6) and re-runs on change, so it runs as a
    // detached task rather than blocking the mount.
    wasm_bindgen_futures::spawn_local(state::watch());

    banner
}

/// Appends the mount host to `<body>` and mounts the Leptos tree into it.
fn mount(document: &web_sys::Document) {
    let (Ok(host), Some(body)) = (document.create_element("div"), document.body()) else {
        return;
    };
    let _ = host.set_attribute("id", MOUNT_ID);
    if body.append_child(&host).is_err() {
        return;
    }

    let Ok(host) = host.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    // The handle unmounts the tree on drop, and the mount must outlive this function.
    leptos::mount::mount_to(host, Probe).forget();
}

/// A3's probe: a trivial reactive component, enough to prove Leptos runs in a content script.
#[component]
fn Probe() -> impl IntoView {
    let (clicks, set_clicks) = signal(0_u32);

    view! {
        <section data-graft-leptos="mounted">
            <p data-graft-clicks=move || clicks.get().to_string()>
                "graft: leptos alive, clicks: " {move || clicks.get()}
            </p>
            <button on:click=move |_| set_clicks.update(|n| *n += 1)>"click"</button>
        </section>
    }
}
