//! Walks a live document into a [`RawNode`] tree.

use graft_core::classify::classify;
use graft_core::{Layout, PageModel, RawNode, Shadow};
use wasm_bindgen::JsCast as _;

/// Walks the current document and classifies it into a page model.
#[must_use]
pub fn extract(document: &web_sys::Document) -> PageModel {
    let url = document
        .location()
        .and_then(|l| l.href().ok())
        .unwrap_or_default();
    let title = document.title();
    let root = walk_document(document);
    classify(&url, &title, &root)
}

/// Walks `<body>`, or an empty `body` node if the document has none yet.
#[must_use]
pub fn walk_document(document: &web_sys::Document) -> RawNode {
    document
        .body()
        .map_or_else(|| RawNode::new("body"), |body| walk_element(&body))
}

/// Depth limit, so that a pathological or cyclic-looking tree cannot run away with the stack.
const MAX_DEPTH: usize = 64;

fn walk_element(element: &web_sys::Element) -> RawNode {
    walk_element_at(element, 0)
}

fn walk_element_at(element: &web_sys::Element, depth: usize) -> RawNode {
    let mut node = RawNode::new(&element.tag_name());

    let names = element.get_attribute_names();
    for name in names.iter().filter_map(|n| n.as_string()) {
        if let Some(value) = element.get_attribute(&name) {
            node.attrs.insert(name, value);
        }
    }

    if depth >= MAX_DEPTH {
        return node;
    }

    node.text = direct_text(element);
    node.layout = measure(element);

    // A shadow host has *two* sets of children and both can hold real content. Reddit is the
    // case that proves it: `shreddit-app`'s open root contains a single wrapper, while every
    // post, heading and link lives in its light-DOM children and is slotted in. Walking only
    // the shadow tree — the obvious reading of "traverse shadow roots" — throws the entire
    // page away.
    //
    // The shadow tree comes first because it is the host's own frame; exact slot-projected
    // order is not reconstructed, which the classifier does not depend on.
    if let Some(shadow_root) = element.shadow_root() {
        node.shadow = Shadow::Open;
        node.children = walk_children(shadow_root.unchecked_ref(), depth);
    }
    node.children
        .extend(walk_children(element.unchecked_ref(), depth));

    if node.shadow == Shadow::None && looks_like_closed_shadow_host(element, &node) {
        node.shadow = Shadow::Closed;
    }

    node
}

fn walk_children(parent: &web_sys::Node, depth: usize) -> Vec<RawNode> {
    let child_nodes = parent.child_nodes();
    let mut children = Vec::new();
    for index in 0..child_nodes.length() {
        let Some(child) = child_nodes.item(index) else {
            continue;
        };
        if let Some(element) = child.dyn_ref::<web_sys::Element>()
            && is_rendered(element)
        {
            children.push(walk_element_at(element, depth + 1));
        }
    }
    children
}

/// Whether an element is actually on the page.
///
/// Real sites keep a great deal of markup around that renders nothing: collapsed menus,
/// unopened modals, inactive tab panels, `<template>`-like scaffolding. Bandcamp's album page
/// carries its whole search dropdown — twenty genre links — in a `display: none` list, and
/// extracting it put a hidden menu at the top of the page model, ahead of the album.
///
/// `display: none` and `visibility: hidden` both hide an element *and its descendants*, so
/// skipping here skips the subtree. Deliberately not a zero-size test: `display: contents`
/// elements have no box of their own while their children render perfectly well.
fn is_rendered(element: &web_sys::Element) -> bool {
    let Some(style) = computed_style(element) else {
        return true;
    };
    let property = |name: &str| style.get_property_value(name).unwrap_or_default();
    property("display") != "none" && property("visibility") != "hidden"
}

fn computed_style(element: &web_sys::Element) -> Option<web_sys::CssStyleDeclaration> {
    web_sys::window()?
        .get_computed_style(element)
        .ok()
        .flatten()
}

/// Text belonging directly to this element, excluding its descendants'.
///
/// Taking `textContent` wholesale would duplicate every string at every ancestor level, which
/// makes the model both much larger and much less useful.
fn direct_text(element: &web_sys::Element) -> Option<String> {
    let child_nodes = element.child_nodes();
    let mut parts = Vec::new();

    for index in 0..child_nodes.length() {
        let Some(child) = child_nodes.item(index) else {
            continue;
        };
        if child.node_type() != web_sys::Node::TEXT_NODE {
            continue;
        }
        if let Some(text) = child.text_content() {
            let collapsed = collapse_whitespace(&text);
            if !collapsed.is_empty() {
                parts.push(collapsed);
            }
        }
    }

    (!parts.is_empty()).then(|| parts.join(" "))
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Heuristic for a closed shadow root.
///
/// A closed root is genuinely undetectable: `element.shadowRoot` is null either way. What we
/// can say is that a *custom* element (hyphenated tag, so it has a definition behind it) with
/// no light-DOM content and no readable root is almost certainly rendering through a closed
/// root — which is exactly the Reddit `shreddit-*` case B5 is about. Reporting it as
/// unextractable is the honest outcome; the alternative is dropping it silently.
fn looks_like_closed_shadow_host(element: &web_sys::Element, node: &RawNode) -> bool {
    let is_custom = node.tag.contains('-');
    let is_empty = node.children.is_empty() && node.text.is_none();
    // If it has no box either, it is just an inert marker element, not a renderer.
    let has_box = element
        .dyn_ref::<web_sys::HtmlElement>()
        .is_some_and(|html| html.offset_width() > 0 || html.offset_height() > 0);

    is_custom && is_empty && has_box
}

/// Reads how an element actually rendered.
///
/// This is the signal that lets the classifier assign a *role*. Markup cannot distinguish a
/// logo from a hero banner or a row of cards from a stack of paragraphs — on a real site both
/// are `<div><img></div>` — but size, position and flow direction can.
///
/// Returns `None` for elements with no box at all, which are the ones that render nothing and
/// that the classifier is right to treat as structure rather than content.
fn measure(element: &web_sys::Element) -> Option<Layout> {
    let rect = element.get_bounding_client_rect();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "CSS pixel measurements; f64 precision is irrelevant at this scale"
    )]
    let (width, height) = (rect.width() as f32, rect.height() as f32);
    if width <= 0.0 && height <= 0.0 {
        return None;
    }

    let window = web_sys::window()?;
    let style = computed_style(element);
    let number = |property: &str| {
        style
            .as_ref()
            .and_then(|style| style.get_property_value(property).ok())
            .and_then(|value| value.trim_end_matches("px").parse::<f32>().ok())
            .unwrap_or_default()
    };

    #[allow(
        clippy::cast_possible_truncation,
        reason = "CSS pixel measurements; f64 precision is irrelevant at this scale"
    )]
    let top = (rect.top() + window.scroll_y().unwrap_or_default()) as f32;

    Some(Layout {
        width,
        height,
        top,
        font_size: number("font-size"),
        font_weight: number("font-weight"),
        children_inline: children_inline(element, style.as_ref()),
        has_surface: has_surface(style.as_ref()),
    })
}

/// Whether an element lays its children out side by side.
fn children_inline(
    element: &web_sys::Element,
    style: Option<&web_sys::CssStyleDeclaration>,
) -> bool {
    let property = |name: &str| {
        style
            .and_then(|style| style.get_property_value(name).ok())
            .unwrap_or_default()
    };
    let display = property("display");

    if display.contains("flex") {
        return !property("flex-direction").starts_with("column");
    }
    if display.contains("grid") {
        // A single-column grid is a stack; anything else puts siblings on a line together.
        return !property("grid-template-columns")
            .split_whitespace()
            .count()
            .eq(&1);
    }
    // Table rows and inline runs both read horizontally.
    matches!(display.as_str(), "table-row" | "inline-flex")
        || element
            .first_element_child()
            .and_then(|child| web_sys::window()?.get_computed_style(&child).ok().flatten())
            .is_some_and(|child| {
                child
                    .get_property_value("display")
                    .is_ok_and(|display| display.starts_with("inline"))
            })
}

/// Whether an element draws a box of its own — the thing that makes a card a card.
fn has_surface(style: Option<&web_sys::CssStyleDeclaration>) -> bool {
    let property = |name: &str| {
        style
            .and_then(|style| style.get_property_value(name).ok())
            .unwrap_or_default()
    };

    let has_border = property("border-top-width")
        .trim_end_matches("px")
        .parse::<f32>()
        .is_ok_and(|width| width > 0.0)
        && property("border-top-style") != "none";
    let has_radius = property("border-radius")
        .trim_end_matches("px")
        .parse::<f32>()
        .is_ok_and(|radius| radius > 0.0);
    let has_shadow = !matches!(property("box-shadow").as_str(), "" | "none");
    // `rgba(0, 0, 0, 0)` is the transparent default; anything else is a deliberate fill.
    let background = property("background-color");
    let has_background =
        !background.is_empty() && !background.contains(", 0)") && background != "transparent";

    has_border || has_radius || has_shadow || has_background
}
