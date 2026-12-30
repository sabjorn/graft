//! Per-page state: the extracted page model, and the extraction that produces it.
//!
//! Lives in a thread-local because a content script owns exactly one document, and the WebMCP
//! tools need to read the model from a callback with no path to carry state along.

use std::cell::RefCell;

use crate::takeover::{Takeover, take_over};

use graft_core::PageModel;
use graft_core::emit::emit_surface;
use graft_core::mutate::{self, Direction};
use graft_dom::{SettleOptions, current_url, sleep_ms, wait_for_change, wait_for_settled_dom};
use serde_json::Value;

thread_local! {
    static PAGE_MODEL: RefCell<Option<PageModel>> = const { RefCell::new(None) };
    static SURFACE: RefCell<Option<Value>> = const { RefCell::new(None) };
    static TAKEOVER: RefCell<Option<Takeover>> = const { RefCell::new(None) };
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

        // After takeover the DOM is our own rendering, so re-extracting would model the
        // surface rather than the site and overwrite the real page model with it.
        if is_taken_over() {
            return;
        }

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

/// Whether the page has been taken over.
pub fn is_taken_over() -> bool {
    TAKEOVER.with_borrow(Option::is_some)
}

/// Removes a component and re-renders from the map (E15/E16).
///
/// # Errors
/// If the page is not taken over, or the component cannot be removed.
pub fn edit_remove(id: &str) -> Result<String, String> {
    apply(|surface| mutate::remove(surface, id).map_err(|e| e.to_string()))?;
    Ok(format!("removed {id}"))
}

/// Moves a component among its siblings and re-renders from the map (E15/E16).
///
/// # Errors
/// If the page is not taken over, or the component cannot be moved.
pub fn edit_move(id: &str, direction: Direction) -> Result<String, String> {
    apply(|surface| {
        mutate::move_among_siblings(surface, id, direction).map_err(|e| e.to_string())
    })?;
    Ok(format!("moved {id}"))
}

/// Moves a component under a new parent and re-renders from the map.
///
/// # Errors
/// If the page is not taken over, or the component cannot be moved.
pub fn edit_move_to(id: &str, parent: &str, index: usize) -> Result<String, String> {
    apply(|surface| mutate::move_to(surface, id, parent, index).map_err(|e| e.to_string()))?;
    Ok(format!("moved {id} into {parent} at {index}"))
}

/// Applies an edit to the component map, then re-renders the page from it.
///
/// E16 in one function: the edit is a change to the map, and what the user sees afterwards
/// comes from re-running the renderer over the new map. Nothing patches the DOM, so an edited
/// page and a freshly rendered one are the same thing — which is what keeps the result
/// exportable and persistable.
///
/// The edit is applied to a copy and only committed once the re-render succeeds, so a
/// mutation the renderer rejects leaves the page as it was rather than blanking it.
fn apply(edit: impl FnOnce(&mut Value) -> Result<(), String>) -> Result<(), String> {
    if !is_taken_over() {
        return Err("the page has not been taken over, so there is nothing to edit".to_owned());
    }
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;

    let mut candidate = SURFACE.with_borrow(Clone::clone).ok_or("no surface")?;
    edit(&mut candidate)?;

    // Dropping the old handle unmounts the previous rendering; it has to happen before the
    // new mount, because the renderer refuses to mount a surface that is already mounted.
    TAKEOVER.with_borrow_mut(|slot| *slot = None);
    let live = take_over(&document, &candidate)?;

    TAKEOVER.with_borrow_mut(|slot| *slot = Some(live));
    SURFACE.with_borrow_mut(|slot| *slot = Some(candidate));
    Ok(())
}

/// Replaces the page with the rendered surface (D12).
///
/// # Errors
/// If extraction has not finished, or the surface cannot be rendered.
pub fn begin_takeover() -> Result<String, String> {
    if is_taken_over() {
        return Err("this page has already been taken over".to_owned());
    }
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;

    let surface = SURFACE
        .with_borrow(Clone::clone)
        .ok_or("the surface is not ready yet; the DOM has not settled")?;
    let components = surface["createSurface"]["components"]
        .as_array()
        .map_or(0, Vec::len);

    let live = take_over(&document, &surface)?;
    TAKEOVER.with_borrow_mut(|slot| *slot = Some(live));

    // Re-extracting now would walk the surface we just rendered, so the watch loop is left
    // holding the model of the original page -- which is the one that matters.
    Ok(format!(
        "took over the page: {components} components rendered"
    ))
}
