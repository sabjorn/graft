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

    register_tool(
        &model_context,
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
        &model_context,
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
        &model_context,
        "graft_take_over",
        "Replaces the page with Graft's rendered A2UI surface: clears the body and every site \
         stylesheet, then mounts the surface. Reload the page to get the original back.",
        &serde_json::json!({ "type": "object", "properties": {} }),
        |_| crate::state::begin_takeover(),
    )?;

    register_tool(
        &model_context,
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

    Ok(true)
}

/// A tool implementation: JSON in, a text response out.
type Handler = fn(&serde_json::Value) -> Result<String, String>;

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

    let register = Reflect::get(model_context, &"registerTool".into())
        .ok()
        .and_then(|f| f.dyn_into::<Function>().ok())
        .ok_or_else(|| JsError::new("document.modelContext.registerTool is not a function"))?;
    register
        .call1(model_context, &descriptor)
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
