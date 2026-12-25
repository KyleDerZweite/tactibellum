//! Access to the Tauri desktop shell through the global `window.__TAURI__`
//! object. The web build has no Tauri dependency; in a plain browser
//! [`is_tauri`] is false and nothing here is called.

use js_sys::{Function, JSON, Promise, Reflect};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tb_domain::msg;
#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (wasm-bindgen)")
)]
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

pub(crate) const EVENT_REPLAY_CHANGED: &str = "ingest://replay-changed";
pub(crate) const EVENT_LIVE_SESSION: &str = "ingest://live-session";
pub(crate) const EVENT_ERROR: &str = "ingest://error";

fn tauri_global() -> Option<JsValue> {
    let window = web_sys::window()?;
    Reflect::get(&window, &JsValue::from_str("__TAURI__"))
        .ok()
        .filter(|value| value.is_object())
}

fn tauri_function(module: &str, name: &str) -> Result<Function, String> {
    let global = tauri_global().ok_or(msg!("The desktop shell is not available."))?;
    Reflect::get(&global, &JsValue::from_str(module))
        .and_then(|module| Reflect::get(&module, &JsValue::from_str(name)))
        .ok()
        .and_then(|value| value.dyn_into::<Function>().ok())
        .ok_or_else(|| format!("window.__TAURI__.{module}.{name} is missing."))
}

/// Whether the page runs inside the Tauri desktop shell.
pub(crate) fn is_tauri() -> bool {
    tauri_global().is_some()
}

pub(crate) async fn minimize_window() -> Result<(), String> {
    call_window_method("minimize").await
}

pub(crate) async fn toggle_maximize_window() -> Result<(), String> {
    call_window_method("toggleMaximize").await
}

pub(crate) async fn close_window() -> Result<(), String> {
    call_window_method("close").await
}

/// Keep the window above others, or stop doing so. Returns whether it is above them afterwards:
/// Wayland has no such request, and an X11 window manager answers it later.
pub(crate) async fn set_always_on_top(on: bool) -> Result<bool, String> {
    call_window("setAlwaysOnTop", &[on.into()]).await?;
    let settled = Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 300);
        }
    });
    let _ = JsFuture::from(settled).await;
    Ok(call_window("isAlwaysOnTop", &[]).await?.is_truthy())
}

async fn call_window_method(name: &str) -> Result<(), String> {
    call_window(name, &[]).await.map(drop)
}

async fn call_window(name: &str, args: &[JsValue]) -> Result<JsValue, String> {
    let get_current_window = tauri_function("window", "getCurrentWindow")?;
    let window = get_current_window
        .call0(&JsValue::NULL)
        .map_err(|e| error_text(&e))?;
    let method = Reflect::get(&window, &JsValue::from_str(name))
        .and_then(|value| value.dyn_into::<Function>())
        .map_err(|e| error_text(&e))?;
    let promise = method
        .apply(&window, &args.iter().collect())
        .map_err(|e| error_text(&e))?;
    JsFuture::from(Promise::from(promise))
        .await
        .map_err(|e| error_text(&e))
}

fn to_js<A: Serialize>(value: &A) -> Result<JsValue, String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    JSON::parse(&json).map_err(|_| msg!("The command arguments could not be encoded.").to_owned())
}

fn from_js<T: DeserializeOwned>(value: &JsValue) -> Result<T, String> {
    let json: String = JSON::stringify(value)
        .map_err(|_| msg!("The desktop shell returned an unreadable value.").to_owned())?
        .into();
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

fn error_text(value: &JsValue) -> String {
    value
        .as_string()
        .or_else(|| JSON::stringify(value).ok().map(String::from))
        .unwrap_or_else(|| msg!("The desktop command failed.").to_owned())
}

/// Call a Tauri command. Argument names are camelCase, as Tauri expects.
pub(crate) async fn invoke<T: DeserializeOwned, A: Serialize>(
    cmd: &str,
    args: &A,
) -> Result<T, String> {
    let invoke = tauri_function("core", "invoke")?;
    let promise = invoke
        .call2(&JsValue::NULL, &JsValue::from_str(cmd), &to_js(args)?)
        .map_err(|e| error_text(&e))?;
    let value = JsFuture::from(Promise::from(promise))
        .await
        .map_err(|e| error_text(&e))?;
    from_js(&value)
}

/// Call `handler` with the payload of every `event` for the lifetime of the page.
/// Resolves once Tauri has registered the listener.
pub(crate) async fn listen<T: DeserializeOwned + 'static>(
    event: &str,
    handler: impl Fn(T) + 'static,
) -> Result<(), String> {
    let listen = tauri_function("event", "listen")?;
    let callback = Closure::<dyn Fn(JsValue)>::new(move |event: JsValue| {
        let payload = Reflect::get(&event, &JsValue::from_str("payload")).unwrap_or_default();
        match from_js(&payload) {
            Ok(payload) => handler(payload),
            Err(message) => web_sys::console::warn_1(&JsValue::from_str(&message)),
        }
    });
    let promise = listen
        .call2(&JsValue::NULL, &JsValue::from_str(event), callback.as_ref())
        .map_err(|e| error_text(&e))?;
    JsFuture::from(Promise::from(promise))
        .await
        .map_err(|e| error_text(&e))?;
    // The listener stays registered until the page unloads.
    callback.forget();
    Ok(())
}
