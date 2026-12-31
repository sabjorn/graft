//! Classifier tests: B4 (what gets captured), B5 (closed shadow roots) and B7 (repeats).

// Host-only: the schema validator and the A2UI runtime are native dev-dependencies, and this
// whole suite exists so these checks need no browser.
#![cfg(not(target_arch = "wasm32"))]

use graft_core::classify::classify;
use graft_core::{
    Block, FieldKind, Flow, GroupRole, ImageRole, Layout, Note, RawNode, Shadow, TextRole,
};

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
                text: "Some prose.".into(),
                role: TextRole::Body
            },
            Block::Image {
                src: "/a.png".into(),
                alt: Some("A".into()),
                role: ImageRole::Thumbnail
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
            text: "visible".into(),
            role: TextRole::Body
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
                text: "sibling survives".into(),
                role: TextRole::Body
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

    let Some(Block::List {
        shape,
        items,
        flow: Flow::Vertical,
        carded: false,
    }) = model.blocks.first()
    else {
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
                alt: None,
                role: ImageRole::Thumbnail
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

// --- Role classification from rendered geometry ---------------------------------------
//
// Markup cannot distinguish a logo from a hero banner, or a row of cards from a stack of
// paragraphs: on a real site both are `<div><img></div>`. These cover the geometry that can.

fn laid_out(width: f32, height: f32, top: f32) -> Layout {
    Layout {
        width,
        height,
        top,
        ..Layout::default()
    }
}

fn img(src: &str) -> RawNode {
    RawNode::new("img").with_attr("src", src)
}

fn role_for(image: RawNode) -> ImageRole {
    let model = classify_body(&RawNode::new("body").with_children(vec![image]));
    match model.blocks.first() {
        Some(Block::Image { role, .. }) => *role,
        other => panic!("expected an image, got {other:?}"),
    }
}

#[test]
fn a_glyph_sized_image_is_an_icon() {
    assert_eq!(
        role_for(img("/i.svg").with_layout(laid_out(16.0, 16.0, 20.0))),
        ImageRole::Icon
    );
}

#[test]
fn a_small_image_that_looks_like_a_person_is_an_avatar() {
    let avatar = img("/u.jpg")
        .with_attr("class", "user-avatar")
        .with_layout(laid_out(32.0, 32.0, 60.0));
    assert_eq!(role_for(avatar), ImageRole::Avatar);
}

#[test]
fn a_wide_image_near_the_top_is_a_hero() {
    assert_eq!(
        role_for(img("/banner.jpg").with_layout(laid_out(1200.0, 400.0, 0.0))),
        ImageRole::Hero
    );
}

#[test]
fn the_same_wide_image_far_down_the_page_is_not_a_hero() {
    // Position is what separates a banner from a big image in the middle of an article.
    assert_eq!(
        role_for(img("/wide.jpg").with_layout(laid_out(1200.0, 400.0, 3000.0))),
        ImageRole::Feature
    );
}

#[test]
fn a_grid_sized_image_is_a_thumbnail() {
    assert_eq!(
        role_for(img("/t.jpg").with_layout(laid_out(180.0, 180.0, 900.0))),
        ImageRole::Thumbnail
    );
}

#[test]
fn an_image_with_no_geometry_falls_back_to_thumbnail() {
    // Handwritten trees carry no layout. A thumbnail is the least wrong default: it neither
    // vanishes like an icon nor dominates like a hero.
    assert_eq!(role_for(img("/x.jpg")), ImageRole::Thumbnail);
}

#[test]
fn small_text_is_a_caption() {
    let model = classify_body(&RawNode::new("body").with_children(vec![
        RawNode::new("p").with_text("body copy").with_layout(Layout {
            font_size: 16.0,
            ..laid_out(600.0, 20.0, 100.0)
        }),
        RawNode::new("p").with_text("3 hours ago").with_layout(Layout {
            font_size: 11.0,
            ..laid_out(80.0, 14.0, 130.0)
        }),
    ]));

    assert_eq!(
        model.blocks,
        vec![
            Block::Text {
                text: "body copy".into(),
                role: TextRole::Body
            },
            Block::Text {
                text: "3 hours ago".into(),
                role: TextRole::Caption
            },
        ]
    );
}

#[test]
fn a_figcaption_is_a_caption_even_without_geometry() {
    let model = classify_body(
        &RawNode::new("body").with_children(vec![RawNode::new("figcaption").with_text("Fig 1.")]),
    );
    assert_eq!(
        model.blocks,
        vec![Block::Text {
            text: "Fig 1.".into(),
            role: TextRole::Caption
        }]
    );
}

/// Three cards that rendered side by side, each drawing its own box.
fn card_run(carded: bool) -> RawNode {
    let card = |n: usize, left_to_right: f32| {
        RawNode::new("div")
            .with_children(vec![
                img(&format!("/{n}.jpg")).with_layout(laid_out(160.0, 160.0, 500.0)),
                RawNode::new("p").with_text(&format!("Item {n}")),
            ])
            .with_layout(Layout {
                has_surface: carded,
                ..laid_out(180.0, 220.0, left_to_right)
            })
    };
    // Same `top` for all three: that is what "side by side" means.
    RawNode::new("div").with_children(vec![card(1, 500.0), card(2, 500.0), card(3, 500.0)])
}

#[test]
fn a_horizontal_run_is_marked_horizontal() {
    let model = classify_body(&RawNode::new("body").with_children(vec![card_run(false)]));
    let Some(Block::List { flow, carded, .. }) = model.blocks.first() else {
        panic!("expected a list, got {:?}", model.blocks);
    };
    assert_eq!(
        *flow,
        Flow::Horizontal,
        "items sharing a row are not a vertical stack"
    );
    assert!(!carded, "these items drew no box of their own");
}

#[test]
fn items_that_draw_their_own_box_are_carded() {
    let model = classify_body(&RawNode::new("body").with_children(vec![card_run(true)]));
    let Some(Block::List { carded, .. }) = model.blocks.first() else {
        panic!("expected a list");
    };
    assert!(carded, "a bordered, backgrounded item is a card");
}

#[test]
fn a_vertical_run_stays_vertical() {
    let row = |top: f32| {
        RawNode::new("div")
            .with_children(vec![RawNode::new("p").with_text("line")])
            .with_layout(laid_out(600.0, 40.0, top))
    };
    let model = classify_body(&RawNode::new("body").with_children(vec![
        RawNode::new("div").with_children(vec![row(100.0), row(150.0), row(200.0)]),
    ]));
    let Some(Block::List { flow, .. }) = model.blocks.first() else {
        panic!("expected a list, got {:?}", model.blocks);
    };
    assert_eq!(*flow, Flow::Vertical, "stacked items are not a row");
}

#[test]
fn children_laid_out_side_by_side_become_an_inline_group() {
    // A table row is the case that makes this matter: flatten it and a tracklist becomes one
    // column of numbers, then titles, then durations.
    let row = RawNode::new("tr")
        .with_children(vec![
            RawNode::new("td").with_text("1."),
            RawNode::new("td").with_text("Same Reason"),
            RawNode::new("td").with_text("05:59"),
        ])
        .with_layout(Layout {
            children_inline: true,
            ..laid_out(600.0, 30.0, 400.0)
        });

    let model = classify_body(&RawNode::new("body").with_children(vec![row]));
    let Some(Block::Group { role, children }) = model.blocks.first() else {
        panic!("expected a group, got {:?}", model.blocks);
    };
    assert_eq!(*role, GroupRole::Inline);
    assert_eq!(children.len(), 3);
}

#[test]
fn a_stacked_wrapper_still_dissolves() {
    // Only the arrangement justifies keeping a meaningless wrapper; without it, the
    // div-in-div of a real site would come back as nesting.
    let model = classify_body(&RawNode::new("body").with_children(vec![RawNode::new("div")
            .with_children(vec![
                RawNode::new("p").with_text("one"),
                RawNode::new("p").with_text("two"),
            ])
            .with_layout(laid_out(600.0, 80.0, 100.0))]));
    assert!(
        !matches!(model.blocks.first(), Some(Block::Group { .. })),
        "a stacked wrapper carries no meaning: {:?}",
        model.blocks
    );
}

#[test]
fn a_single_child_never_needs_an_inline_group() {
    let model = classify_body(&RawNode::new("body").with_children(vec![RawNode::new("div")
            .with_children(vec![RawNode::new("p").with_text("alone")])
            .with_layout(Layout {
                children_inline: true,
                ..laid_out(600.0, 30.0, 100.0)
            })]));
    assert_eq!(
        model.blocks,
        vec![Block::Text {
            text: "alone".into(),
            role: TextRole::Body
        }]
    );
}
