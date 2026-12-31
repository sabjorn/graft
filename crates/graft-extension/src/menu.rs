//! The right-click menu on a rendered component (E15).
//!
//! Every entry here is a call into `graft_core::mutate`, followed by a re-render from the
//! component map. Nothing in this file edits the DOM of the surface — it only puts up its own
//! menu element and takes it down again.

use graft_core::mutate::Direction;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

use crate::state;
use crate::takeover::MOUNT_ID;

/// Id of the menu element itself, so it can be found and dismissed.
const MENU_ID: &str = "graft-menu";

/// `a2ui-leptos` stamps the component id of each node onto its element. That attribute is the
/// whole bridge from "the user right-clicked here" to "this entry in the component map".
const NODE_ATTR: &str = "data-node";

/// Styles for the menu. Scoped by id, and the takeover has already removed the site's CSS, so
/// there is nothing to collide with.
const MENU_CSS: &str = "\
#graft-menu {
  position: fixed;
  z-index: 2147483647;
  min-width: 11rem;
  padding: 0.25rem;
  border: 1px solid color-mix(in srgb, CanvasText 25%, transparent);
  border-radius: 0.5rem;
  background: Canvas;
  color: CanvasText;
  font: 14px/1.4 system-ui, sans-serif;
  box-shadow: 0 0.5rem 1.5rem rgb(0 0 0 / 0.3);
}
#graft-menu button {
  display: block;
  width: 100%;
  padding: 0.4rem 0.6rem;
  border: 0;
  border-radius: 0.35rem;
  background: none;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
#graft-menu button:hover { background: color-mix(in srgb, CanvasText 12%, transparent); }
#graft-menu button:disabled { opacity: 0.4; cursor: default; }
#graft-menu .graft-menu-rule {
  height: 0;
  margin: 0.25rem 0.3rem;
  border: 0;
  border-top: 1px solid color-mix(in srgb, CanvasText 18%, transparent);
}
#graft-menu .graft-menu-target {
  padding: 0.3rem 0.6rem;
  opacity: 0.6;
  font-size: 12px;
}
";

/// Installs the right-click handler on the document.
///
/// # Errors
/// If the browser refuses the listener.
pub fn install(document: &web_sys::Document) -> Result<(), JsValue> {
    let on_context_menu =
        Closure::<dyn Fn(web_sys::MouseEvent)>::new(move |event: web_sys::MouseEvent| {
            // Only our own rendering is editable; a right-click on an untaken-over page is the
            // browser's business.
            if !state::is_taken_over() {
                return;
            }
            let Some(id) = component_at(&event) else {
                return;
            };
            event.prevent_default();
            let _ = open(&id, event.client_x(), event.client_y());
        });
    document.add_event_listener_with_callback(
        "contextmenu",
        on_context_menu.as_ref().unchecked_ref(),
    )?;
    on_context_menu.forget();

    // Any other click dismisses the menu, which is what every context menu does.
    let on_click = Closure::<dyn Fn()>::new(close);
    document.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref())?;
    on_click.forget();

    Ok(())
}

/// The component id of the nearest rendered node at the event, if the click was inside the
/// mounted surface.
fn component_at(event: &web_sys::MouseEvent) -> Option<String> {
    let target = event.target()?.dyn_into::<web_sys::Element>().ok()?;
    // `closest` walks up to the nearest node the renderer labelled, so clicking the text
    // inside a button still resolves to a component.
    let node = target
        .closest(&format!("#{MOUNT_ID} [{NODE_ATTR}]"))
        .ok()??;
    node.get_attribute(NODE_ATTR)
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

/// Removes the menu if it is showing.
fn close() {
    if let Some(menu) = document().and_then(|d| d.get_element_by_id(MENU_ID)) {
        menu.remove();
    }
}

/// Builds and shows the menu for `id` at the pointer.
fn open(id: &str, x: i32, y: i32) -> Result<(), JsValue> {
    close();
    let document = document().ok_or_else(|| JsValue::from_str("no document"))?;
    let body = document
        .body()
        .ok_or_else(|| JsValue::from_str("no body"))?;

    ensure_css(&document)?;

    let menu = document.create_element("div")?;
    menu.set_attribute("id", MENU_ID)?;
    menu.set_attribute("role", "menu")?;
    let style = format!("left: {x}px; top: {y}px;");
    menu.set_attribute("style", &style)?;

    let caption = document.create_element("div")?;
    caption.set_class_name("graft-menu-target");
    caption.set_text_content(Some(&describe(id)));
    menu.append_child(&caption)?;

    add_entry(&document, &menu, "Remove", {
        let id = id.to_owned();
        move || state::edit_remove(&id)
    })?;
    add_entry(&document, &menu, "Move up", {
        let id = id.to_owned();
        move || state::edit_move(&id, Direction::Earlier)
    })?;
    add_entry(&document, &menu, "Move down", {
        let id = id.to_owned();
        move || state::edit_move(&id, Direction::Later)
    })?;

    add_separator(&document, &menu)?;
    add_entry(&document, &menu, "Save design", || {
        // The save is asynchronous, so the menu reports that it started rather than that it
        // finished; the outcome goes to the console like every other edit's.
        wasm_bindgen_futures::spawn_local(async {
            match state::save_design(None).await {
                Ok(message) => web_sys::console::log_1(&format!("graft: {message}").into()),
                Err(error) => {
                    web_sys::console::warn_1(&format!("graft: save failed: {error}").into());
                }
            }
        });
        Ok("saving the design".to_owned())
    })?;
    add_entry(&document, &menu, "Export design…", state::export_design)?;
    add_entry(&document, &menu, "Import design…", import_from_file)?;

    body.append_child(&menu)?;
    Ok(())
}

/// A short description of what is about to be edited, so the menu is not acting on an opaque
/// id the user cannot see.
fn describe(id: &str) -> String {
    state::surface(|surface| {
        let kind = surface
            .and_then(|surface| graft_core::mutate::find(surface, id))
            .and_then(|component| component.get("component"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("component");
        format!("{kind} · {id}")
    })
}

/// Adds one menu entry, wired to an edit.
fn add_entry(
    document: &web_sys::Document,
    menu: &web_sys::Element,
    label: &str,
    action: impl Fn() -> Result<String, String> + 'static,
) -> Result<(), JsValue> {
    let button = document.create_element("button")?;
    button.set_attribute("type", "button")?;
    button.set_text_content(Some(label));

    let on_click =
        Closure::<dyn Fn(web_sys::MouseEvent)>::new(move |event: web_sys::MouseEvent| {
            // Without this the document-level dismiss handler would also fire and the menu would
            // close before the edit's re-render, which looks like the click did nothing.
            event.stop_propagation();
            close();
            match action() {
                Ok(message) => web_sys::console::log_1(&format!("graft: {message}").into()),
                Err(error) => {
                    web_sys::console::warn_1(&format!("graft: edit failed: {error}").into());
                }
            }
        });
    button.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref())?;
    on_click.forget();

    menu.append_child(&button)?;
    Ok(())
}

/// Raises a file picker, asks for a URL pattern, and imports (G22).
fn import_from_file() -> Result<String, String> {
    let document = document().ok_or("no document")?;
    let default = document
        .location()
        .and_then(|location| location.href().ok())
        .map(|url| graft_core::store::UrlPattern::origin_of(&url).to_string())
        .unwrap_or_default();

    crate::transfer::pick_file(&document, move |text| {
        // Asked after the file is chosen, so the dialog quotes a sensible default and the
        // user is not answering a question about a file they have not picked yet.
        let pattern = web_sys::window()
            .and_then(|window| {
                window
                    .prompt_with_message_and_default(
                        "Apply this design to which URL pattern?",
                        &default,
                    )
                    .ok()
                    .flatten()
            })
            .unwrap_or_default();
        if pattern.is_empty() {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            match state::import_design(&text, &pattern).await {
                Ok(message) => web_sys::console::log_1(&format!("graft: {message}").into()),
                Err(error) => {
                    web_sys::console::warn_1(&format!("graft: import failed: {error}").into());
                }
            }
        });
    })
    .map_err(|e| format!("could not open the file picker: {e:?}"))?;
    Ok("choosing a file".to_owned())
}

fn add_separator(document: &web_sys::Document, menu: &web_sys::Element) -> Result<(), JsValue> {
    let rule = document.create_element("hr")?;
    rule.set_class_name("graft-menu-rule");
    menu.append_child(&rule)?;
    Ok(())
}

fn ensure_css(document: &web_sys::Document) -> Result<(), JsValue> {
    if document.get_element_by_id("graft-menu-css").is_some() {
        return Ok(());
    }
    let head = document
        .head()
        .ok_or_else(|| JsValue::from_str("no head"))?;
    let style = document.create_element("style")?;
    style.set_attribute("id", "graft-menu-css")?;
    style.set_text_content(Some(MENU_CSS));
    head.append_child(&style)?;
    Ok(())
}
