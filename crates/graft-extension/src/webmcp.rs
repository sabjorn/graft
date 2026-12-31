//! WebMCP tool registration.
//!
//! All of Graft's WebMCP surface lives in this one file on purpose: the API is flag-gated and
//! has moved before, so when it moves again there is exactly one place to change.
//!
//! What the current spelling actually is, verified against Chrome 159:
//!
//! - The object is `document.modelContext`, not `navigator.modelContext`.
//! - It is gated by the Blink runtime feature `WebMCP`
//!   (`--enable-blink-features=WebMCP`), not by any `--enable-features` entry.
//! - An isolated world shares the page's registry, so registering from a content script works
//!   and the tools are visible to an agent driving the page over CDP.

use graft_core::mutate::Direction;
use js_sys::{Array, Function, Object, Promise, Reflect};
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsError, JsValue};

/// Registers Graft's tools against the page's model context.
///
/// Returns `Ok(false)` when WebMCP is simply not enabled in this browser, which is an ordinary
/// condition rather than a failure: the rest of the extension works without it.
pub fn register() -> Result<bool, JsError> {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return Ok(false);
    };
    let Ok(model_context) = Reflect::get(&document, &"modelContext".into()) else {
        return Ok(false);
    };
    if model_context.is_undefined() || model_context.is_null() {
        return Ok(false);
    }

    register_read_tools(&model_context)?;
    register_edit_tools(&model_context)?;
    register_storage_tools(&model_context)?;

    Ok(true)
}

/// Tools that only look at the page.
fn register_read_tools(model_context: &JsValue) -> Result<(), JsError> {
    register_tool(
        model_context,
        "graft_read_page_model",
        "Returns Graft's semantic model of the current page as JSON. This is the extraction \
         result, not the DOM: headings, text, images, links, forms and collapsed repeats.",
        &serde_json::json!({ "type": "object", "properties": {} }),
        |_| {
            crate::state::page_model(|model| match model {
                Some(model) => model
                    .to_json()
                    .map_err(|e| format!("could not serialise: {e}")),
                None => Err("the page model is not ready yet; the DOM has not settled".to_owned()),
            })
        },
    )?;

    register_tool(
        model_context,
        "graft_read_surface",
        "Returns the A2UI createSurface message Graft generated for this page: a flat \
         component map plus a data model, using the Basic Catalog.",
        &serde_json::json!({ "type": "object", "properties": {} }),
        |_| {
            crate::state::surface(|surface| match surface {
                Some(surface) => serde_json::to_string_pretty(surface)
                    .map_err(|e| format!("could not serialise: {e}")),
                None => Err("the surface is not ready yet; the DOM has not settled".to_owned()),
            })
        },
    )?;

    register_tool(
        model_context,
        "graft_export_design",
        "Downloads the current design as an A2UI createSurface file. The file contains only \
         A2UI, so any A2UI renderer can consume it.",
        &serde_json::json!({ "type": "object", "properties": {} }),
        |_| crate::state::export_design(),
    )?;

    register_tool(
        model_context,
        "graft_echo",
        "Echoes its `text` argument back. A liveness probe for Graft's WebMCP surface.",
        &serde_json::json!({
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "required": ["text"],
        }),
        |input| {
            let text = input
                .get("text")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            Ok(format!("echo: {text}"))
        },
    )?;
    Ok(())
}

/// Tools whose work is asynchronous, so they resolve the promise rather than returning.
fn register_storage_tools(model_context: &JsValue) -> Result<(), JsError> {
    register_async_tool(
        model_context,
        "graft_save_design",
        "Saves the current design to IndexedDB, keyed by a URL pattern. Without a pattern it \
         saves for the whole origin. Revisiting a matching URL restores it automatically.",
        &serde_json::json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "URL glob, e.g. https://bandcamp.com/album/*. Defaults to the origin.",
                },
            },
        }),
        |input| {
            let pattern = input
                .get("pattern")
                .and_then(serde_json::Value::as_str)
                .map(ToOwned::to_owned);
            Box::pin(crate::state::save_design(pattern))
        },
    )?;

    register_async_tool(
        model_context,
        "graft_import_design",
        "Imports an A2UI createSurface document, renders it, and saves it under a URL \
         pattern. The document carries no Graft envelope, so the pattern is given here.",
        &serde_json::json!({
            "type": "object",
            "properties": {
                "surface": {
                    "type": "string",
                    "description": "The createSurface JSON, as text.",
                },
                "pattern": {
                    "type": "string",
                    "description": "URL glob to save it under. Defaults to the origin.",
                },
            },
            "required": ["surface"],
        }),
        |input| {
            let text = input
                .get("surface")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let pattern = input
                .get("pattern")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            Box::pin(async move { crate::state::import_design(&text, &pattern).await })
        },
    )?;

    register_async_tool(
        model_context,
        "graft_forget_design",
        "Deletes the saved design stored under a URL pattern.",
        &serde_json::json!({
            "type": "object",
            "properties": { "pattern": { "type": "string" } },
            "required": ["pattern"],
        }),
        |input| {
            let pattern = input
                .get("pattern")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            Box::pin(async move { crate::state::forget_design(&pattern).await })
        },
    )?;

    Ok(())
}

/// Tools that change what the page shows. Each re-renders from the component map (E16).
fn register_edit_tools(model_context: &JsValue) -> Result<(), JsError> {
    register_structure_tools(model_context)?;
    register_move_tools(model_context)?;
    Ok(())
}

/// Taking the page over, and adding or removing components.
fn register_structure_tools(model_context: &JsValue) -> Result<(), JsError> {
    register_tool(
        model_context,
        "graft_take_over",
        "Replaces the page with Graft's rendered A2UI surface: clears the body and every site \
         stylesheet, then mounts the surface. Reload the page to get the original back.",
        &serde_json::json!({ "type": "object", "properties": {} }),
        |_| crate::state::begin_takeover(),
    )?;

    register_tool(
        model_context,
        "graft_add_component",
        "Adds a component to the taken-over page and re-renders. Give the component as a \
         Basic Catalog object, e.g. {\"component\": \"Text\", \"text\": \"Hello\"}. Its id is \
         allocated here; any id supplied is ignored. Children are referenced by id, so a \
         container must name components that already exist.",
        &serde_json::json!({
            "type": "object",
            "properties": {
                "parent": { "type": "string", "description": "Id of the parent, e.g. `root`." },
                "index": { "type": "integer", "minimum": 0, "default": 0 },
                "component": { "type": "object", "description": "The component to add." },
            },
            "required": ["parent", "component"],
        }),
        |input| {
            let parent = require_str(input, "parent")?;
            let index = input
                .get("index")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            let component = input
                .get("component")
                .ok_or_else(|| "missing required argument `component`".to_owned())?;
            crate::state::edit_add(
                &parent,
                usize::try_from(index).unwrap_or(usize::MAX),
                component,
            )
        },
    )?;

    register_tool(
        model_context,
        "graft_remove_component",
        "Removes a component from the taken-over page's component map and re-renders. Its \
         orphaned subtree goes with it, and a parent that required it as its only child goes \
         too.",
        &serde_json::json!({
            "type": "object",
            "properties": { "id": { "type": "string", "description": "Component id." } },
            "required": ["id"],
        }),
        |input| {
            let id = require_str(input, "id")?;
            crate::state::edit_remove(&id)
        },
    )?;

    Ok(())
}

/// Moving components around, within a parent or to a new one.
fn register_move_tools(model_context: &JsValue) -> Result<(), JsError> {
    register_tool(
        model_context,
        "graft_move_component",
        "Moves a component one position earlier or later among its siblings, and re-renders.",
        &serde_json::json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Component id." },
                "direction": { "type": "string", "enum": ["earlier", "later"] },
            },
            "required": ["id", "direction"],
        }),
        |input| {
            let id = require_str(input, "id")?;
            let direction = match require_str(input, "direction")?.as_str() {
                "earlier" => Direction::Earlier,
                "later" => Direction::Later,
                other => return Err(format!("direction must be earlier or later, got {other}")),
            };
            crate::state::edit_move(&id, direction)
        },
    )?;

    register_tool(
        model_context,
        "graft_move_component_to",
        "Moves a component under a different parent at a given index, and re-renders.",
        &serde_json::json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Component id to move." },
                "parent": { "type": "string", "description": "Id of the new parent." },
                "index": { "type": "integer", "minimum": 0, "default": 0 },
            },
            "required": ["id", "parent"],
        }),
        |input| {
            let id = require_str(input, "id")?;
            let parent = require_str(input, "parent")?;
            let index = input
                .get("index")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            crate::state::edit_move_to(&id, &parent, usize::try_from(index).unwrap_or(usize::MAX))
        },
    )?;

    Ok(())
}

/// Reads a required string argument, turning a missing one into the tool's error text rather
/// than a silent default.
fn require_str(input: &serde_json::Value, key: &str) -> Result<String, String> {
    input
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("missing required string argument `{key}`"))
}

/// A tool implementation: JSON in, a text response out.
type Handler = fn(&serde_json::Value) -> Result<String, String>;

/// An asynchronous tool implementation, for the ones that touch IndexedDB.
type AsyncHandler =
    fn(&serde_json::Value) -> std::pin::Pin<Box<dyn Future<Output = Result<String, String>>>>;

/// Registers a tool whose work happens off the call stack.
///
/// WebMCP already expects `execute` to return a promise, so the only difference from
/// [`register_tool`] is that this one resolves it later instead of immediately.
fn register_async_tool(
    model_context: &JsValue,
    name: &str,
    description: &str,
    input_schema: &serde_json::Value,
    handler: AsyncHandler,
) -> Result<(), JsError> {
    let descriptor = Object::new();
    set(&descriptor, "name", &name.into())?;
    set(&descriptor, "description", &description.into())?;
    set(&descriptor, "inputSchema", &to_js(input_schema)?)?;

    let execute = Closure::<dyn Fn(JsValue) -> Promise>::new(move |input: JsValue| {
        let parsed = serde_wasm_value(&input);
        wasm_bindgen_futures::future_to_promise(async move {
            let (text, is_error) = match handler(&parsed).await {
                Ok(text) => (text, false),
                Err(message) => (message, true),
            };
            content_response(&text, is_error).map_err(Into::into)
        })
    });
    set(&descriptor, "execute", execute.as_ref())?;
    execute.forget();

    call_register(model_context, name, &descriptor)
}

/// Builds the descriptor WebMCP expects and hands it to `modelContext.registerTool`.
fn register_tool(
    model_context: &JsValue,
    name: &str,
    description: &str,
    input_schema: &serde_json::Value,
    handler: Handler,
) -> Result<(), JsError> {
    let descriptor = Object::new();
    set(&descriptor, "name", &name.into())?;
    set(&descriptor, "description", &description.into())?;
    set(&descriptor, "inputSchema", &to_js(input_schema)?)?;

    let execute = Closure::<dyn Fn(JsValue) -> Promise>::new(move |input: JsValue| {
        Promise::resolve(&invoke(handler, &input))
    });
    set(&descriptor, "execute", execute.as_ref())?;
    // The page keeps calling `execute` long after registration returns, so the closure must
    // outlive this function. It is leaked deliberately; tools live as long as the document.
    execute.forget();

    call_register(model_context, name, &descriptor)
}

/// Hands a finished descriptor to `document.modelContext.registerTool`.
fn call_register(model_context: &JsValue, name: &str, descriptor: &Object) -> Result<(), JsError> {
    let register = Reflect::get(model_context, &"registerTool".into())
        .ok()
        .and_then(|f| f.dyn_into::<Function>().ok())
        .ok_or_else(|| JsError::new("document.modelContext.registerTool is not a function"))?;
    register
        .call1(model_context, descriptor)
        .map_err(|e| JsError::new(&format!("registerTool({name}) failed: {e:?}")))?;
    Ok(())
}

/// Runs a handler and shapes the result into WebMCP's `{ content: [{ type, text }] }`.
fn invoke(handler: Handler, input: &JsValue) -> JsValue {
    let parsed = serde_wasm_value(input);
    let (text, is_error) = match handler(&parsed) {
        Ok(text) => (text, false),
        Err(message) => (message, true),
    };
    content_response(&text, is_error).unwrap_or(JsValue::UNDEFINED)
}

fn content_response(text: &str, is_error: bool) -> Result<JsValue, JsError> {
    let item = Object::new();
    set(&item, "type", &"text".into())?;
    set(&item, "text", &text.into())?;

    let response = Object::new();
    set(&response, "content", &Array::of1(&item).into())?;
    if is_error {
        set(&response, "isError", &JsValue::TRUE)?;
    }
    Ok(response.into())
}

/// Converts the tool input to `serde_json`, falling back to `null` on anything unexpected.
fn serde_wasm_value(input: &JsValue) -> serde_json::Value {
    js_sys::JSON::stringify(input)
        .ok()
        .and_then(|s| s.as_string())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(serde_json::Value::Null)
}

fn to_js(value: &serde_json::Value) -> Result<JsValue, JsError> {
    js_sys::JSON::parse(&value.to_string())
        .map_err(|e| JsError::new(&format!("could not build JS value: {e:?}")))
}

fn set(target: &Object, key: &str, value: &JsValue) -> Result<(), JsError> {
    Reflect::set(target, &key.into(), value)
        .map(|_| ())
        .map_err(|e| JsError::new(&format!("could not set {key}: {e:?}")))
}
