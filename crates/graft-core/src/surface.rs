//! Checking that a value really is an A2UI surface (G22).
//!
//! Import takes a file from outside Graft, so it cannot assume anything. A file that is
//! merely *JSON* will otherwise sail through, be saved, and then fail at render time as a
//! blank page — long after the user has stopped associating the failure with the import.

use serde_json::Value;

use crate::emit::ROOT_ID;

/// Why a value is not a usable surface.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SurfaceError {
    /// Not a `createSurface` message at all.
    NotACreateSurface,
    /// `components` is missing, not an array, or empty.
    NoComponents,
    /// No component with id `root`.
    NoRoot,
    /// A component has no id, or two share one.
    BadId(String),
    /// A child reference points at a component that is not in the map.
    DanglingChild { parent: String, child: String },
}

impl std::fmt::Display for SurfaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotACreateSurface => write!(f, "not an A2UI createSurface message"),
            Self::NoComponents => write!(f, "createSurface.components is missing or empty"),
            Self::NoRoot => write!(f, "no component with id `{ROOT_ID}`"),
            Self::BadId(detail) => write!(f, "bad component id: {detail}"),
            Self::DanglingChild { parent, child } => {
                write!(f, "component {parent} references missing child {child}")
            }
        }
    }
}

impl std::error::Error for SurfaceError {}

/// Checks that `value` is a surface this build can render.
///
/// Structural only: it does not re-check the catalog, which the renderer does anyway and
/// would mean carrying the schemas into the extension's wasm. What it does catch is the class
/// of problem that turns into a silent blank page — no root, or a reference into nothing.
///
/// # Errors
/// With the first problem found.
pub fn check(value: &Value) -> Result<(), SurfaceError> {
    let components = value
        .pointer("/createSurface/components")
        .ok_or(SurfaceError::NotACreateSurface)?
        .as_array()
        .ok_or(SurfaceError::NoComponents)?;
    if components.is_empty() {
        return Err(SurfaceError::NoComponents);
    }

    let mut ids = std::collections::BTreeSet::new();
    for component in components {
        let id = component
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| SurfaceError::BadId("a component has no id".to_owned()))?;
        if !ids.insert(id.to_owned()) {
            return Err(SurfaceError::BadId(format!("{id} appears twice")));
        }
    }
    if !ids.contains(ROOT_ID) {
        return Err(SurfaceError::NoRoot);
    }

    for component in components {
        let parent = component["id"].as_str().unwrap_or_default();
        for child in child_ids(component) {
            if !ids.contains(&child) {
                return Err(SurfaceError::DanglingChild {
                    parent: parent.to_owned(),
                    child,
                });
            }
        }
    }
    Ok(())
}

fn child_ids(component: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(child) = component.get("child").and_then(Value::as_str) {
        out.push(child.to_owned());
    }
    if let Some(children) = component.get("children").and_then(Value::as_array) {
        out.extend(
            children
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned),
        );
    }
    out
}
