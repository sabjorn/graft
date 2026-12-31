//! C11: the surfaces Graft actually produces for the three target sites validate against the
//! Basic Catalog, with no unmapped components.
//!
//! The fixtures are real captures — `scripts/capture-fixtures.py` drives the loaded extension
//! on each live site and writes what `graft_read_surface` returns. Checking them in turns
//! "it rendered when I looked at it" into something that fails when the emitter regresses,
//! without needing a browser in the test run.
//!
//! Re-capture with `python3 scripts/capture-fixtures.py` after any emitter change.

// Host-only: the schema validator and the A2UI runtime are native dev-dependencies, and this
// whole suite exists so these checks need no browser.
#![cfg(not(target_arch = "wasm32"))]

mod catalog;

use serde_json::Value;

fn fixture(name: &str, raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|e| panic!("fixture {name} should parse: {e}"))
}

fn check(name: &str, raw: &str) {
    let surface = fixture(name, raw);
    let components = surface["createSurface"]["components"]
        .as_array()
        .expect("a captured surface has components");

    // A capture that degenerated to a stub would validate trivially and prove nothing.
    assert!(
        components.len() > 50,
        "{name}: only {} components — the capture looks like a challenge page, not the site",
        components.len()
    );

    let unmapped = catalog::unmapped_components(&surface);
    assert!(
        unmapped.is_empty(),
        "{name}: components outside the Basic Catalog: {unmapped:?}"
    );

    catalog::assert_surface_valid(&surface);
}

#[test]
fn c11_bandcamp_surface_has_no_unmapped_components() {
    check("bandcamp", include_str!("fixtures/bandcamp.surface.json"));
}

#[test]
fn c11_reddit_surface_has_no_unmapped_components() {
    check("reddit", include_str!("fixtures/reddit.surface.json"));
}

#[test]
fn c11_soundcloud_surface_has_no_unmapped_components() {
    check(
        "soundcloud",
        include_str!("fixtures/soundcloud.surface.json"),
    );
}
