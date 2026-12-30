//! The settled-DOM heuristic (B6).
//!
//! `document_idle` fires when the initial HTML is parsed, which on an SPA is long before
//! there is anything worth extracting — SoundCloud and Reddit both paint their real content
//! well after it. So instead of a fixed point in time, we watch for the DOM to go *quiet*:
//! once no mutations have landed for a short window, the page has stopped building itself.
//!
//! Two escape hatches keep this from hanging: a hard deadline, because pages with polling
//! timers or animated counters never go quiet, and an optional content selector that settles
//! immediately once the thing we actually care about exists.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Tuning for [`wait_for_settled_dom`].
#[derive(Clone, Debug)]
pub struct SettleOptions {
    /// How long the DOM must stay unchanged before it counts as settled.
    pub quiet_ms: i32,
    /// Give up waiting after this long and extract whatever is there.
    pub timeout_ms: i32,
    /// If this selector matches, settle at once without waiting for quiet.
    pub content_selector: Option<String>,
}

impl Default for SettleOptions {
    fn default() -> Self {
        Self {
            // Long enough to span a render pass and a fetch's paint, short enough that the
            // takeover does not feel broken.
            quiet_ms: 400,
            timeout_ms: 5_000,
            content_selector: None,
        }
    }
}

/// Why waiting stopped. Reported rather than hidden, because "we extracted a half-built page"
/// and "we extracted a finished page" are very different situations when debugging.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Settled {
    /// No mutations for `quiet_ms`.
    Quiet,
    /// `content_selector` matched.
    ContentFound,
    /// `timeout_ms` elapsed first.
    TimedOut,
}

/// Resolves once the document has stopped changing.
///
/// # Errors
/// If the browser refuses to create the observer or the timers behind it.
pub async fn wait_for_settled_dom(
    document: &web_sys::Document,
    options: &SettleOptions,
) -> Result<Settled, JsValue> {
    if let Some(selector) = options.content_selector.as_deref()
        && document.query_selector(selector)?.is_some()
    {
        return Ok(Settled::ContentFound);
    }

    let outcome = Rc::new(Cell::new(None::<Settled>));
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let Some(body) = document.body() else {
            let _ = resolve.call0(&JsValue::NULL);
            return;
        };

        // Each mutation cancels the pending quiet timer and starts a new one, so the timer
        // only ever fires after a full `quiet_ms` with nothing happening.
        let quiet_timer = Rc::new(Cell::new(None::<i32>));
        let observer: Rc<Cell<Option<web_sys::MutationObserver>>> = Rc::new(Cell::new(None));

        let finish = {
            let outcome = Rc::clone(&outcome);
            let observer = Rc::clone(&observer);
            let quiet_timer = Rc::clone(&quiet_timer);
            let resolve = resolve.clone();
            Rc::new(move |settled: Settled| {
                if outcome.get().is_some() {
                    return;
                }
                outcome.set(Some(settled));
                if let Some(observer) = observer.take() {
                    observer.disconnect();
                }
                if let (Some(id), Some(window)) = (quiet_timer.take(), web_sys::window()) {
                    window.clear_timeout_with_handle(id);
                }
                let _ = resolve.call0(&JsValue::NULL);
            })
        };

        let Ok(window) = web_sys::window().ok_or(()) else {
            return;
        };

        let arm_quiet_timer: Rc<dyn Fn()> = {
            let finish = Rc::clone(&finish);
            let quiet_timer = Rc::clone(&quiet_timer);
            let window = window.clone();
            let quiet_ms = options.quiet_ms;
            Rc::new(move || {
                if let Some(id) = quiet_timer.take() {
                    window.clear_timeout_with_handle(id);
                }
                let finish = Rc::clone(&finish);
                let fire = Closure::once_into_js(move || finish(Settled::Quiet));
                if let Ok(id) = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    fire.unchecked_ref(),
                    quiet_ms,
                ) {
                    quiet_timer.set(Some(id));
                }
            })
        };

        let on_mutation = {
            let arm_quiet_timer = Rc::clone(&arm_quiet_timer);
            let finish = Rc::clone(&finish);
            let document = document.clone();
            let selector = options.content_selector.clone();
            Closure::<dyn Fn()>::new(move || {
                if let Some(selector) = selector.as_deref()
                    && matches!(document.query_selector(selector), Ok(Some(_)))
                {
                    finish(Settled::ContentFound);
                    return;
                }
                arm_quiet_timer();
            })
        };

        if let Ok(created) = web_sys::MutationObserver::new(on_mutation.as_ref().unchecked_ref()) {
            let init = web_sys::MutationObserverInit::new();
            init.set_child_list(true);
            init.set_subtree(true);
            init.set_character_data(true);
            let _ = created.observe_with_options(&body, &init);
            observer.set(Some(created));
        }
        // The observer holds the only reference to this closure for the life of the wait.
        on_mutation.forget();

        // A page that is already quiet never mutates, so the first timer has to be armed
        // unconditionally rather than from the first mutation.
        arm_quiet_timer();

        let timeout_finish = Rc::clone(&finish);
        let give_up = Closure::once_into_js(move || timeout_finish(Settled::TimedOut));
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            give_up.unchecked_ref(),
            options.timeout_ms,
        );
    });

    JsFuture::from(promise).await?;
    Ok(outcome.get().unwrap_or(Settled::TimedOut))
}

/// Resolves when the page changes in a way that could invalidate an extraction: either the
/// DOM mutates, or the URL changes without a reload.
///
/// The second case is the one that matters on SoundCloud and Reddit. Both are SPAs that swap
/// the whole page on navigation while the content script keeps running, so an extraction done
/// at load describes a page the user has since left. There is no event for this — `popstate`
/// does not fire for `pushState` — so the URL is polled.
///
/// # Errors
/// If the browser refuses to create the observer or its timers.
pub async fn wait_for_change(document: &web_sys::Document, known_url: &str) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let known_url = known_url.to_owned();

    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let done = Rc::new(Cell::new(false));
        let observer: Rc<Cell<Option<web_sys::MutationObserver>>> = Rc::new(Cell::new(None));
        let poll: Rc<Cell<Option<i32>>> = Rc::new(Cell::new(None));

        let finish = {
            let done = Rc::clone(&done);
            let observer = Rc::clone(&observer);
            let poll = Rc::clone(&poll);
            Rc::new(move || {
                if done.replace(true) {
                    return;
                }
                if let Some(observer) = observer.take() {
                    observer.disconnect();
                }
                if let (Some(id), Some(window)) = (poll.take(), web_sys::window()) {
                    window.clear_interval_with_handle(id);
                }
                let _ = resolve.call0(&JsValue::NULL);
            })
        };

        if let Some(body) = document.body() {
            let on_mutation = {
                let finish = Rc::clone(&finish);
                Closure::<dyn Fn()>::new(move || finish())
            };
            if let Ok(created) =
                web_sys::MutationObserver::new(on_mutation.as_ref().unchecked_ref())
            {
                let init = web_sys::MutationObserverInit::new();
                init.set_child_list(true);
                init.set_subtree(true);
                let _ = created.observe_with_options(&body, &init);
                observer.set(Some(created));
            }
            on_mutation.forget();
        }

        let on_tick = {
            let finish = Rc::clone(&finish);
            let document = document.clone();
            let known_url = known_url.clone();
            Closure::<dyn Fn()>::new(move || {
                if current_url(&document) != known_url {
                    finish();
                }
            })
        };
        if let Some(window) = web_sys::window()
            && let Ok(id) = window.set_interval_with_callback_and_timeout_and_arguments_0(
                on_tick.as_ref().unchecked_ref(),
                URL_POLL_MS,
            )
        {
            poll.set(Some(id));
        }
        on_tick.forget();
    });

    let _ = &window;
    JsFuture::from(promise).await?;
    Ok(())
}

/// How often to check whether an SPA has navigated underneath us.
const URL_POLL_MS: i32 = 250;

/// The document's current URL, or an empty string if it has none.
#[must_use]
pub fn current_url(document: &web_sys::Document) -> String {
    document
        .location()
        .and_then(|location| location.href().ok())
        .unwrap_or_default()
}

/// Resolves after `delay_ms`.
///
/// # Errors
/// If the browser refuses to create the timer.
pub async fn sleep_ms(delay_ms: i32) -> Result<(), JsValue> {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        if let Some(window) = web_sys::window() {
            let _ =
                window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, delay_ms);
        }
    });
    JsFuture::from(promise).await?;
    Ok(())
}
