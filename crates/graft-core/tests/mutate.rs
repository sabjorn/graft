//! Manipulation tests: E16 (edits are map mutations) and E17 (edited surfaces still validate).

// Host-only: the schema validator and the A2UI runtime are native dev-dependencies, and this
// whole suite exists so these checks need no browser.
#![cfg(not(target_arch = "wasm32"))]

mod catalog;

use graft_core::emit::{ROOT_ID, emit_surface};
use graft_core::mutate::{
    Direction, MutationError, add, find, move_among_siblings, move_to, remove,
};
use graft_core::{Block, FieldKind, GroupRole, ImageRole, PageModel};
use serde_json::Value;

fn model(blocks: Vec<Block>) -> PageModel {
    PageModel {
        url: "https://example.com/".into(),
        title: "Example".into(),
        blocks,
        notes: Vec::new(),
    }
}

/// A surface with a nav of three links, a heading, an image and a form.
fn sample() -> Value {
    emit_surface(
        &model(vec![
            Block::Heading {
                level: 1,
                text: "Title".into(),
            },
            Block::Group {
                role: GroupRole::Navigation,
                children: vec![
                    Block::Link {
                        href: "/a".into(),
                        text: "A".into(),
                    },
                    Block::Link {
                        href: "/b".into(),
                        text: "B".into(),
                    },
                    Block::Link {
                        href: "/c".into(),
                        text: "C".into(),
                    },
                ],
            },
            Block::Image {
                src: "/i.png".into(),
                alt: None,
                role: ImageRole::Thumbnail,
            },
            Block::Form {
                action: Some("/go".into()),
                method: "get".into(),
                children: vec![Block::Field {
                    kind: FieldKind::Text,
                    name: Some("q".into()),
                    label: Some("Q".into()),
                    value: None,
                }],
            },
        ]),
        "s1",
    )
}

fn components(surface: &Value) -> &Vec<Value> {
    surface["createSurface"]["components"].as_array().unwrap()
}

fn ids(surface: &Value) -> Vec<String> {
    components(surface)
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

fn root_children(surface: &Value) -> Vec<String> {
    find(surface, ROOT_ID).unwrap()["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_owned())
        .collect()
}

fn id_of(surface: &Value, component: &str, nth: usize) -> String {
    components(surface)
        .iter()
        .filter(|c| c["component"] == component)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {component} #{nth}"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn e16_remove_detaches_the_component_from_the_map() {
    let mut surface = sample();
    let image = id_of(&surface, "Image", 0);
    assert!(root_children(&surface).contains(&image));

    remove(&mut surface, &image).expect("removing an image should work");

    assert!(
        !ids(&surface).contains(&image),
        "component is gone from the map"
    );
    assert!(
        !root_children(&surface).contains(&image),
        "and so is the reference to it"
    );
}

#[test]
fn e16_remove_collects_the_orphaned_subtree() {
    // Removing a container must not leave its children behind: invisible, still exported,
    // still saved, and growing with every edit.
    let mut surface = sample();
    let nav = id_of(&surface, "Row", 0);
    let before = ids(&surface).len();

    remove(&mut surface, &nav).expect("removing the nav should work");

    let after = ids(&surface).len();
    assert!(
        after <= before - 7,
        "the nav plus its 3 buttons and their 3 labels should go: {before} -> {after}"
    );
    catalog::assert_surface_valid(&surface);
}

#[test]
fn e16_removing_a_required_child_cascades_to_its_parent() {
    // Button.child is required, so a button whose label is removed is no longer a valid
    // component and must go too, rather than being left dangling.
    let mut surface = sample();
    let button = id_of(&surface, "Button", 0);
    let label = find(&surface, &button).unwrap()["child"]
        .as_str()
        .unwrap()
        .to_owned();

    remove(&mut surface, &label).expect("removing a button label should work");

    assert!(
        !ids(&surface).contains(&button),
        "the button goes with its label"
    );
    catalog::assert_surface_valid(&surface);
}

#[test]
fn e16_the_root_cannot_be_removed() {
    let mut surface = sample();
    assert_eq!(
        remove(&mut surface, ROOT_ID),
        Err(MutationError::RootIsFixed)
    );
}

#[test]
fn e16_removing_an_unknown_id_is_an_error_not_a_silent_no_op() {
    let mut surface = sample();
    assert_eq!(
        remove(&mut surface, "nope"),
        Err(MutationError::NotFound("nope".into()))
    );
}

#[test]
fn e16_move_reorders_siblings_without_changing_the_set() {
    let mut surface = sample();
    let before = root_children(&surface);
    let second = before[1].clone();

    move_among_siblings(&mut surface, &second, Direction::Earlier).expect("should move");

    let after = root_children(&surface);
    assert_eq!(after[0], second, "it moved to the front");
    assert_eq!(
        {
            let mut sorted = after.clone();
            sorted.sort();
            sorted
        },
        {
            let mut sorted = before.clone();
            sorted.sort();
            sorted
        },
        "a move changes order, never membership"
    );
    catalog::assert_surface_valid(&surface);
}

#[test]
fn e16_move_past_either_end_is_refused() {
    let mut surface = sample();
    let children = root_children(&surface);
    assert_eq!(
        move_among_siblings(&mut surface, &children[0], Direction::Earlier),
        Err(MutationError::NoSuchPosition)
    );
    let last = children.last().unwrap();
    assert_eq!(
        move_among_siblings(&mut surface, last, Direction::Later),
        Err(MutationError::NoSuchPosition)
    );
}

#[test]
fn e16_move_to_reparents_at_the_requested_index() {
    let mut surface = sample();
    let nav = id_of(&surface, "Row", 0);
    let image = id_of(&surface, "Image", 0);

    move_to(&mut surface, &image, &nav, 0).expect("should reparent");

    let nav_children = find(&surface, &nav).unwrap()["children"]
        .as_array()
        .unwrap();
    assert_eq!(nav_children[0], image, "inserted at the index asked for");
    assert!(
        !root_children(&surface).contains(&image),
        "and unlinked from its old parent"
    );
    catalog::assert_surface_valid(&surface);
}

#[test]
fn e16_move_into_own_subtree_is_refused() {
    // Allowing it would detach the subtree from the root entirely, and the garbage collector
    // would then delete the thing being moved.
    let mut surface = sample();
    let nav = id_of(&surface, "Row", 0);
    let link = find(&surface, &nav).unwrap()["children"][0]
        .as_str()
        .unwrap()
        .to_owned();

    let result = move_to(&mut surface, &nav, &link, 0);
    assert!(
        matches!(result, Err(MutationError::Malformed(_))),
        "got {result:?}"
    );
}

#[test]
fn h24_add_inserts_a_component_and_allocates_its_id() {
    let mut surface = sample();
    let before = root_children(&surface);

    let id = add(
        &mut surface,
        ROOT_ID,
        0,
        &serde_json::json!({ "component": "Text", "text": "Added by an agent" }),
    )
    .expect("should add");

    assert_eq!(
        root_children(&surface)[0],
        id,
        "inserted at the index asked for"
    );
    assert_eq!(root_children(&surface).len(), before.len() + 1);
    assert_eq!(find(&surface, &id).unwrap()["text"], "Added by an agent");
    catalog::assert_surface_valid(&surface);
}

#[test]
fn h24_add_ignores_any_id_the_caller_supplies() {
    // An agent picking its own id would eventually collide with an emitted one, and a
    // duplicate silently breaks every reference that then resolves to the wrong component.
    let mut surface = sample();
    let existing = id_of(&surface, "Image", 0);

    let id = add(
        &mut surface,
        ROOT_ID,
        0,
        &serde_json::json!({ "id": existing, "component": "Text", "text": "hi" }),
    )
    .expect("should add");

    assert_ne!(id, existing);
    catalog::assert_surface_valid(&surface);
}

#[test]
fn h24_added_ids_are_not_reused_after_a_removal() {
    // A stale reference held by an agent must not start resolving to a different component.
    let mut surface = sample();
    let first = add(
        &mut surface,
        ROOT_ID,
        0,
        &serde_json::json!({ "component": "Divider" }),
    )
    .expect("add");
    remove(&mut surface, &first).expect("remove");
    let second = add(
        &mut surface,
        ROOT_ID,
        0,
        &serde_json::json!({ "component": "Divider" }),
    )
    .expect("add again");

    assert_ne!(first, second, "an id is never handed out twice");
}

#[test]
fn h24_add_refuses_a_value_that_is_not_a_component() {
    let mut surface = sample();
    assert!(matches!(
        add(
            &mut surface,
            ROOT_ID,
            0,
            &serde_json::json!("just a string")
        ),
        Err(MutationError::Malformed(_))
    ));
    assert!(matches!(
        add(
            &mut surface,
            ROOT_ID,
            0,
            &serde_json::json!({ "text": "no type" })
        ),
        Err(MutationError::Malformed(_))
    ));
}

#[test]
fn h24_add_under_an_unknown_parent_is_an_error() {
    let mut surface = sample();
    assert_eq!(
        add(
            &mut surface,
            "nope",
            0,
            &serde_json::json!({ "component": "Divider" })
        ),
        Err(MutationError::NotFound("nope".into()))
    );
}

#[test]
fn e17_surface_still_validates_after_a_sequence_of_edits() {
    let mut surface = sample();
    catalog::assert_surface_valid(&surface);

    let image = id_of(&surface, "Image", 0);
    let nav = id_of(&surface, "Row", 0);

    move_to(&mut surface, &image, &nav, 0).expect("reparent");
    catalog::assert_surface_valid(&surface);

    move_among_siblings(&mut surface, &image, Direction::Later).expect("reorder");
    catalog::assert_surface_valid(&surface);

    remove(&mut surface, &image).expect("remove");
    catalog::assert_surface_valid(&surface);

    remove(&mut surface, &nav).expect("remove the nav too");
    catalog::assert_surface_valid(&surface);

    add(
        &mut surface,
        ROOT_ID,
        0,
        &serde_json::json!({ "component": "Divider" }),
    )
    .expect("add");
    catalog::assert_surface_valid(&surface);
}

#[test]
fn e17_every_remaining_child_reference_still_resolves() {
    let mut surface = sample();
    let nav = id_of(&surface, "Row", 0);
    remove(&mut surface, &nav).expect("remove");

    // assert_surface_valid checks this too, but stating it directly is what makes the point:
    // a dangling reference is how an edit turns into a renderer painting a hole.
    let present: Vec<String> = ids(&surface);
    for component in components(&surface) {
        if let Some(children) = component.get("children").and_then(Value::as_array) {
            for child in children {
                let child = child.as_str().unwrap();
                assert!(
                    present.iter().any(|id| id == child),
                    "dangling child {child}"
                );
            }
        }
        if let Some(child) = component.get("child").and_then(Value::as_str) {
            assert!(
                present.iter().any(|id| id == child),
                "dangling child {child}"
            );
        }
    }
}
