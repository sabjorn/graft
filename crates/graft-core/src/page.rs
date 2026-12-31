//! The page model: a semantic re-expression of a document, not a DOM clone.
//!
//! A2UI's Basic Catalog cannot express an arbitrary website, so mirroring the DOM would be
//! wasted work. This model captures *intent* — this is a heading, this is a list of similar
//! things, this button submits a form to X — at roughly the granularity the catalog can
//! render.

use serde::{Deserialize, Serialize};

/// Everything Graft understands about one page.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct PageModel {
    pub url: String,
    pub title: String,
    pub blocks: Vec<Block>,
    /// Things the extractor could not do, reported rather than silently dropped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
}

impl PageModel {
    /// Renders the model as indented JSON.
    ///
    /// This is the debugging tool for everything downstream — when a surface comes out wrong,
    /// the first question is always whether the model was already wrong.
    ///
    /// # Errors
    /// If the model cannot be serialised, which in practice means a bug in this crate.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

/// Why part of a page could not be extracted.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Note {
    /// A shadow host whose root is closed. Its content is unreachable to any extension, so it
    /// is reported rather than silently skipped.
    ClosedShadowRoot {
        /// Tag name of the host element, e.g. `shreddit-player`.
        tag: String,
        /// Path of tag names from the document root to the host.
        path: String,
    },
}

/// What a group of blocks is for.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupRole {
    Navigation,
    Header,
    Footer,
    Main,
    Aside,
    /// A section with no stronger signal than "these belong together".
    Section,
    /// Children that were laid out side by side rather than stacked — a table row, a toolbar,
    /// a label beside its value. Carries no meaning beyond the arrangement, but losing it is
    /// what turns a tracklist into one column of numbers, titles and durations.
    Inline,
}

/// What an image is *for*, which decides how big it renders.
///
/// A2UI's `Image.variant` is the only size control the catalog offers, so getting this right
/// is the difference between a site logo filling the viewport and a page that reads normally.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRole {
    /// A glyph-sized mark: bullets, UI affordances, inline badges.
    Icon,
    /// A small round or square portrait.
    Avatar,
    /// A thumbnail in a grid or list.
    Thumbnail,
    /// The main image of a section.
    Feature,
    /// A full-width banner at the top of the page.
    Hero,
}

/// How prominent a run of text is.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextRole {
    /// Ordinary prose.
    #[default]
    Body,
    /// Secondary text: metadata, timestamps, figure captions, fine print.
    Caption,
}

/// Which way a repeated run was laid out on the page.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Flow {
    #[default]
    Vertical,
    Horizontal,
}

/// The kind of input a [`Block::Field`] stands for.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    LongText,
    Number,
    Checkbox,
    Choice,
    Date,
    /// Anything whose `type` we do not model; rendered as plain text input.
    Other,
}

/// One semantic unit of a page.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "block", rename_all = "snake_case")]
pub enum Block {
    Heading {
        /// 1-6, matching `h1`-`h6`.
        level: u8,
        text: String,
    },
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "is_body")]
        role: TextRole,
    },
    Image {
        src: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
        role: ImageRole,
    },
    Link {
        href: String,
        text: String,
    },
    Button {
        label: String,
    },
    Field {
        kind: FieldKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Form {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        method: String,
        children: Vec<Block>,
    },
    Group {
        role: GroupRole,
        children: Vec<Block>,
    },
    /// Repeated sibling structures, collapsed. `shape` is the structural signature the items
    /// share, kept so the collapse is auditable rather than something to take on trust.
    List {
        shape: String,
        items: Vec<Vec<Block>>,
        /// How the run was laid out on the source page.
        #[serde(default, skip_serializing_if = "is_vertical")]
        flow: Flow,
        /// Whether each item drew a box of its own, and so should render as a `Card`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        carded: bool,
    },
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde requires this signature"
)]
fn is_body(role: &TextRole) -> bool {
    *role == TextRole::Body
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde requires this signature"
)]
fn is_vertical(flow: &Flow) -> bool {
    *flow == Flow::Vertical
}
