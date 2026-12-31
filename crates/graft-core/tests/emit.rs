//! Emitter tests: C9 (page model becomes one `createSurface`) and C10 (it validates against
//! the upstream Basic Catalog schemas).

// Host-only: the schema validator and the A2UI runtime are native dev-dependencies, and this
// whole suite exists so these checks need no browser.
#![cfg(not(target_arch = "wasm32"))]

mod catalog;

use graft_core::classify::classify;
use graft_core::emit::{CATALOG_ID, PROTOCOL_VERSION, ROOT_ID, emit_surface};
use graft_core::{Block, FieldKind, Flow, GroupRole, ImageRole, PageModel, RawNode, TextRole};
use std::collections::BTreeSet;

use serde_json::Value;

fn model(blocks: Vec<Block>) -> PageModel {
    PageModel {
        url: "https://example.com/".into(),
        title: "Example".into(),
        blocks,
        notes: Vec::new(),
    }
}

fn surface_of(message: &Value) -> &Value {
    &message["createSurface"]
}

fn components(message: &Value) -> &Vec<Value> {
    surface_of(message)["components"].as_array().unwrap()
}

fn component_by_id<'a>(message: &'a Value, id: &str) -> &'a Value {
    components(message)
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("no component with id {id}"))
}

#[test]
fn c9_emits_one_create_surface_with_components_and_data_model() {
    let message = emit_surface(
        &model(vec![
            Block::Heading {
                level: 1,
                text: "Title".into(),
            },
            Block::Text {
                text: "Body".into(),
                role: TextRole::Body,
            },
        ]),
        "s1",
    );

    assert_eq!(message["version"], PROTOCOL_VERSION);
    let surface = surface_of(&message);
    assert_eq!(surface["surfaceId"], "s1");
    assert_eq!(surface["catalogId"], CATALOG_ID);
    assert_ne!(components(&message).len(), 0);

    // The data model is populated, not an empty stub.
    assert_eq!(surface["dataModel"]["page"]["url"], "https://example.com/");
    assert_eq!(surface["dataModel"]["page"]["title"], "Example");

    // Exactly one message, and it is a createSurface.
    assert!(message.get("updateComponents").is_none());
    assert!(message.get("deleteSurface").is_none());
}

#[test]
fn c9_root_is_a_column_referencing_top_level_blocks() {
    let message = emit_surface(
        &model(vec![
            Block::Heading {
                level: 1,
                text: "Title".into(),
            },
            Block::Text {
                text: "Body".into(),
                role: TextRole::Body,
            },
        ]),
        "s1",
    );

    let root = component_by_id(&message, ROOT_ID);
    assert_eq!(root["component"], "Column");
    assert_eq!(root["children"].as_array().unwrap().len(), 2);
}

#[test]
fn c9_children_are_referenced_by_id_never_nested_inline() {
    // The adjacency list is what makes E15-E17 a map edit rather than a tree rewrite, so it
    // matters that no component ever embeds another.
    let message = emit_surface(
        &model(vec![Block::Group {
            role: GroupRole::Main,
            children: vec![
                Block::Text {
                    text: "one".into(),
                    role: TextRole::Body,
                },
                Block::Text {
                    text: "two".into(),
                    role: TextRole::Body,
                },
            ],
        }]),
        "s1",
    );

    for component in components(&message) {
        if let Some(children) = component.get("children").and_then(Value::as_array) {
            assert!(
                children.iter().all(Value::is_string),
                "children must be ids: {component}"
            );
            assert_ne!(children.len(), 0, "an empty child list is never emitted");
        }
        if let Some(child) = component.get("child") {
            assert!(child.is_string(), "child must be an id: {component}");
        }
    }
}

#[test]
fn c9_headings_are_emphasised_with_markdown() {
    // The catalog has no heading component, `weight` is flex-grow rather than font weight,
    // and the runtime rejects `@accessibility`. Text's inline Markdown subset is what is left.
    let message = emit_surface(
        &model(vec![
            Block::Heading {
                level: 1,
                text: "Big".into(),
            },
            Block::Heading {
                level: 5,
                text: "Small".into(),
            },
        ]),
        "s1",
    );

    let texts: Vec<_> = components(&message)
        .iter()
        .filter(|c| c["component"] == "Text")
        .collect();
    assert_eq!(texts.len(), 2);
    assert_eq!(texts[0]["text"], "**Big**");
    assert_eq!(texts[1]["text"], "*Small*");
}

#[test]
fn c9_headings_already_containing_markdown_are_left_alone() {
    // Wrapping these would nest markers and the parser would render literal asterisks.
    let message = emit_surface(
        &model(vec![Block::Heading {
            level: 1,
            text: "Hot **deals**".into(),
        }]),
        "s1",
    );

    let text = components(&message)
        .iter()
        .find(|c| c["component"] == "Text")
        .expect("a Text component");
    assert_eq!(text["text"], "Hot **deals**");
}

#[test]
fn c10_a_surface_with_a_reserved_key_is_rejected_by_the_runtime() {
    // Guards the lesson directly: `@accessibility` is valid per the upstream ComponentCommon
    // schema and refused by the runtime, so schema validity alone proves nothing.
    let mut message = emit_surface(
        &model(vec![Block::Text {
            text: "hi".into(),
            role: TextRole::Body,
        }]),
        "s1",
    );
    message["createSurface"]["components"][0]
        .as_object_mut()
        .expect("a component object")
        .insert(
            "@accessibility".to_owned(),
            serde_json::json!({ "label": "nope" }),
        );

    let result = std::panic::catch_unwind(|| catalog::assert_runtime_accepts(&message));
    assert!(
        result.is_err(),
        "the runtime should reject a reserved @ key"
    );
}

#[test]
fn c9_links_keep_their_href_in_the_action_context() {
    let message = emit_surface(
        &model(vec![Block::Link {
            href: "/somewhere".into(),
            text: "Go".into(),
        }]),
        "s1",
    );

    let button = components(&message)
        .iter()
        .find(|c| c["component"] == "Button")
        .expect("a link should emit a Button");
    assert_eq!(button["variant"], "borderless");
    assert_eq!(button["action"]["event"]["context"]["href"], "/somewhere");

    // Its label is a separate Text component, referenced by id.
    let child = button["child"].as_str().unwrap();
    assert_eq!(component_by_id(&message, child)["text"], "Go");
}

#[test]
fn c9_inputs_bind_two_way_into_the_data_model() {
    let message = emit_surface(
        &model(vec![Block::Form {
            action: Some("/search".into()),
            method: "get".into(),
            children: vec![Block::Field {
                kind: FieldKind::Text,
                name: Some("q".into()),
                label: Some("Search".into()),
                value: Some("rust".into()),
            }],
        }]),
        "s1",
    );

    let field = components(&message)
        .iter()
        .find(|c| c["component"] == "TextField")
        .expect("a text field");
    assert_eq!(field["value"]["@path"], "/fields/q");
    // The slot exists in the data model and carries the element's initial value.
    assert_eq!(surface_of(&message)["dataModel"]["fields"]["q"], "rust");
}

#[test]
fn c9_fields_sharing_a_name_get_separate_slots() {
    let message = emit_surface(
        &model(vec![
            Block::Field {
                kind: FieldKind::Text,
                name: Some("q".into()),
                label: None,
                value: None,
            },
            Block::Field {
                kind: FieldKind::Text,
                name: Some("q".into()),
                label: None,
                value: None,
            },
        ]),
        "s1",
    );

    let fields = &surface_of(&message)["dataModel"]["fields"];
    assert!(fields.get("q").is_some());
    assert!(
        fields.get("q_2").is_some(),
        "second q needs its own slot: {fields}"
    );
}

#[test]
fn c9_component_ids_match_the_a2ui_identifier_pattern() {
    // A2UI's ComponentId is XID-based: no hyphens, no leading digit.
    let message = emit_surface(
        &model(vec![
            Block::Text {
                text: "x".into(),
                role: TextRole::Body,
            },
            Block::Text {
                text: "y".into(),
                role: TextRole::Body,
            },
        ]),
        "s1",
    );

    for component in components(&message) {
        let id = component["id"].as_str().expect("every component has an id");
        assert_ne!(id, "");
        assert!(
            !id.starts_with(|c: char| c.is_ascii_digit())
                && id.chars().all(|c| c.is_alphanumeric() || c == '_'),
            "bad component id: {id}"
        );
    }
}

#[test]
fn c9_repeated_blocks_become_a_list_of_item_columns() {
    let item = |n: &str| {
        vec![
            Block::Image {
                src: format!("/{n}.png"),
                alt: None,
                role: ImageRole::Thumbnail,
            },
            Block::Text {
                text: n.into(),
                role: TextRole::Body,
            },
        ]
    };
    let message = emit_surface(
        &model(vec![Block::List {
            shape: "div(img,p)".into(),
            items: vec![item("a"), item("b"), item("c")],
            flow: Flow::Vertical,
            carded: false,
        }]),
        "s1",
    );

    let list = components(&message)
        .iter()
        .find(|c| c["component"] == "List")
        .expect("a List component");
    let children = list["children"].as_array().unwrap();
    assert_eq!(children.len(), 3, "one child per item, not one per block");
    for child in children {
        let item = component_by_id(&message, child.as_str().unwrap());
        assert_eq!(
            item["component"], "Column",
            "each item keeps its own wrapper"
        );
    }
}

/// Every field kind, so the catalog's five input components are all exercised.
fn every_field_kind() -> Vec<Block> {
    [
        (FieldKind::Text, "q", "Query"),
        (FieldKind::Checkbox, "safe", "Safe"),
        (FieldKind::Choice, "sort", "Sort"),
        (FieldKind::Number, "n", "How many"),
        (FieldKind::Date, "when", "When"),
        (FieldKind::LongText, "body", "Body"),
    ]
    .into_iter()
    .map(|(kind, name, label)| Block::Field {
        kind,
        name: Some(name.into()),
        label: Some(label.into()),
        value: None,
    })
    .collect()
}

/// One block of every kind the catalog has a mapping for.
fn kitchen_sink() -> Vec<Block> {
    vec![
        Block::Heading {
            level: 1,
            text: "Title".into(),
        },
        Block::Text {
            text: "Body".into(),
            role: TextRole::Body,
        },
        Block::Image {
            src: "/a.png".into(),
            alt: Some("A".into()),
            role: ImageRole::Thumbnail,
        },
        Block::Link {
            href: "/next".into(),
            text: "Next".into(),
        },
        Block::Button {
            label: "Press".into(),
        },
        Block::Group {
            role: GroupRole::Navigation,
            children: vec![
                Block::Link {
                    href: "/1".into(),
                    text: "One".into(),
                },
                Block::Link {
                    href: "/2".into(),
                    text: "Two".into(),
                },
            ],
        },
        Block::Form {
            action: Some("/search".into()),
            method: "post".into(),
            children: every_field_kind(),
        },
        Block::List {
            shape: "div(img,p)".into(),
            items: (1..=3)
                .map(|n| {
                    vec![
                        Block::Image {
                            src: format!("/{n}.png"),
                            alt: None,
                            role: ImageRole::Thumbnail,
                        },
                        Block::Text {
                            text: n.to_string(),
                            role: TextRole::Body,
                        },
                    ]
                })
                .collect(),
            flow: Flow::Vertical,
            carded: false,
        },
    ]
}

#[test]
fn c10_emitted_surface_validates_against_the_basic_catalog() {
    let message = emit_surface(&model(kitchen_sink()), "s1");
    catalog::assert_surface_valid(&message);
}

#[test]
fn c10_every_block_variant_emits_a_catalog_component() {
    // Guards against the quiet failure mode: a block the emitter forgets, which would show up
    // as a hole in the page rather than an error.
    let every_variant = vec![
        Block::Heading {
            level: 2,
            text: "h".into(),
        },
        Block::Text {
            text: "t".into(),
            role: TextRole::Body,
        },
        Block::Image {
            src: "/i.png".into(),
            alt: None,
            role: ImageRole::Thumbnail,
        },
        Block::Link {
            href: "/l".into(),
            text: "l".into(),
        },
        Block::Button { label: "b".into() },
        Block::Field {
            kind: FieldKind::Other,
            name: None,
            label: None,
            value: None,
        },
        Block::Form {
            action: None,
            method: "get".into(),
            children: vec![Block::Text {
                text: "f".into(),
                role: TextRole::Body,
            }],
        },
        Block::Group {
            role: GroupRole::Section,
            children: vec![Block::Text {
                text: "g".into(),
                role: TextRole::Body,
            }],
        },
        Block::List {
            shape: "x".into(),
            items: vec![
                vec![Block::Text {
                    text: "1".into(),
                    role: TextRole::Body,
                }],
                vec![Block::Text {
                    text: "2".into(),
                    role: TextRole::Body,
                }],
                vec![Block::Text {
                    text: "3".into(),
                    role: TextRole::Body,
                }],
            ],
            flow: Flow::Vertical,
            carded: false,
        },
    ];
    let message = emit_surface(&model(every_variant), "s1");
    catalog::assert_surface_valid(&message);
    assert_eq!(catalog::unmapped_components(&message), BTreeSet::new());
}

/// A small but realistic document: nav, heading, form and a repeated run.
fn sample_document() -> RawNode {
    RawNode::new("body").with_children(vec![
        RawNode::new("nav").with_children(vec![
            RawNode::new("a").with_attr("href", "/").with_text("Home"),
            RawNode::new("a")
                .with_attr("href", "/about")
                .with_text("About"),
        ]),
        RawNode::new("main").with_children(vec![
            RawNode::new("h1").with_text("Shop"),
            RawNode::new("form")
                .with_attr("action", "/search")
                .with_children(vec![
                    RawNode::new("input")
                        .with_attr("name", "q")
                        .with_attr("type", "search"),
                    RawNode::new("button").with_text("Go"),
                ]),
            RawNode::new("div").with_children(vec![
                card("One", "/1"),
                card("Two", "/2"),
                card("Three", "/3"),
            ]),
        ]),
    ])
}

#[test]
fn c10_a_classified_document_validates_end_to_end() {
    // The realistic path: raw tree -> classify -> emit -> validate.
    let model = classify("https://example.com/", "Shop", &sample_document());
    let message = emit_surface(&model, "s1");

    catalog::assert_surface_valid(&message);
    assert_eq!(catalog::unmapped_components(&message), BTreeSet::new());
}

fn card(title: &str, href: &str) -> RawNode {
    RawNode::new("article").with_children(vec![
        RawNode::new("img").with_attr("src", &format!("{href}.jpg")),
        RawNode::new("h3").with_text(title),
        RawNode::new("a").with_attr("href", href).with_text(title),
    ])
}

// --- Roles become catalog structures --------------------------------------------------
//
// The catalog's layout and sizing properties are the whole reason a scraped page can read as
// the kind of page it is. These pin that the emitter actually spends them.

fn emit(blocks: Vec<Block>) -> Value {
    emit_surface(&model(blocks), "s1")
}

fn only(message: &Value, component: &str) -> Value {
    components(message)
        .iter()
        .find(|c| c["component"] == component)
        .unwrap_or_else(|| {
            panic!(
                "no {component} in {}",
                serde_json::to_string(message).unwrap()
            )
        })
        .clone()
}

#[test]
fn image_role_becomes_the_catalog_size_variant() {
    // `variant` is the only size control the catalog offers. Leaving it unset is why a site
    // logo used to arrive at whatever intrinsic size it happened to have.
    for (role, expected) in [
        (ImageRole::Icon, "icon"),
        (ImageRole::Avatar, "avatar"),
        (ImageRole::Thumbnail, "smallFeature"),
        (ImageRole::Feature, "mediumFeature"),
        (ImageRole::Hero, "header"),
    ] {
        let message = emit(vec![Block::Image {
            src: "/i.jpg".into(),
            alt: None,
            role,
        }]);
        assert_eq!(only(&message, "Image")["variant"], expected, "for {role:?}");
    }
}

#[test]
fn images_are_contained_rather_than_stretched() {
    // The catalog defaults to `fill`, which distorts anything whose aspect ratio does not
    // match its box — and a scraped image has no say in its box.
    let message = emit(vec![Block::Image {
        src: "/i.jpg".into(),
        alt: None,
        role: ImageRole::Feature,
    }]);
    assert_eq!(only(&message, "Image")["fit"], "contain");
}

#[test]
fn caption_text_is_marked_as_such() {
    let message = emit(vec![
        Block::Text {
            text: "body".into(),
            role: TextRole::Body,
        },
        Block::Text {
            text: "meta".into(),
            role: TextRole::Caption,
        },
    ]);
    let texts: Vec<_> = components(&message)
        .iter()
        .filter(|c| c["component"] == "Text")
        .collect();
    assert!(texts[0].get("variant").is_none(), "body is the default");
    assert_eq!(texts[1]["variant"], "caption");
}

fn run(carded: bool, flow: Flow) -> Vec<Block> {
    vec![Block::List {
        shape: "div(img,p)".into(),
        flow,
        carded,
        items: (1..=3)
            .map(|n| {
                vec![
                    Block::Image {
                        src: format!("/{n}.jpg"),
                        alt: None,
                        role: ImageRole::Thumbnail,
                    },
                    Block::Text {
                        text: n.to_string(),
                        role: TextRole::Body,
                    },
                ]
            })
            .collect(),
    }]
}

#[test]
fn a_carded_run_wraps_each_item_in_a_card() {
    let message = emit(run(true, Flow::Vertical));
    let list = only(&message, "List");
    let children = list["children"].as_array().unwrap();
    assert_eq!(children.len(), 3);

    for child in children {
        let item = component_by_id(&message, child.as_str().unwrap());
        assert_eq!(item["component"], "Card", "each item gets its own surface");
        // Card takes exactly one child, so the item's blocks must be grouped first.
        assert!(item["child"].is_string());
    }
    catalog::assert_surface_valid(&message);
}

#[test]
fn an_uncarded_run_has_no_cards() {
    let message = emit(run(false, Flow::Vertical));
    assert!(
        !components(&message)
            .iter()
            .any(|c| c["component"] == "Card"),
        "items that drew no box should not gain one"
    );
}

#[test]
fn a_horizontal_run_lays_out_horizontally() {
    let message = emit(run(true, Flow::Horizontal));
    let list = only(&message, "List");
    assert_eq!(list["direction"], "horizontal");
    assert_eq!(
        list["align"], "start",
        "uneven cards should share a top edge"
    );
}

#[test]
fn a_vertical_run_leaves_direction_at_the_default() {
    let message = emit(run(true, Flow::Vertical));
    assert!(only(&message, "List").get("direction").is_none());
}

#[test]
fn rules_separate_major_sections_but_do_not_litter() {
    let section = |text: &str| Block::Group {
        role: GroupRole::Section,
        children: vec![
            Block::Text {
                text: text.into(),
                role: TextRole::Body,
            },
            Block::Text {
                text: "more".into(),
                role: TextRole::Body,
            },
        ],
    };
    let message = emit(vec![
        Block::Text {
            text: "intro".into(),
            role: TextRole::Body,
        },
        section("one"),
        section("two"),
        section("three"),
    ]);

    let dividers = components(&message)
        .iter()
        .filter(|c| c["component"] == "Divider")
        .count();
    assert_eq!(
        dividers, 2,
        "between the three sections, not after every block"
    );
    catalog::assert_surface_valid(&message);
}

#[test]
fn navigation_is_a_row_that_starts_at_the_left() {
    let message = emit(vec![Block::Group {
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
        ],
    }]);
    let row = only(&message, "Row");
    assert_eq!(
        row["justify"], "start",
        "a nav is a line of options, not equal thirds"
    );
    assert_eq!(row["align"], "center");
}
