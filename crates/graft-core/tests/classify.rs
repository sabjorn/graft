//! Classifier tests: B4 (what gets captured), B5 (closed shadow roots) and B7 (repeats).

// Host-only: the schema validator and the A2UI runtime are native dev-dependencies, and this
// whole suite exists so these checks need no browser.
#![cfg(not(target_arch = "wasm32"))]

use graft_core::classify::classify;
use graft_core::{Block, FieldKind, GroupRole, Note, RawNode, Shadow};

fn node(tag: &str) -> RawNode {
    RawNode::new(tag)
}

fn classify_body(body: &RawNode) -> graft_core::PageModel {
    classify("https://example.com/", "Example", body)
}

/// A card: image + heading + link. Three of them should become one list.
fn card(title: &str, href: &str) -> RawNode {
    node("div").with_children(vec![
        node("img").with_attr("src", &format!("{href}.jpg")),
        node("h3").with_text(title),
        node("a").with_attr("href", href).with_text(title),
    ])
}

#[test]
fn b4_captures_headings_text_images_and_links() {
    let model = classify_body(&node("body").with_children(vec![
        node("h1").with_text("Hello"),
        node("p").with_text("Some prose."),
        node("img").with_attr("src", "/a.png").with_attr("alt", "A"),
        node("a").with_attr("href", "/next").with_text("Next"),
    ]));

    assert_eq!(
        model.blocks,
        vec![
            Block::Heading {
                level: 1,
                text: "Hello".into()
            },
            Block::Text {
                text: "Some prose.".into()
            },
            Block::Image {
                src: "/a.png".into(),
                alt: Some("A".into())
            },
            Block::Link {
                href: "/next".into(),
                text: "Next".into()
            },
        ]
    );
    assert_eq!(model.url, "https://example.com/");
    assert_eq!(model.title, "Example");
}

#[test]
fn b4_captures_forms_with_action_and_method() {
    let model = classify_body(&node("body").with_children(vec![
        node("form")
            .with_attr("action", "/search")
            .with_attr("method", "POST")
            .with_children(vec![
                node("input")
                    .with_attr("type", "search")
                    .with_attr("name", "q")
                    .with_attr("placeholder", "Search"),
                node("button").with_text("Go"),
            ]),
    ]));

    let Some(Block::Form {
        action,
        method,
        children,
    }) = model.blocks.first()
    else {
        panic!("expected a form, got {:?}", model.blocks);
    };
    assert_eq!(action.as_deref(), Some("/search"));
    // Normalised, because `method="POST"` and `method="post"` are the same thing.
    assert_eq!(method, "post");
    assert_eq!(
        children,
        &vec![
            Block::Field {
                kind: FieldKind::Text,
                name: Some("q".into()),
                label: Some("Search".into()),
                value: None,
            },
            Block::Button { label: "Go".into() },
        ]
    );
}

#[test]
fn b4_form_method_defaults_to_get() {
    let model = classify_body(&node("body").with_children(vec![
        node("form").with_children(vec![node("input").with_attr("name", "q")]),
    ]));
    let Some(Block::Form { method, action, .. }) = model.blocks.first() else {
        panic!("expected a form");
    };
    assert_eq!(method, "get");
    assert_eq!(action.as_deref(), None);
}

#[test]
fn b4_preserves_nesting_through_semantic_groups() {
    let model = classify_body(&node("body").with_children(vec![
        node("nav").with_children(vec![node("a").with_attr("href", "/").with_text("Home")]),
        node("main").with_children(vec![node("h1").with_text("Title")]),
    ]));

    assert_eq!(
        model.blocks,
        vec![
            Block::Group {
                role: GroupRole::Navigation,
                children: vec![Block::Link {
                    href: "/".into(),
                    text: "Home".into()
                }],
            },
            Block::Group {
                role: GroupRole::Main,
                children: vec![Block::Heading {
                    level: 1,
                    text: "Title".into()
                }],
            },
        ]
    );
}

#[test]
fn b4_dissolves_meaningless_wrapper_divs() {
    // The div-in-div-in-div of a real site must not become nesting in the model.
    let model = classify_body(
        &node("body").with_children(vec![node("div").with_children(vec![
            node("div").with_children(vec![
                node("div").with_children(vec![node("h1").with_text("Deep")]),
            ]),
        ])]),
    );

    assert_eq!(
        model.blocks,
        vec![Block::Heading {
            level: 1,
            text: "Deep".into()
        }]
    );
}

#[test]
fn b4_skips_scripts_styles_and_hidden_elements() {
    let model = classify_body(&node("body").with_children(vec![
        node("script").with_text("alert(1)"),
        node("style").with_text("body{}"),
        node("p").with_text("visible"),
        node("p").with_text("gone").with_attr("hidden", ""),
        node("p").with_text("also gone").with_attr("aria-hidden", "true"),
        node("input").with_attr("type", "hidden").with_attr("name", "csrf"),
    ]));

    assert_eq!(
        model.blocks,
        vec![Block::Text {
            text: "visible".into()
        }]
    );
}

#[test]
fn b5_open_shadow_content_is_extracted() {
    // graft-dom splices an open root's children in, so the classifier just sees them.
    let model = classify_body(&node("body").with_children(vec![
        node("shreddit-post")
            .with_shadow(Shadow::Open)
            .with_children(vec![node("h2").with_text("In the shadows")]),
    ]));

    assert_eq!(
        model.blocks,
        vec![Block::Heading {
            level: 2,
            text: "In the shadows".into()
        }]
    );
    assert_eq!(model.notes, Vec::new());
}

#[test]
fn b5_closed_shadow_root_is_reported_not_silently_skipped() {
    let model = classify_body(
        &node("body").with_children(vec![node("main").with_children(vec![
            node("shreddit-player").with_shadow(Shadow::Closed),
            node("p").with_text("sibling survives"),
        ])]),
    );

    assert_eq!(
        model.notes,
        vec![Note::ClosedShadowRoot {
            tag: "shreddit-player".into(),
            path: "main".into(),
        }]
    );
    // The rest of the page is unaffected.
    assert_eq!(
        model.blocks,
        vec![Block::Group {
            role: GroupRole::Main,
            children: vec![Block::Text {
                text: "sibling survives".into()
            }],
        }]
    );
}

#[test]
fn b7_repeated_siblings_become_one_list() {
    let model = classify_body(
        &node("body").with_children(vec![node("div").with_children(vec![
            card("One", "/1"),
            card("Two", "/2"),
            card("Three", "/3"),
            card("Four", "/4"),
        ])]),
    );

    let Some(Block::List { shape, items }) = model.blocks.first() else {
        panic!("expected a list, got {:?}", model.blocks);
    };
    assert_eq!(items.len(), 4, "one entry per card, not a flattened soup");
    // The shape is the raw-tree signature of the repeating unit, so it stays legible even
    // though the card's wrapper <div> is dissolved inside each item.
    assert_eq!(shape, "div(img,h3,a)");
    assert_eq!(
        model.blocks.len(),
        1,
        "the whole run collapses to one block"
    );
    assert_eq!(
        items[0],
        vec![
            Block::Image {
                src: "/1.jpg".into(),
                alt: None
            },
            Block::Heading {
                level: 3,
                text: "One".into()
            },
            Block::Link {
                href: "/1".into(),
                text: "One".into()
            },
        ],
        "each item keeps its own blocks"
    );
}

#[test]
fn b7_does_not_collapse_runs_below_the_threshold() {
    // Two similar things are a coincidence, not a feed.
    let model = classify_body(&node("body").with_children(vec![
        node("div").with_children(vec![card("One", "/1"), card("Two", "/2")]),
    ]));

    assert!(
        !model.blocks.iter().any(|b| matches!(b, Block::List { .. })),
        "two items should stay as they are: {:?}",
        model.blocks
    );
}

#[test]
fn b7_does_not_collapse_differently_shaped_siblings() {
    let model = classify_body(&node("body").with_children(vec![
        node("h1").with_text("Title"),
        node("p").with_text("Intro"),
        node("img").with_attr("src", "/a.png"),
        node("a").with_attr("href", "/x").with_text("Link"),
    ]));

    assert!(
        !model.blocks.iter().any(|b| matches!(b, Block::List { .. })),
        "four different shapes are not a list: {:?}",
        model.blocks
    );
}

#[test]
fn b8_page_model_round_trips_through_json() {
    let model = classify_body(
        &node("body").with_children(vec![node("main").with_children(vec![
            node("h1").with_text("Title"),
            node("shreddit-player").with_shadow(Shadow::Closed),
        ])]),
    );

    let json = model.to_json().expect("page model should serialise");
    assert!(
        json.contains("\"closed_shadow_root\""),
        "notes must survive: {json}"
    );

    let parsed: graft_core::PageModel = serde_json::from_str(&json).expect("should parse back");
    assert_eq!(parsed, model);
}
