//! Walks a live document into a [`RawNode`] tree.

use graft_core::classify::classify;
use graft_core::{PageModel, RawNode, Shadow};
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
        if let Some(element) = child.dyn_ref::<web_sys::Element>() {
            children.push(walk_element_at(element, depth + 1));
        }
    }
    children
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
