//! Validates emitted surfaces against the upstream A2UI Basic Catalog schemas (C10).
//!
//! The schemas in `vendor/a2ui/` are fetched verbatim from a2ui.org, not rewritten, so this
//! checks against the real specification rather than against our reading of it.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::LazyLock;

use serde_json::{Value, json};

const CATALOG: &str = include_str!("../../../../vendor/a2ui/v1_0/catalogs/basic/catalog.json");
const COMMON_TYPES: &str = include_str!("../../../../vendor/a2ui/v1_0/common_types.json");

static CATALOG_JSON: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(CATALOG).expect("vendored catalog should parse"));

/// The component names the Basic Catalog defines.
pub fn catalog_component_names() -> BTreeSet<String> {
    CATALOG_JSON["components"]
        .as_object()
        .expect("catalog has components")
        .keys()
        .cloned()
        .collect()
}

/// A validator for a single catalog component, with `common_types.json` resolvable.
///
/// The catalog refers to common types by relative URI (`common_types.json#/$defs/...`), so the
/// retriever has to serve that document under exactly that name for `$ref` resolution to work.
fn validator_for(component: &str) -> jsonschema::Validator {
    let schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
        "allOf": [
            { "$ref": "common_types.json#/$defs/ComponentCommon" },
            { "$ref": format!("#/components/{component}") },
        ],
        "components": CATALOG_JSON["components"],
        "$defs": CATALOG_JSON["$defs"],
    });

    jsonschema::options()
        .with_retriever(CommonTypes)
        .build(&schema)
        .unwrap_or_else(|e| panic!("could not build validator for {component}: {e}"))
}

struct CommonTypes;

impl jsonschema::Retrieve for CommonTypes {
    fn retrieve(
        &self,
        uri: &jsonschema::Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        if uri.as_str().ends_with("common_types.json") {
            return Ok(serde_json::from_str(COMMON_TYPES)?);
        }
        Err(format!("unexpected schema reference: {uri}").into())
    }
}

/// Component names in `message` that the Basic Catalog does not define (C11).
pub fn unmapped_components(message: &Value) -> BTreeSet<String> {
    let known = catalog_component_names();
    components(message)
        .iter()
        .filter_map(|c| c["component"].as_str())
        .filter(|name| !known.contains(*name))
        .map(ToOwned::to_owned)
        .collect()
}

fn components(message: &Value) -> &Vec<Value> {
    message["createSurface"]["components"]
        .as_array()
        .expect("createSurface.components should be an array")
}

/// Asserts that `a2ui-runtime` — the renderer that actually has to paint this — accepts the
/// message.
///
/// Schema validity is necessary but **not sufficient**. The runtime enforces rules the
/// schemas do not: it rejects any `@`-prefixed key other than `@path` and `@call`, which means
/// `@accessibility` passes the upstream `ComponentCommon` schema and is then refused at
/// render time. The symptom is a surface that validates, mounts, and paints nothing, with the
/// error reaching only an `on_error` callback. Checking both here is what turns that into a
/// test failure.
///
/// # Panics
/// With the runtime's error chain, which is where the useful text lives — the outer `Display`
/// is usually just "the runtime reported an error".
pub fn assert_runtime_accepts(message: &Value) {
    let catalog = a2ui_catalog_basic::fresh_catalog().expect("basic catalog should build");
    let mut catalogs = a2ui_runtime::CatalogSet::new();
    catalogs.insert(catalog).expect("catalog should insert");

    let parsed =
        a2ui_runtime::AgentMessage::from_json(message, &a2ui_runtime::MessageLimits::default())
            .unwrap_or_else(|e| panic!("runtime rejected the message: {}", chain(&e)));

    let mut processor = a2ui_runtime::MessageProcessor::new(
        catalogs,
        std::sync::Arc::new(a2ui_runtime::FixedClock::default()),
    );
    if let Err(error) = processor.handle(&parsed) {
        panic!("runtime refused to process the surface: {}", chain(&error));
    }
}

fn chain(error: &dyn std::error::Error) -> String {
    let mut out = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        write!(out, " <- {cause}").expect("writing to a String cannot fail");
        source = cause.source();
    }
    out
}

/// Asserts that every component in the message validates, and that the surface is internally
/// consistent: unique ids, every referenced child present, and a `root`.
///
/// # Panics
/// With the offending component and the schema error, which is the only useful failure output.
pub fn assert_surface_valid(message: &Value) {
    let components = components(message);
    assert!(
        !components.is_empty(),
        "a surface with no components is a bug"
    );

    let unmapped = unmapped_components(message);
    assert!(
        unmapped.is_empty(),
        "components outside the Basic Catalog: {unmapped:?}"
    );

    let mut ids = BTreeSet::new();
    for component in components {
        let id = component["id"]
            .as_str()
            .expect("every component needs an id");
        assert!(ids.insert(id.to_owned()), "duplicate component id: {id}");
    }
    assert!(ids.contains("root"), "a surface must define `root`");

    // Every child reference must resolve, or the renderer paints a hole.
    for component in components {
        for referenced in child_ids(component) {
            assert!(
                ids.contains(&referenced),
                "component {} references missing child {referenced}",
                component["id"]
            );
        }
    }

    for component in components {
        let name = component["component"].as_str().expect("component name");
        let validator = validator_for(name);
        if let Err(error) = validator.validate(component) {
            panic!(
                "component {} ({name}) does not validate: {error}\n{}",
                component["id"],
                serde_json::to_string_pretty(component).unwrap_or_default()
            );
        }
    }

    assert_runtime_accepts(message);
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
