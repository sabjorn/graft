//! Replacing the page with the rendered A2UI surface (D12-D14).
//!
//! Takeover is destructive to the live document and nothing else. Nothing is written to disk,
//! no navigation happens and the server is never told — so D14 comes for free: a reload
//! fetches the original page and the extension starts over from a clean document.

use a2ui_leptos::{Host, RendererRegistry, UnmountHandle};
use a2ui_runtime::{AgentMessage, MessageLimits};
use serde_json::Value;
use std::fmt::Write as _;

use wasm_bindgen::JsCast as _;

/// Id of the element the surface is mounted into.
pub const MOUNT_ID: &str = "graft-root";

/// Marks the document as taken over, for tests and for our own styles to hang off.
const TAKEOVER_ATTR: &str = "data-graft-takeover";

/// Where renderer errors are recorded so they are visible from outside the isolated world.
const RENDER_ERROR_ATTR: &str = "data-graft-render-error";

/// Styles applied to the cleaned document.
///
/// D13 is about the *absence* of inherited styling, and emptying `<body>` is not enough on its
/// own: the UA stylesheet still applies, and so does anything a site set on `<html>` itself —
/// which `<body>` removal leaves untouched. Resetting the host elements explicitly is what
/// makes three very differently-styled sites render the same.
const RESET_CSS: &str = "\
html[data-graft-takeover], html[data-graft-takeover] body {
  margin: 0;
  padding: 0;
  border: 0;
  background: Canvas;
  color: CanvasText;
  color-scheme: light dark;
  font: 16px/1.5 system-ui, sans-serif;
  letter-spacing: normal;
  text-transform: none;
  filter: none;
  transform: none;
  overflow: auto visible;
}
html[data-graft-takeover] #graft-root {
  box-sizing: border-box;
  max-width: 60rem;
  margin: 0 auto;
  padding: 1.5rem;
}
/* The emitter says what each image *is* via `Image.variant`; these rules say how big that
   means. a2ui-leptos leaves this to the host deliberately -- its own stylesheet says the host
   sizes the wrapper per data-variant -- so without these rules every image,
   whatever its variant, stretches to the full column width. */
html[data-graft-takeover] #graft-root img {
  max-width: 100%;
  height: auto;
}
html[data-graft-takeover] .a2ui-image { display: block; }
html[data-graft-takeover] .a2ui-image[data-variant='icon'] { width: 1.5rem; }
html[data-graft-takeover] .a2ui-image[data-variant='avatar'] { width: 3rem; }
html[data-graft-takeover] .a2ui-image[data-variant='avatar'] img { border-radius: 50%; }
html[data-graft-takeover] .a2ui-image[data-variant='smallFeature'] { width: 9rem; }
html[data-graft-takeover] .a2ui-image[data-variant='mediumFeature'] { width: 22rem; }
html[data-graft-takeover] .a2ui-image[data-variant='header'] { width: 100%; }
/* Lazy images that never loaded report a zero intrinsic size and otherwise collapse to a
   full-width strip of nothing. */
html[data-graft-takeover] #graft-root img:not([src]),
html[data-graft-takeover] #graft-root img[src=''] { display: none; }
/* `a2ui-leptos` ships STRUCTURAL_CSS only -- layout, no theming -- so Cards, rhythm and
   rules are Graft's to supply. What is *not* here is anything the catalog can express:
   sizing, direction and card-ness all come from the emitter, so that a saved or exported
   design carries them and does not depend on this stylesheet. */
html[data-graft-takeover] .a2ui-column > * + * { margin-block-start: 0.75rem; }
html[data-graft-takeover] .a2ui-row { gap: 1rem; align-items: center; }
html[data-graft-takeover] .a2ui-list { gap: 1rem; flex-wrap: wrap; }
html[data-graft-takeover] .a2ui-card {
  box-sizing: border-box;
  padding: 0.75rem;
  border: 1px solid color-mix(in srgb, CanvasText 15%, transparent);
  border-radius: 0.6rem;
  background: color-mix(in srgb, CanvasText 4%, Canvas);
}
/* The UA gives <hr> `margin-inline: auto`. Inside a flex column those auto margins absorb
   all the free space and beat `align-self: stretch`, collapsing the rule to zero width --
   it renders as a 2px dot centred in the page. Resetting the inline margins is the fix. */
html[data-graft-takeover] hr.a2ui-divider {
  width: auto;
  margin: 1.25rem 0;
  border: 0;
  border-top: 1px solid color-mix(in srgb, CanvasText 18%, transparent);
}
html[data-graft-takeover] .a2ui-button button,
html[data-graft-takeover] button.a2ui-button {
  padding: 0.4rem 0.8rem;
  border-radius: 0.4rem;
}
";

/// A live takeover. Dropping it unmounts the surface.
pub struct Takeover {
    _host: Host,
    _mount: UnmountHandle,
}

/// Records a renderer error where a test can see it.
///
/// Renderer errors are the quiet failure mode of a takeover: the host accepts the message,
/// mounts, and paints nothing. Console output from a content script lands in an isolated
/// world CDP does not surface, so these go onto `<html>` instead.
fn report_render_error(error: &a2ui_leptos::Error) {
    // `Display` on the outer error is often just "the runtime reported an error"; the useful
    // text is in the source chain, so it is walked rather than trusted.
    let mut detail = error.to_string();
    let mut source: Option<&dyn std::error::Error> = std::error::Error::source(error);
    while let Some(cause) = source {
        let _ = write!(detail, " <- {cause}");
        source = cause.source();
    }
    let error = &detail;
    web_sys::console::warn_1(&format!("graft: renderer error: {error}").into());
    if let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let previous = root.get_attribute(RENDER_ERROR_ATTR).unwrap_or_default();
        let combined = if previous.is_empty() {
            error.clone()
        } else {
            format!("{previous} | {error}")
        };
        let _ = root.set_attribute(RENDER_ERROR_ATTR, &combined);
    }
}

/// Handles what the rendered surface sends back.
///
/// Without this the host refuses to build at all — every action would otherwise go nowhere.
/// The one that has to work is `navigate`: links became borderless `Button`s whose action
/// context carries the href, so this is where a rendered link becomes an actual navigation.
fn on_action(message: &a2ui_runtime::RendererMessage) {
    let json = message.to_json();
    let Some(action) = json.get("action") else {
        return;
    };

    if action.get("name").and_then(Value::as_str) == Some("navigate")
        && let Some(href) = action
            .pointer("/context/href")
            .and_then(Value::as_str)
            .filter(|href| !href.is_empty())
        && let Some(window) = web_sys::window()
    {
        let _ = window.location().set_href(href);
        return;
    }

    web_sys::console::log_1(&format!("graft: action {json}").into());
}

/// Strips the page and mounts `surface` in its place.
///
/// # Errors
/// If the surface is not valid A2UI, the catalog cannot be built, or the document is missing
/// the elements needed to mount.
pub fn take_over(document: &web_sys::Document, surface: &Value) -> Result<Takeover, String> {
    let message = AgentMessage::from_json(surface, &MessageLimits::default())
        .map_err(|e| format!("surface is not a valid A2UI message: {e}"))?;
    let AgentMessage::CreateSurface(ref created) = message else {
        return Err("expected a createSurface message".to_owned());
    };
    let surface_id = created.surface_id.clone();

    let catalog = a2ui_catalog_basic::fresh_catalog()
        .map_err(|e| format!("could not build the basic catalog: {e}"))?;
    let host = Host::builder(catalog)
        // Without this every node falls back to "component type with no renderer" and the
        // surface mounts as an empty shell -- the host builds and reports success either way.
        .registry(RendererRegistry::basic())
        .on_outbound(|message| on_action(&message))
        .on_error(report_render_error)
        .build()
        .map_err(|e| format!("could not build the renderer host: {e}"))?;
    host.handle(message)
        .map_err(|e| format!("renderer rejected the surface: {e}"))?;

    strip(document)?;
    let mount_point = mount_point(document)?;
    let mount = host
        .mount_surface(&surface_id, &mount_point)
        .map_err(|e| format!("could not mount surface {surface_id}: {e}"))?;

    // a2ui-leptos's own layout rules. Injected after stripping, or it would be removed with
    // everything else.
    a2ui_leptos::inject_structural_css(None)
        .map_err(|e| format!("could not inject structural css: {e}"))?;

    Ok(Takeover {
        _host: host,
        _mount: mount,
    })
}

/// Empties `<body>` and removes every site stylesheet (D12).
fn strip(document: &web_sys::Document) -> Result<(), String> {
    let body = document.body().ok_or("document has no body")?;

    // Site styles live in <head> as well as <body>, and a <link rel=stylesheet> left behind
    // would keep repainting the surface in the site's colours.
    let styles = document
        .query_selector_all("style, link[rel~='stylesheet']")
        .map_err(|e| format!("could not query stylesheets: {e:?}"))?;
    for index in 0..styles.length() {
        if let Some(node) = styles.item(index)
            && let Some(element) = node.dyn_ref::<web_sys::Element>()
        {
            element.remove();
        }
    }

    body.set_inner_html("");

    if let Some(root) = document.document_element() {
        let _ = root.set_attribute(TAKEOVER_ATTR, "");
        // Sites style <html> directly too, and that survives emptying <body>.
        let _ = root.remove_attribute("class");
        let _ = root.remove_attribute("style");
    }
    let _ = body.remove_attribute("class");
    let _ = body.remove_attribute("style");

    inject_reset_css(document)?;
    Ok(())
}

fn inject_reset_css(document: &web_sys::Document) -> Result<(), String> {
    let head = document.head().ok_or("document has no head")?;
    let style = document
        .create_element("style")
        .map_err(|e| format!("could not create style element: {e:?}"))?;
    style.set_attribute("data-graft-reset", "").ok();
    style.set_text_content(Some(RESET_CSS));
    head.append_child(&style)
        .map_err(|e| format!("could not inject reset css: {e:?}"))?;
    Ok(())
}

/// Creates the element the surface mounts into.
fn mount_point(document: &web_sys::Document) -> Result<web_sys::HtmlElement, String> {
    let body = document.body().ok_or("document has no body")?;
    let host = document
        .create_element("div")
        .map_err(|e| format!("could not create mount point: {e:?}"))?;
    host.set_attribute("id", MOUNT_ID).ok();
    body.append_child(&host)
        .map_err(|e| format!("could not attach mount point: {e:?}"))?;
    host.dyn_into::<web_sys::HtmlElement>()
        .map_err(|_| "mount point is not an HtmlElement".to_owned())
}
