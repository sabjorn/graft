//! Export/import tests: G21 (what export contains) and G22 (what import accepts).

// Host-only, like the rest of the suite.
#![cfg(not(target_arch = "wasm32"))]

mod catalog;

use graft_core::emit::emit_surface;
use graft_core::surface::{SurfaceError, check};
use graft_core::{Block, GroupRole, PageModel, TextRole};
use serde_json::{Value, json};

fn sample() -> Value {
    emit_surface(
        &PageModel {
            url: "https://example.com/".into(),
            title: "Example".into(),
            blocks: vec![
                Block::Heading {
                    level: 1,
                    text: "Title".into(),
                },
                Block::Group {
                    role: GroupRole::Main,
                    children: vec![Block::Text {
                        text: "Body".into(),
                        role: TextRole::Body,
                    }],
                },
            ],
            notes: Vec::new(),
        },
        "s1",
    )
}

#[test]
fn g21_an_export_is_only_a2ui_with_no_graft_envelope() {
    // What gets exported is the surface itself, byte for byte. The point of the AC is that
    // there is no wrapper — no graft version, no saved-at, no URL pattern — so the file is
    // something any A2UI renderer can consume.
    let exported = sample();

    let top: Vec<&String> = exported.as_object().expect("an object").keys().collect();
    assert_eq!(top, vec!["version", "createSurface"]);

    let created = exported["createSurface"].as_object().expect("an object");
    let keys: Vec<&str> = created.keys().map(String::as_str).collect();
    for key in &keys {
        assert!(
            matches!(*key, "surfaceId" | "catalogId" | "components" | "dataModel"),
            "unexpected key in the export: {key}"
        );
    }
    // `surfaceId` is a required A2UI field whose value is arbitrary, so Graft naming its
    // surface is not an envelope — but nothing else may be ours.
    assert_eq!(exported["version"], "1.0");
    assert!(
        exported["createSurface"]["catalogId"]
            .as_str()
            .unwrap()
            .starts_with("https://a2ui.org/")
    );
}

#[test]
fn g21_a_real_exported_file_has_no_envelope_either() {
    // The fixtures are what `graft_export_design` actually writes, so this is the assertion
    // that would catch a wrapper creeping in on the way out.
    for (name, raw) in [
        ("bandcamp", include_str!("fixtures/bandcamp.surface.json")),
        ("reddit", include_str!("fixtures/reddit.surface.json")),
        (
            "soundcloud",
            include_str!("fixtures/soundcloud.surface.json"),
        ),
    ] {
        let exported: Value = serde_json::from_str(raw).expect("fixture parses");
        let top: Vec<&str> = exported
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            top,
            vec!["version", "createSurface"],
            "{name} has extra top-level keys"
        );

        for key in exported["createSurface"]
            .as_object()
            .expect("an object")
            .keys()
        {
            assert!(
                matches!(
                    key.as_str(),
                    "surfaceId" | "catalogId" | "components" | "dataModel"
                ),
                "{name} export carries a non-A2UI key: {key}"
            );
        }
    }
}

#[test]
fn g21_an_export_is_a_valid_surface() {
    let exported = sample();
    check(&exported).expect("an export should be importable");
    catalog::assert_surface_valid(&exported);
}

#[test]
fn g22_an_exported_file_round_trips_through_text() {
    // Export writes a file and import reads one, so the trip through a string is the thing
    // that actually has to work.
    let exported = sample();
    let text = serde_json::to_string_pretty(&exported).expect("serialise");

    let imported: Value = serde_json::from_str(&text).expect("parse");
    check(&imported).expect("check");
    assert_eq!(imported, exported, "a round trip changes nothing");
}

#[test]
fn g22_import_rejects_json_that_is_not_a_surface() {
    assert_eq!(
        check(&json!({"hello": "world"})),
        Err(SurfaceError::NotACreateSurface)
    );
    assert_eq!(
        check(&json!([1, 2, 3])),
        Err(SurfaceError::NotACreateSurface)
    );
}

#[test]
fn g22_import_rejects_a_surface_with_no_components() {
    let empty =
        json!({ "version": "1.0", "createSurface": { "surfaceId": "s", "components": [] } });
    assert_eq!(check(&empty), Err(SurfaceError::NoComponents));
}

#[test]
fn g22_import_rejects_a_surface_with_no_root() {
    let rootless = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "s",
            "components": [{ "id": "c1", "component": "Text", "text": "hi" }],
        },
    });
    assert_eq!(check(&rootless), Err(SurfaceError::NoRoot));
}

#[test]
fn g22_import_rejects_a_dangling_child_reference() {
    // This is the one that matters: it is valid JSON, it has a root, and it renders a hole.
    let dangling = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "s",
            "components": [{ "id": "root", "component": "Column", "children": ["missing"] }],
        },
    });
    assert_eq!(
        check(&dangling),
        Err(SurfaceError::DanglingChild {
            parent: "root".into(),
            child: "missing".into(),
        })
    );
}

#[test]
fn g22_import_rejects_duplicate_ids() {
    let duplicated = json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "s",
            "components": [
                { "id": "root", "component": "Column", "children": ["c1"] },
                { "id": "c1", "component": "Text", "text": "a" },
                { "id": "c1", "component": "Text", "text": "b" },
            ],
        },
    });
    assert!(matches!(check(&duplicated), Err(SurfaceError::BadId(_))));
}

#[test]
fn g22_a_real_captured_surface_imports() {
    // The files a user would actually export, captured from the live sites.
    for (name, raw) in [
        ("bandcamp", include_str!("fixtures/bandcamp.surface.json")),
        ("reddit", include_str!("fixtures/reddit.surface.json")),
        (
            "soundcloud",
            include_str!("fixtures/soundcloud.surface.json"),
        ),
    ] {
        let surface: Value = serde_json::from_str(raw).expect("fixture parses");
        check(&surface).unwrap_or_else(|e| panic!("{name} should import: {e}"));
    }
}
