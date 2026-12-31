//! Core, browser-independent logic for Graft: the page model, the classifier, the A2UI
//! emitter and the persisted record types.
//!
//! Nothing here touches the DOM. `graft-dom` walks a live document into [`raw::RawNode`], and
//! everything downstream of that is pure Rust, so the interesting decisions — what counts as
//! a list, how a page becomes a surface, how a stored record migrates — are ordinary
//! `cargo test` territory rather than browser tests.

pub mod classify;
pub mod emit;
pub mod mutate;
pub mod page;
pub mod raw;
pub mod store;
pub mod surface;

pub use page::{Block, FieldKind, Flow, GroupRole, ImageRole, Note, PageModel, TextRole};
pub use raw::{Layout, RawNode, Shadow};
