//! The browser-independent intermediate between a live DOM and the page model.
//!
//! `graft-dom` produces a [`RawNode`] tree; [`crate::classify`] turns that into a
//! [`crate::PageModel`]. Splitting at this boundary is what lets the classifier — where all
//! the judgement lives — be tested on the host with handwritten trees.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How a node relates to a shadow root.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shadow {
    /// An ordinary element in the light DOM.
    #[default]
    None,
    /// A shadow host whose root was open; its children are the shadow tree's.
    Open,
    /// A shadow host whose root could not be read. Its subtree is unextractable.
    Closed,
}

/// Where an element actually sat on the rendered page, and how it looked.
///
/// Tags alone cannot tell a logo from a hero image, or a row of cards from a stack of
/// paragraphs — on a real site both are `<div><img></div>`. Geometry is what makes the
/// difference legible, so the classifier can assign a *role* rather than guess from markup
/// that was never written with us in mind.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Layout {
    /// Rendered width and height in CSS pixels.
    pub width: f32,
    pub height: f32,
    /// Offset from the top of the document, for telling a hero from a footer.
    pub top: f32,
    /// Computed `font-size` in pixels. 0 when the element renders no text itself.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub font_size: f32,
    /// Computed `font-weight`, 100-900.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub font_weight: f32,
    /// Whether this element's children were laid out side by side rather than stacked.
    #[serde(default, skip_serializing_if = "is_false")]
    pub children_inline: bool,
    /// Whether the element draws a box of its own — a border, or a background distinct from
    /// its parent's. This is what separates a card from an unstyled wrapper.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_surface: bool,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde requires this signature"
)]
fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde requires this signature"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// One element of the source document, stripped to what the classifier needs.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct RawNode {
    /// Lowercase tag name. Custom elements keep their hyphenated name (`shreddit-post`).
    pub tag: String,
    /// Attributes, sorted so that structural signatures are stable.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
    /// Text belonging directly to this element, already collapsed and trimmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<RawNode>,
    #[serde(default, skip_serializing_if = "is_default_shadow")]
    pub shadow: Shadow,
    /// How the element actually rendered. Absent for handwritten trees in tests, where the
    /// classifier falls back to tag-based reasoning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
}

// `skip_serializing_if` hands us a reference, so clippy's by-value preference does not apply.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde requires this signature"
)]
fn is_default_shadow(shadow: &Shadow) -> bool {
    *shadow == Shadow::None
}

impl RawNode {
    /// A node with nothing but a tag name.
    #[must_use]
    pub fn new(tag: &str) -> Self {
        Self {
            tag: tag.to_ascii_lowercase(),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_text(mut self, text: &str) -> Self {
        self.text = Some(text.to_owned());
        self
    }

    #[must_use]
    pub fn with_attr(mut self, key: &str, value: &str) -> Self {
        self.attrs.insert(key.to_owned(), value.to_owned());
        self
    }

    #[must_use]
    pub fn with_children(mut self, children: Vec<Self>) -> Self {
        self.children = children;
        self
    }

    #[must_use]
    pub fn with_shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = shadow;
        self
    }

    #[must_use]
    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = Some(layout);
        self
    }

    #[must_use]
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }

    /// All text in this subtree, joined with single spaces.
    #[must_use]
    pub fn text_content(&self) -> String {
        let mut parts = Vec::new();
        self.collect_text(&mut parts);
        parts.join(" ")
    }

    fn collect_text(&self, parts: &mut Vec<String>) {
        if let Some(text) = self.text.as_deref() {
            let text = text.trim();
            if !text.is_empty() {
                parts.push(text.to_owned());
            }
        }
        for child in &self.children {
            child.collect_text(parts);
        }
    }

    /// A structural fingerprint of this subtree, used to decide whether siblings repeat.
    ///
    /// Deliberately ignores text and most attributes: two product cards differ in every word
    /// they contain but are the same *shape*, and shape is what makes them a list.
    #[must_use]
    pub fn signature(&self) -> String {
        let mut out = String::new();
        self.write_signature(&mut out, 0);
        out
    }

    fn write_signature(&self, out: &mut String, depth: usize) {
        // Past a few levels the differences stop being structural and start being content.
        const MAX_DEPTH: usize = 4;

        out.push_str(&self.tag);
        if depth >= MAX_DEPTH || self.children.is_empty() {
            return;
        }
        out.push('(');
        for (index, child) in self.children.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            child.write_signature(out, depth + 1);
        }
        out.push(')');
    }
}
