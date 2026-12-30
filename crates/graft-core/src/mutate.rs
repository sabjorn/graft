//! Editing a surface by changing its component map (E15-E17).
//!
//! Every edit is a change to the flat adjacency list and nothing else. The renderer is then
//! re-run from the map, so the DOM is never touched directly — which is what keeps an edited
//! surface exportable, persistable and still valid against the catalog. Editing the DOM would
//! produce something that looks right and can no longer be saved or shipped.

use serde_json::{Map, Value};

use crate::emit::ROOT_ID;

/// Why an edit could not be applied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MutationError {
    /// The surface JSON is not shaped like a `createSurface` message.
    Malformed(String),
    /// No component with that id.
    NotFound(String),
    /// The root cannot be removed or moved; it is the surface.
    RootIsFixed,
    /// A move asked for a position that does not exist.
    NoSuchPosition,
}

impl std::fmt::Display for MutationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(what) => write!(f, "surface is malformed: {what}"),
            Self::NotFound(id) => write!(f, "no component with id {id}"),
            Self::RootIsFixed => write!(f, "the root component cannot be removed or moved"),
            Self::NoSuchPosition => write!(f, "no such position"),
        }
    }
}

impl std::error::Error for MutationError {}

/// Which way a component moves among its siblings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Earlier,
    Later,
}

/// Removes a component and everything that depended on it.
///
/// # Errors
/// If the surface is malformed, the id is unknown, or the id is the root.
pub fn remove(surface: &mut Value, id: &str) -> Result<(), MutationError> {
    if id == ROOT_ID {
        return Err(MutationError::RootIsFixed);
    }
    let components = components_mut(surface)?;
    if !components.iter().any(|c| component_id(c) == Some(id)) {
        return Err(MutationError::NotFound(id.to_owned()));
    }

    detach(components, id);

    // `Card.child` and `Button.child` are *required*: a parent whose only child just went away
    // is no longer a valid component, so removal has to cascade upwards rather than leave a
    // dangling reference the catalog would reject.
    while let Some(orphaned) = components
        .iter()
        .find(|c| c.get("child").is_some_and(Value::is_null))
        .and_then(component_id)
        .map(ToOwned::to_owned)
    {
        detach(components, &orphaned);
    }

    components.retain(|c| !matches!(c.get("child"), Some(Value::Null)));
    collect_garbage(components);
    Ok(())
}

/// Detaches `id` from the map: drops its component and every reference to it.
fn detach(components: &mut Vec<Value>, id: &str) {
    components.retain(|c| component_id(c) != Some(id));
    for component in components.iter_mut() {
        if component.get("child").and_then(Value::as_str) == Some(id) {
            // Marked rather than removed, so the cascade above can find it.
            component["child"] = Value::Null;
        }
        if let Some(children) = component.get_mut("children").and_then(Value::as_array_mut) {
            children.retain(|child| child.as_str() != Some(id));
        }
    }
}

/// Moves a component one position earlier or later among its siblings.
///
/// # Errors
/// If the surface is malformed, the id is unknown or the root, the component has no sibling
/// list, or it is already at the end it is moving towards.
pub fn move_among_siblings(
    surface: &mut Value,
    id: &str,
    direction: Direction,
) -> Result<(), MutationError> {
    if id == ROOT_ID {
        return Err(MutationError::RootIsFixed);
    }
    let components = components_mut(surface)?;

    let siblings = components
        .iter_mut()
        .filter_map(|c| c.get_mut("children").and_then(Value::as_array_mut))
        .find(|children| children.iter().any(|child| child.as_str() == Some(id)))
        .ok_or_else(|| MutationError::NotFound(id.to_owned()))?;

    let from = siblings
        .iter()
        .position(|child| child.as_str() == Some(id))
        .ok_or_else(|| MutationError::NotFound(id.to_owned()))?;
    let to = match direction {
        Direction::Earlier => from.checked_sub(1).ok_or(MutationError::NoSuchPosition)?,
        Direction::Later if from + 1 < siblings.len() => from + 1,
        Direction::Later => return Err(MutationError::NoSuchPosition),
    };
    siblings.swap(from, to);
    Ok(())
}

/// Moves a component to a position under a different parent.
///
/// # Errors
/// If the surface is malformed, either id is unknown, the moved id is the root, the new parent
/// takes a list of children, or `index` is past the end.
pub fn move_to(
    surface: &mut Value,
    id: &str,
    new_parent: &str,
    index: usize,
) -> Result<(), MutationError> {
    if id == ROOT_ID {
        return Err(MutationError::RootIsFixed);
    }
    if id == new_parent || is_descendant(surface, id, new_parent)? {
        return Err(MutationError::Malformed(format!(
            "{new_parent} is inside {id}; moving it there would detach the subtree"
        )));
    }
    let components = components_mut(surface)?;
    if !components.iter().any(|c| component_id(c) == Some(id)) {
        return Err(MutationError::NotFound(id.to_owned()));
    }

    // Unlink from the old parent without touching the component itself.
    for component in components.iter_mut() {
        if let Some(children) = component.get_mut("children").and_then(Value::as_array_mut) {
            children.retain(|child| child.as_str() != Some(id));
        }
    }

    let target = components
        .iter_mut()
        .find(|c| component_id(c) == Some(new_parent))
        .ok_or_else(|| MutationError::NotFound(new_parent.to_owned()))?;
    let children = target
        .get_mut("children")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            MutationError::Malformed(format!("{new_parent} does not take a list of children"))
        })?;
    if index > children.len() {
        return Err(MutationError::NoSuchPosition);
    }
    children.insert(index, Value::String(id.to_owned()));
    Ok(())
}

/// Whether `candidate` sits anywhere beneath `ancestor`.
fn is_descendant(surface: &Value, ancestor: &str, candidate: &str) -> Result<bool, MutationError> {
    let components = components(surface)?;
    let mut frontier = vec![ancestor.to_owned()];
    let mut seen = std::collections::BTreeSet::new();

    while let Some(id) = frontier.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if id == candidate && id != ancestor {
            return Ok(true);
        }
        if let Some(component) = components.iter().find(|c| component_id(c) == Some(&id)) {
            frontier.extend(child_ids(component));
        }
    }
    Ok(false)
}

/// Drops components no longer reachable from the root.
///
/// Without this a removal leaves the subtree behind: invisible, still exported, still saved,
/// and growing with every edit.
fn collect_garbage(components: &mut Vec<Value>) {
    let mut reachable = std::collections::BTreeSet::new();
    let mut frontier = vec![ROOT_ID.to_owned()];

    while let Some(id) = frontier.pop() {
        if !reachable.insert(id.clone()) {
            continue;
        }
        if let Some(component) = components.iter().find(|c| component_id(c) == Some(&id)) {
            frontier.extend(child_ids(component));
        }
    }

    components.retain(|c| component_id(c).is_some_and(|id| reachable.contains(id)));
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

fn component_id(component: &Value) -> Option<&str> {
    component.get("id").and_then(Value::as_str)
}

fn components(surface: &Value) -> Result<&Vec<Value>, MutationError> {
    surface
        .pointer("/createSurface/components")
        .and_then(Value::as_array)
        .ok_or_else(|| MutationError::Malformed("no createSurface.components array".to_owned()))
}

fn components_mut(surface: &mut Value) -> Result<&mut Vec<Value>, MutationError> {
    surface
        .pointer_mut("/createSurface/components")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| MutationError::Malformed("no createSurface.components array".to_owned()))
}

/// A component's entry in the map, for inspection.
#[must_use]
pub fn find<'a>(surface: &'a Value, id: &str) -> Option<&'a Map<String, Value>> {
    components(surface)
        .ok()?
        .iter()
        .find(|c| component_id(c) == Some(id))?
        .as_object()
}
