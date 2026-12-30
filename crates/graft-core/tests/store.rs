//! Persistence tests: F18 (pattern keying with origin fallback and specificity ordering) and
//! F20 (records carry a version, and the migration is exercised).

// Host-only, like the rest of the suite: storage decisions are pure and need no browser.
#![cfg(not(target_arch = "wasm32"))]

use graft_core::store::{
    CURRENT_VERSION, Design, DesignV1, MigrationError, StoredRecord, UrlPattern, best_match,
    migrate,
};
use serde_json::json;

fn surface(marker: &str) -> serde_json::Value {
    json!({ "version": "1.0", "createSurface": { "surfaceId": marker, "components": [] } })
}

fn design(pattern: &str, saved_at: &str) -> Design {
    Design::new(UrlPattern::new(pattern), surface(pattern), saved_at)
}

#[test]
fn f18_origin_fallback_is_derived_from_the_url() {
    assert_eq!(
        UrlPattern::origin_of("https://bandcamp.com/album/thing?x=1").as_str(),
        "https://bandcamp.com/*"
    );
    assert_eq!(
        UrlPattern::origin_of("https://sub.example.com:8443/a/b").as_str(),
        "https://sub.example.com:8443/*"
    );
}

#[test]
fn f18_an_unparseable_url_falls_back_to_an_exact_match() {
    // Guessing at an origin here would apply a design far more widely than the user asked.
    assert_eq!(UrlPattern::origin_of("not a url").as_str(), "not a url");
}

#[test]
fn f18_patterns_match_by_glob() {
    let pattern = UrlPattern::new("https://bandcamp.com/album/*");
    assert!(pattern.matches("https://bandcamp.com/album/thing"));
    assert!(pattern.matches("https://bandcamp.com/album/"));
    assert!(!pattern.matches("https://bandcamp.com/track/thing"));
    assert!(!pattern.matches("https://example.com/album/thing"));
}

#[test]
fn f18_a_wildcard_in_the_middle_matches() {
    let pattern = UrlPattern::new("https://*.example.com/shop/*");
    assert!(pattern.matches("https://eu.example.com/shop/socks"));
    assert!(!pattern.matches("https://eu.example.com/blog/socks"));
}

#[test]
fn f18_an_exact_pattern_matches_only_itself() {
    let pattern = UrlPattern::new("https://example.com/a");
    assert!(pattern.matches("https://example.com/a"));
    assert!(!pattern.matches("https://example.com/ab"));
}

#[test]
fn f18_the_most_specific_matching_pattern_wins() {
    let designs = vec![
        design("https://bandcamp.com/*", "2026-01-01"),
        design("https://bandcamp.com/album/*", "2026-01-01"),
        design("*", "2026-01-01"),
    ];

    let chosen = best_match(&designs, "https://bandcamp.com/album/thing").expect("a match");
    assert_eq!(chosen.pattern.as_str(), "https://bandcamp.com/album/*");

    // And on a page the narrower pattern does not cover, the origin one still applies — which
    // is what makes it a fallback rather than a competitor.
    let chosen = best_match(&designs, "https://bandcamp.com/track/thing").expect("a match");
    assert_eq!(chosen.pattern.as_str(), "https://bandcamp.com/*");
}

#[test]
fn f18_equally_specific_patterns_are_broken_by_recency() {
    let designs = vec![
        design("https://example.com/a/*", "2026-01-01"),
        design("https://example.com/b/*", "2026-06-01"),
        design("https://example.com/*/x", "2026-09-01"),
    ];
    let chosen = best_match(&designs, "https://example.com/b/x").expect("a match");
    assert_eq!(
        chosen.updated_at, "2026-09-01",
        "the newest of the tied patterns"
    );
}

#[test]
fn f18_no_matching_pattern_is_none_not_a_wrong_design() {
    let designs = vec![design("https://bandcamp.com/*", "2026-01-01")];
    assert!(best_match(&designs, "https://soundcloud.com/discover").is_none());
}

#[test]
fn f20_records_carry_a_version() {
    let design = design("https://example.com/*", "2026-01-01");
    assert_eq!(design.version, CURRENT_VERSION);

    let json = serde_json::to_value(&design).expect("should serialise");
    assert_eq!(json["version"], CURRENT_VERSION);
}

#[test]
fn f20_a_v1_record_migrates_to_the_current_version() {
    let v1 = DesignV1 {
        version: 1,
        url: "https://bandcamp.com/album/thing".into(),
        surface: surface("old"),
    };

    let migrated = migrate(StoredRecord::V1(v1.clone())).expect("v1 should migrate");

    assert_eq!(migrated.version, CURRENT_VERSION);
    // The exact URL becomes an exact pattern: widening it to the origin would silently
    // restyle pages the user never chose.
    assert_eq!(
        migrated.pattern.as_str(),
        "https://bandcamp.com/album/thing"
    );
    assert!(migrated.pattern.matches("https://bandcamp.com/album/thing"));
    assert!(!migrated.pattern.matches("https://bandcamp.com/album/other"));
    assert_eq!(
        migrated.surface, v1.surface,
        "the design itself is untouched"
    );
    // v1 had no timestamp, and inventing one would make old records sort as the newest.
    assert_eq!(migrated.updated_at, "");
}

#[test]
fn f20_a_v1_record_is_recognised_from_its_shape_on_the_wire() {
    // v1 predates `pattern`, so the stored JSON is what has to be identified, not a tag we
    // can assume is there.
    let raw = json!({
        "version": 1,
        "url": "https://example.com/a",
        "surface": surface("old"),
    });

    let record: StoredRecord = serde_json::from_value(raw).expect("should parse as a record");
    let migrated = migrate(record).expect("should migrate");
    assert_eq!(migrated.version, CURRENT_VERSION);
    assert_eq!(migrated.pattern.as_str(), "https://example.com/a");
}

#[test]
fn f20_a_current_record_round_trips_unchanged() {
    let original = design("https://example.com/*", "2026-02-02");
    let raw = serde_json::to_value(&original).expect("serialise");

    let record: StoredRecord = serde_json::from_value(raw).expect("parse");
    assert_eq!(migrate(record).expect("migrate"), original);
}

#[test]
fn f20_a_record_from_the_future_is_refused_not_guessed_at() {
    let mut future = design("https://example.com/*", "2026-02-02");
    future.version = CURRENT_VERSION + 7;

    let raw = serde_json::to_value(&future).expect("serialise");
    let record: StoredRecord = serde_json::from_value(raw).expect("parse");

    assert_eq!(
        migrate(record),
        Err(MigrationError::FromTheFuture(CURRENT_VERSION + 7)),
        "guessing at a newer shape would corrupt a saved design"
    );
}
