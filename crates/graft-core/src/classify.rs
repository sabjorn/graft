//! Turns a [`RawNode`] tree into a [`PageModel`].
//!
//! Everything judgemental about extraction lives here — what is a heading, what counts as a
//! repeated structure, what gets thrown away — precisely so it can be tested without a
//! browser.

use crate::page::{Block, FieldKind, Flow, GroupRole, ImageRole, Note, PageModel, TextRole};
use crate::raw::{RawNode, Shadow};

/// Widest an image can be and still be a glyph rather than content.
const ICON_MAX: f32 = 40.0;
/// Widest a thumbnail gets before it is the subject of its section.
const THUMBNAIL_MAX: f32 = 220.0;
/// An image at least this wide, near the top, is a banner.
const HERO_MIN_WIDTH: f32 = 600.0;
/// How far down the page still counts as "the top" for hero purposes.
const HERO_MAX_TOP: f32 = 400.0;
/// Text below this size is secondary — metadata, fine print, timestamps.
const CAPTION_MAX_FONT: f32 = 13.0;

/// What an image is for, from how it rendered.
///
/// Markup cannot tell us this: a logo, a thumbnail and a hero banner are all `<img>`. Size
/// and position can, and they are the only signal that generalises across sites nobody wrote
/// for us.
fn image_role(node: &RawNode) -> ImageRole {
    let Some(layout) = node.layout else {
        // Handwritten trees in tests carry no geometry; a thumbnail is the least wrong guess,
        // being the one that neither disappears nor dominates.
        return ImageRole::Thumbnail;
    };

    let longest = layout.width.max(layout.height);
    if longest <= ICON_MAX {
        // Round images at glyph size are almost always people.
        return if is_avatarish(node) {
            ImageRole::Avatar
        } else {
            ImageRole::Icon
        };
    }
    if layout.width >= HERO_MIN_WIDTH && layout.top <= HERO_MAX_TOP {
        return ImageRole::Hero;
    }
    if longest <= THUMBNAIL_MAX {
        return ImageRole::Thumbnail;
    }
    ImageRole::Feature
}

/// Whether an image looks like a person rather than a symbol.
fn is_avatarish(node: &RawNode) -> bool {
    let hint = |key: &str| node.attr(key).unwrap_or_default().to_ascii_lowercase();
    let haystack = format!("{} {} {}", hint("class"), hint("alt"), hint("src"));
    ["avatar", "profile", "user", "author", "photo"]
        .iter()
        .any(|needle| haystack.contains(needle))
}

/// How prominent a run of text is, from its rendered size.
fn text_role(node: &RawNode) -> TextRole {
    match node.layout {
        Some(layout) if layout.font_size > 0.0 && layout.font_size <= CAPTION_MAX_FONT => {
            TextRole::Caption
        }
        _ if matches!(node.tag.as_str(), "figcaption" | "small") => TextRole::Caption,
        _ => TextRole::Body,
    }
}

/// Tags whose content never belongs in a page model.
const IGNORED: &[&str] = &[
    "script", "style", "link", "meta", "noscript", "template", "svg", "head", "title", "base",
];

/// How many consecutive same-shaped siblings make a list rather than a coincidence.
const MIN_LIST_ITEMS: usize = 3;

/// Builds the page model for a document.
#[must_use]
pub fn classify(url: &str, title: &str, root: &RawNode) -> PageModel {
    let mut notes = Vec::new();
    let blocks = children_of(root, &mut Path::default(), &mut notes);

    PageModel {
        url: url.to_owned(),
        title: title.to_owned(),
        blocks,
        notes,
    }
}

/// Tracks the tag path to the current node, for reporting where a note came from.
#[derive(Default)]
struct Path(Vec<String>);

impl Path {
    fn display(&self) -> String {
        self.0.join(" > ")
    }
}

/// Classifies every child of `node`, collapsing runs of same-shaped siblings as it goes.
///
/// Repeats are detected here, on the raw tree, rather than on the resulting blocks. It has to
/// happen before classification: a card is a wrapper `<div>` that classification deliberately
/// dissolves, so by block time the repeating unit has already been smeared into a flat run of
/// images, headings and links with nothing to mark where one item ends and the next begins.
fn children_of(node: &RawNode, path: &mut Path, notes: &mut Vec<Note>) -> Vec<Block> {
    let mut blocks = Vec::new();
    let children = &node.children;
    let mut index = 0;

    while index < children.len() {
        let shape = children[index].signature();
        let mut end = index + 1;
        while end < children.len() && children[end].signature() == shape {
            end += 1;
        }

        if end - index >= MIN_LIST_ITEMS && repeats_meaningfully(&children[index]) {
            let items: Vec<Vec<Block>> = children[index..end]
                .iter()
                .map(|child| block_for(child, path, notes))
                .filter(|item| !item.is_empty())
                .collect();

            // Items can vanish once classified (a run of empty wrappers, say), so the
            // threshold is re-checked against what actually survived.
            if items.len() >= MIN_LIST_ITEMS {
                let run = &children[index..end];
                blocks.push(Block::List {
                    shape,
                    items,
                    flow: run_flow(node, run),
                    carded: run
                        .iter()
                        .all(|item| item.layout.is_some_and(|layout| layout.has_surface)),
                });
            } else {
                blocks.extend(items.into_iter().flatten());
            }
            index = end;
            continue;
        }

        blocks.extend(block_for(&children[index], path, notes));
        index += 1;
    }

    blocks
}

/// Which way a repeated run was laid out.
///
/// Taken from the items' own positions rather than the parent's `display`, because a flex
/// container that wrapped onto several lines is still, visually, a grid of cards — and that
/// is what the reader sees.
fn run_flow(parent: &RawNode, run: &[RawNode]) -> Flow {
    if parent.layout.is_some_and(|layout| layout.children_inline) {
        return Flow::Horizontal;
    }
    // Two items sharing a row is enough: it cannot have been a vertical stack.
    let side_by_side = run
        .windows(2)
        .any(|pair| match (pair[0].layout, pair[1].layout) {
            (Some(a), Some(b)) => b.top < a.top + a.height && b.top + b.height > a.top,
            _ => false,
        });
    if side_by_side {
        Flow::Horizontal
    } else {
        Flow::Vertical
    }
}

/// Whether a repeated sibling is a *structure* worth collapsing.
///
/// A run of `<p>` is prose, not a feed. A run of anything with a subtree, or of the tags that
/// are inherently list-like, is the repetition B7 is about.
fn repeats_meaningfully(node: &RawNode) -> bool {
    !node.children.is_empty() || matches!(node.tag.as_str(), "li" | "a" | "option")
}

/// Classifies one node into zero or more blocks.
///
/// Returning a `Vec` is what lets structural wrappers — the endless `<div><div><div>` of a
/// real site — dissolve into their children instead of becoming meaningless nesting.
fn block_for(node: &RawNode, path: &mut Path, notes: &mut Vec<Note>) -> Vec<Block> {
    if IGNORED.contains(&node.tag.as_str()) || is_hidden(node) {
        return Vec::new();
    }

    if node.shadow == Shadow::Closed {
        notes.push(Note::ClosedShadowRoot {
            tag: node.tag.clone(),
            path: path.display(),
        });
        return Vec::new();
    }

    path.0.push(node.tag.clone());
    let blocks = classify_node(node, path, notes);
    path.0.pop();
    blocks
}

fn classify_node(node: &RawNode, path: &mut Path, notes: &mut Vec<Note>) -> Vec<Block> {
    if let Some(leaf) = leaf_block(node) {
        return vec![leaf];
    }

    let children = children_of(node, path, notes);
    if children.is_empty() {
        return Vec::new();
    }

    match node.tag.as_str() {
        "form" => vec![Block::Form {
            action: node.attr("action").map(ToOwned::to_owned),
            method: node.attr("method").unwrap_or("get").to_ascii_lowercase(),
            children,
        }],
        _ => match group_role(node) {
            Some(role) => vec![Block::Group { role, children }],
            // A wrapper with no semantics of its own contributes nothing but its children —
            // unless the arrangement itself was the meaning. A table row, a toolbar or a
            // label beside its value all read as one line, and flattening them stacks their
            // parts into an unreadable column.
            None if children.len() > 1 && laid_out_inline(node) => {
                vec![Block::Group {
                    role: GroupRole::Inline,
                    children,
                }]
            }
            None => children,
        },
    }
}

/// Blocks that are fully determined by one element and never recurse.
fn leaf_block(node: &RawNode) -> Option<Block> {
    match node.tag.as_str() {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let text = node.text_content();
            let level = node.tag[1..].parse().unwrap_or(6);
            (!text.is_empty()).then_some(Block::Heading { level, text })
        }
        "img" => node.attr("src").map(|src| Block::Image {
            src: src.to_owned(),
            alt: node
                .attr("alt")
                .filter(|alt| !alt.is_empty())
                .map(ToOwned::to_owned),
            role: image_role(node),
        }),
        "a" => {
            let text = node.text_content();
            let href = node.attr("href")?;
            (!text.is_empty()).then(|| Block::Link {
                href: href.to_owned(),
                text,
            })
        }
        "button" => {
            let label = node.text_content();
            (!label.is_empty()).then_some(Block::Button { label })
        }
        "p" | "li" | "span" | "figcaption" | "blockquote" | "label" | "td" | "th" => {
            // Only a leaf when it really is one; a <p> wrapping a link still has structure.
            if node.children.iter().any(is_structural) {
                return None;
            }
            let text = node.text_content();
            (!text.is_empty()).then(|| Block::Text {
                text,
                role: text_role(node),
            })
        }
        "input" | "textarea" | "select" => Some(field(node)),
        _ => {
            // A custom element or div holding nothing but text is a text block.
            if node.children.is_empty() {
                let text = node.text_content();
                return (!text.is_empty()).then(|| Block::Text {
                    text,
                    role: text_role(node),
                });
            }
            None
        }
    }
}

/// Whether a child contributes structure, as opposed to being inline decoration.
fn is_structural(node: &RawNode) -> bool {
    !matches!(
        node.tag.as_str(),
        "b" | "i" | "em" | "strong" | "small" | "u" | "s" | "sub" | "sup" | "br" | "wbr" | "code"
    )
}

fn field(node: &RawNode) -> Block {
    let input_type = node.attr("type").unwrap_or("text").to_ascii_lowercase();
    let kind = match (node.tag.as_str(), input_type.as_str()) {
        ("textarea", _) => FieldKind::LongText,
        ("select", _) => FieldKind::Choice,
        (_, "number" | "range") => FieldKind::Number,
        (_, "checkbox" | "radio") => FieldKind::Checkbox,
        (_, "date" | "datetime-local" | "month" | "time" | "week") => FieldKind::Date,
        (_, "text" | "search" | "email" | "tel" | "url" | "password") => FieldKind::Text,
        // `submit`/`button` inputs are buttons, but modelling them as fields keeps the form
        // shape honest; the emitter decides how to paint them.
        _ => FieldKind::Other,
    };

    Block::Field {
        kind,
        name: node.attr("name").map(ToOwned::to_owned),
        label: node
            .attr("aria-label")
            .or_else(|| node.attr("placeholder"))
            .map(ToOwned::to_owned),
        value: node.attr("value").map(ToOwned::to_owned),
    }
}

/// Whether this element put its children on one line.
fn laid_out_inline(node: &RawNode) -> bool {
    node.layout.is_some_and(|layout| layout.children_inline) || matches!(node.tag.as_str(), "tr")
}

fn group_role(node: &RawNode) -> Option<GroupRole> {
    let role = node.attr("role").unwrap_or_default();
    match (node.tag.as_str(), role) {
        ("nav", _) | (_, "navigation") => Some(GroupRole::Navigation),
        ("header", _) | (_, "banner") => Some(GroupRole::Header),
        ("footer", _) | (_, "contentinfo") => Some(GroupRole::Footer),
        ("main", _) | (_, "main") => Some(GroupRole::Main),
        ("aside", _) | (_, "complementary") => Some(GroupRole::Aside),
        ("section" | "article", _) => Some(GroupRole::Section),
        _ => None,
    }
}

fn is_hidden(node: &RawNode) -> bool {
    node.attrs.contains_key("hidden")
        || node.attr("aria-hidden") == Some("true")
        || node.attr("type") == Some("hidden")
}
