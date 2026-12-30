//! Per-page state: the extracted page model, and the extraction that produces it.
//!
//! Lives in a thread-local because a content script owns exactly one document, and the WebMCP
//! tools need to read the model from a callback with no path to carry state along.

use std::cell::RefCell;

use graft_core::PageModel;
use graft_core::emit::emit_surface;
use graft_dom::{SettleOptions, current_url, sleep_ms, wait_for_change, wait_for_settled_dom};
use serde_json::Value;

thread_local! {
    static PAGE_MODEL: RefCell<Option<PageModel>> = const { RefCell::new(None) };
    static SURFACE: RefCell<Option<Value>> = const { RefCell::new(None) };
}

/// The surface id every page gets. One page, one surface.
pub const SURFACE_ID: &str = "graft";

/// Shortest gap between two extractions.
///
/// Walking a page the size of Reddit is not free, and a chatty page — a feed polling for new
/// posts, a progress bar, an ad rotating — mutates continuously. Without a floor the watch
/// loop would re-extract as fast as it can walk.
const MIN_EXTRACT_INTERVAL_MS: i32 = 1_000;

/// Watches the page, extracting each time it settles.
///
/// A single extraction at load is not enough for the target sites. Reddit serves a JS
/// challenge first and paints its real content afterwards; SoundCloud and Reddit both navigate
/// without reloading, so the content script keeps running across what the user experiences as
/// a new page. Both cases produce a model describing a page that is no longer there, so this
/// re-extracts instead of running once.
pub async fn watch() {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };

    loop {
        let _ = wait_for_settled_dom(&document, &SettleOptions::default()).await;
        let model = graft_dom::extract(&document);
        publish(&document, &model);
        let surface = emit_surface(&model, SURFACE_ID);
        PAGE_MODEL.with_borrow_mut(|slot| *slot = Some(model));
        SURFACE.with_borrow_mut(|slot| *slot = Some(surface));

        let url = current_url(&document);
        if wait_for_change(&document, &url).await.is_err() {
            return;
        }
        if sleep_ms(MIN_EXTRACT_INTERVAL_MS).await.is_err() {
            return;
        }
    }
}

/// B8: makes the extraction result observable from the page itself.
///
/// The full model goes out over WebMCP, but a count on `<html>` is what lets a test assert
/// that extraction happened at all without standing up a tool call.
fn publish(document: &web_sys::Document, model: &PageModel) {
    if let Some(root) = document.document_element() {
        let _ = root.set_attribute("data-graft-blocks", &model.blocks.len().to_string());
        let _ = root.set_attribute("data-graft-notes", &model.notes.len().to_string());
    }
}

/// The current page model, if extraction has finished.
pub fn page_model<T>(f: impl FnOnce(Option<&PageModel>) -> T) -> T {
    PAGE_MODEL.with_borrow(|slot| f(slot.as_ref()))
}

/// The current `createSurface` message, if extraction has finished.
pub fn surface<T>(f: impl FnOnce(Option<&Value>) -> T) -> T {
    SURFACE.with_borrow(|slot| f(slot.as_ref()))
}
