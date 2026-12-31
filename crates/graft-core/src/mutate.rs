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

/// Inserts a new component under `parent` at `index`, returning the id it was given.
///
/// The id is allocated here rather than taken from the caller: an agent picking its own would
/// eventually collide with an emitted one, and a duplicate id silently breaks every reference
/// that resolves to the wrong component.
///
/// # Errors
/// If the surface is malformed, the parent is unknown or does not take a list of children,
/// `index` is past the end, or the component is not an object naming a `component` type.
pub fn add(
    surface: &mut Value,
    parent: &str,
    index: usize,
    component: &Value,
) -> Result<String, MutationError> {
    let spec = component
        .as_object()
        .ok_or_else(|| MutationError::Malformed("a component must be a JSON object".to_owned()))?;
    if !spec.get("component").is_some_and(Value::is_string) {
        return Err(MutationError::Malformed(
            "a component must name a `component` type".to_owned(),
        ));
    }

    let id = {
        let components = components(surface)?;
        if !components.iter().any(|c| component_id(c) == Some(parent)) {
            return Err(MutationError::NotFound(parent.to_owned()));
        }
        next_id(surface)?
    };
    let components = components_mut(surface)?;
    let mut spec = spec.clone();
    // Any id the caller supplied is discarded, not honoured.
    spec.insert("id".to_owned(), Value::String(id.clone()));

    let target = components
        .iter_mut()
        .find(|c| component_id(c) == Some(parent))
        .ok_or_else(|| MutationError::NotFound(parent.to_owned()))?;
    let children = target
        .get_mut("children")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            MutationError::Malformed(format!("{parent} does not take a list of children"))
        })?;
    if index > children.len() {
        return Err(MutationError::NoSuchPosition);
    }
    children.insert(index, Value::String(id.clone()));
    components.push(Value::Object(spec));
    Ok(id)
}

/// Where the id high-water mark is kept in the data model.
///
/// The data model is free-form application state in A2UI, so this is a legal place for it and
/// it survives export and import — unlike a counter held in memory, which would reset and
/// start handing out ids that an older export already used.
const NEXT_ID_PATH: &str = "nextComponentId";

/// Allocates an id no component has ever had in this surface.
///
/// Counting past the highest id currently *present* is not enough: remove the newest
/// component and that id becomes free again, so a stale reference held by an agent would
/// silently start resolving to a different component. The mark only ever goes up.
fn next_id(surface: &mut Value) -> Result<String, MutationError> {
    let highest_present = components(surface)?
        .iter()
        .filter_map(component_id)
        .filter_map(|id| id.strip_prefix('c'))
        .filter_map(|n| n.parse::<u64>().ok())
        .max()
        .unwrap_or(0);

    let data_model = surface
        .pointer_mut("/createSurface/dataModel")
        .ok_or_else(|| MutationError::Malformed("no createSurface.dataModel".to_owned()))?
        .as_object_mut()
        .ok_or_else(|| MutationError::Malformed("dataModel is not an object".to_owned()))?;

    // An imported surface has no mark, so it starts from whatever is actually in the map.
    let mark = data_model
        .get(NEXT_ID_PATH)
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .max(highest_present + 1);
    data_model.insert(NEXT_ID_PATH.to_owned(), Value::from(mark + 1));

    Ok(format!("c{mark}"))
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
