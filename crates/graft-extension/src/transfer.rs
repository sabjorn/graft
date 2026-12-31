//! Export and import of designs as A2UI files (G21/G22).
//!
//! What leaves Graft is the surface and nothing else — no version header, no URL pattern, no
//! saved-at. An exported file is something any A2UI renderer can consume, and the pattern is
//! chosen on the way back in instead.

use graft_core::surface::check;
use serde_json::Value;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

/// Downloads `surface` as a JSON file.
///
/// # Errors
/// If the browser refuses the blob or the download.
pub fn export(document: &web_sys::Document, surface: &Value) -> Result<String, String> {
    let text = serde_json::to_string_pretty(surface)
        .map_err(|e| format!("could not serialise the surface: {e}"))?;

    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(&text));
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("application/json");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options)
        .map_err(|e| format!("could not build the file: {e:?}"))?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|e| format!("could not build a download link: {e:?}"))?;

    let anchor = document
        .create_element("a")
        .map_err(|e| format!("could not create the link: {e:?}"))?
        .dyn_into::<web_sys::HtmlAnchorElement>()
        .map_err(|_| "link element is not an anchor".to_owned())?;
    anchor.set_href(&url);
    anchor.set_download(&filename(document));
    anchor.click();

    // The object URL pins the blob in memory until it is revoked, and the click has already
    // taken what it needs by the time this runs.
    let _ = web_sys::Url::revoke_object_url(&url);

    Ok(format!("exported {} bytes of A2UI", text.len()))
}

/// A filename derived from the page, so a folder of exports stays navigable.
fn filename(document: &web_sys::Document) -> String {
    let host = document
        .location()
        .and_then(|location| location.hostname().ok())
        .unwrap_or_default();
    let host = host.trim_start_matches("www.").replace('.', "-");
    if host.is_empty() {
        "graft-design.a2ui.json".to_owned()
    } else {
        format!("{host}.a2ui.json")
    }
}

/// Parses an imported file into a surface.
///
/// # Errors
/// If the text is not JSON, or is JSON that is not a usable surface.
pub fn parse_import(text: &str) -> Result<Value, String> {
    let surface: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    check(&surface).map_err(|e| format!("not a usable A2UI surface: {e}"))?;
    Ok(surface)
}

/// Opens a file picker and hands the chosen file's text to `then`.
///
/// # Errors
/// If the browser refuses the input element.
pub fn pick_file(
    document: &web_sys::Document,
    then: impl Fn(String) + 'static,
) -> Result<(), JsValue> {
    // Shared because the callback outlives this call twice over: once in the change handler,
    // and again in the async read it spawns.
    let then = std::rc::Rc::new(then);
    let input = document
        .create_element("input")?
        .dyn_into::<web_sys::HtmlInputElement>()?;
    input.set_type("file");
    input.set_accept("application/json,.json");
    // Kept out of the layout: this element exists only to raise the picker.
    input.set_attribute("style", "display: none")?;

    let on_change = {
        let input = input.clone();
        let then = std::rc::Rc::clone(&then);
        Closure::<dyn Fn()>::new(move || {
            let Some(file) = input.files().and_then(|files| files.get(0)) else {
                return;
            };
            let then = std::rc::Rc::clone(&then);
            wasm_bindgen_futures::spawn_local(async move {
                match wasm_bindgen_futures::JsFuture::from(file.text()).await {
                    Ok(text) => then(text.as_string().unwrap_or_default()),
                    Err(error) => {
                        web_sys::console::warn_1(
                            &format!("graft: could not read: {error:?}").into(),
                        );
                    }
                }
            });
        })
    };
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();

    input.click();
    Ok(())
}
