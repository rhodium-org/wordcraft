//! The system clipboard in the browser, beyond the text eframe passes through.
//!
//! - **Paste from the ribbon, a menu or a touch screen**: there is no paste event, so the page
//!   asks for the clipboard (`navigator.clipboard.read()`) in the pass of the click that asked,
//!   while the browser's user activation lasts, and the paste runs when it answers
//!   ([`wordcraft_ui_egui::system_clipboard::drain_read`]).
//! - **Copy and Cut**: the copy's HTML goes beside its text, so Word and other programs keep its
//!   formatting. Inside the browser's own `copy` or `cut` event (Ctrl+C, ⌘C; eframe runs the app
//!   there, as Safari only lets a page write the clipboard then) both go on the event's
//!   `clipboardData`. Otherwise (the ribbon's Copy) they go through `navigator.clipboard.write`,
//!   then the text alone, and a copy that could not be made says so on the status bar.
//!
//! Everything read comes from other programs: sizes are capped before it reaches the app.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::js_sys;
use wordcraft_engine::cmd::paste::{MAX_PASTE_BYTES, MAX_PICTURE_BYTES};
use wordcraft_ui_egui::system_clipboard::{ClipboardRead, SharedPageClipboard};

/// Most clipboard items one read looks at.
const MAX_ITEMS: u32 = 8;

thread_local! {
    /// The browser's `copy` or `cut` event being handled, while it is: eframe runs the app inside
    /// it, and the copy is written to its `clipboardData`.
    static CLIPBOARD_EVENT: RefCell<Option<web_sys::ClipboardEvent>> = const { RefCell::new(None) };
}

/// `navigator.clipboard`, when the browser has it and it can do `method`.
fn navigator_clipboard(method: &str) -> Option<web_sys::Clipboard> {
    let navigator = web_sys::window()?.navigator();
    let clipboard = js_sys::Reflect::get(&navigator, &JsValue::from_str("clipboard")).ok()?;
    if clipboard.is_undefined() || clipboard.is_null() {
        return None;
    }
    let has = js_sys::Reflect::get(&clipboard, &JsValue::from_str(method)).ok()?.is_function();
    has.then(|| clipboard.unchecked_into())
}

fn js_error(e: JsValue) -> String {
    js_sys::Reflect::get(&e, &JsValue::from_str("name"))
        .ok()
        .and_then(|n| n.as_string())
        .or_else(|| e.as_string())
        .unwrap_or_else(|| format!("{e:?}"))
}

/// Remember the `copy` and `cut` events while they are handled ([`CLIPBOARD_EVENT`]). Capturing,
/// so it runs before eframe's own listener runs the app; forgotten once the event is over.
pub fn listen_for_copies(document: &web_sys::Document) -> Result<(), String> {
    let on_copy = Closure::<dyn FnMut(web_sys::ClipboardEvent)>::new(move |e: web_sys::ClipboardEvent| {
        CLIPBOARD_EVENT.with(|c| *c.borrow_mut() = Some(e));
        // After this event's listeners have all run.
        let forget = Closure::once_into_js(|| CLIPBOARD_EVENT.with(|c| c.borrow_mut().take()));
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback(forget.unchecked_ref());
        }
    });
    for kind in ["copy", "cut"] {
        document.add_event_listener_with_callback_and_bool(kind, on_copy.as_ref().unchecked_ref(), true).map_err(|e| format!("{e:?}"))?;
    }
    // The listener lives as long as the page.
    on_copy.forget();
    Ok(())
}

/// Put a copy on the system clipboard: its text and HTML (`set_clipboard_rich`). `true` when it
/// was written or is being written; `false` when the browser offers no way, and the text goes
/// through egui as before.
pub fn write(text: &str, html: &str, messages: &Rc<RefCell<Vec<String>>>, ctx: &egui::Context) -> bool {
    // Ctrl+C: the browser's own event takes both.
    let on_event = CLIPBOARD_EVENT.with(|c| {
        let event = c.borrow();
        let Some(data) = event.as_ref().and_then(|e| e.clipboard_data()) else { return false };
        let written = data.set_data("text/plain", text).is_ok() && (html.is_empty() || data.set_data("text/html", html).is_ok());
        if written && let Some(e) = event.as_ref() {
            // Else the browser copies the page's own (empty) selection over it.
            e.prevent_default();
        }
        written
    });
    if on_event {
        return true;
    }
    let Some(clipboard) = navigator_clipboard("write") else { return false };
    let (text, html, messages, ctx) = (text.to_string(), html.to_string(), messages.clone(), ctx.clone());
    wasm_bindgen_futures::spawn_local(async move {
        let rich = match item(&text, &html) {
            Ok(item) => JsFuture::from(clipboard.write(&js_sys::Array::of1(&item))).await.map(|_| ()).map_err(js_error),
            Err(e) => Err(e),
        };
        let Err(e) = rich else { return };
        log::warn!("couldn't put the copy's formatting on the clipboard: {e}");
        let plain = match navigator_clipboard("writeText") {
            Some(clipboard) => JsFuture::from(clipboard.write_text(&text)).await.map(|_| ()).map_err(js_error),
            None => Err("no clipboard".into()),
        };
        if let Err(e) = plain {
            log::warn!("couldn't put the copy on the clipboard: {e}");
            messages.borrow_mut().push(
                wordcraft_ui_egui::i18n::t("The browser did not let the page put the copy on the clipboard. Press Ctrl+C (⌘C) to copy.").to_string(),
            );
            ctx.request_repaint();
        }
    });
    true
}

/// A `ClipboardItem` holding the text and, when there is any, the HTML.
fn item(text: &str, html: &str) -> Result<web_sys::ClipboardItem, String> {
    let record = js_sys::Object::new();
    for (kind, value) in [("text/plain", text), ("text/html", html)] {
        if value.is_empty() && kind == "text/html" {
            continue;
        }
        let options = web_sys::BlobPropertyBag::new();
        options.set_type(kind);
        let blob = web_sys::Blob::new_with_str_sequence_and_options(&js_sys::Array::of1(&JsValue::from_str(value)), &options).map_err(js_error)?;
        js_sys::Reflect::set(&record, &JsValue::from_str(kind), &blob).map_err(js_error)?;
    }
    web_sys::ClipboardItem::new_with_record_from_str_to_blob_promise(&record).map_err(js_error)
}

/// Read the clipboard for a Paste that has no paste event (`read_clipboard`); the answer goes to
/// `page` and wakes the app.
pub fn read(page: SharedPageClipboard, ctx: egui::Context) {
    let Some(clipboard) = navigator_clipboard("read") else {
        page.lock().unwrap_or_else(|e| e.into_inner()).read_done(Err("the browser can't read the clipboard".into()));
        ctx.request_repaint();
        return;
    };
    // Asked now, in the pass of the click or key, while the browser's user activation lasts.
    let promise = clipboard.read();
    wasm_bindgen_futures::spawn_local(async move {
        let answer = read_items(promise).await;
        page.lock().unwrap_or_else(|e| e.into_inner()).read_done(answer);
        ctx.request_repaint();
    });
}

async fn read_items(promise: js_sys::Promise) -> Result<ClipboardRead, String> {
    let items: js_sys::Array = JsFuture::from(promise).await.map_err(js_error)?.dyn_into().map_err(js_error)?;
    let mut read = ClipboardRead::default();
    for i in 0..items.length().min(MAX_ITEMS) {
        let Ok(item) = items.get(i).dyn_into::<web_sys::ClipboardItem>() else { continue };
        let types: Vec<String> = item.types().iter().filter_map(|t| t.as_string()).collect();
        let has = |kind: &str| types.iter().any(|t| t == kind);
        if read.text.is_none() && has("text/plain") {
            read.text = text_of(&item, "text/plain").await;
        }
        if read.html.is_none() && has("text/html") {
            read.html = text_of(&item, "text/html").await;
        }
        if read.png.is_none() && read.text.is_none() && has("image/png") {
            read.png = bytes_of(&item, "image/png", MAX_PICTURE_BYTES / 4 * 3).await;
        }
    }
    Ok(read)
}

/// One of an item's types as a blob no larger than `max` bytes.
async fn blob_of(item: &web_sys::ClipboardItem, kind: &str, max: usize) -> Option<web_sys::Blob> {
    let blob: web_sys::Blob = JsFuture::from(item.get_type(kind)).await.ok()?.dyn_into().ok()?;
    if blob.size() > max as f64 {
        log::warn!("the clipboard's {kind} is larger than a paste takes; not read");
        return None;
    }
    Some(blob)
}

async fn text_of(item: &web_sys::ClipboardItem, kind: &str) -> Option<String> {
    let blob = blob_of(item, kind, MAX_PASTE_BYTES).await?;
    JsFuture::from(blob.text()).await.ok()?.as_string()
}

async fn bytes_of(item: &web_sys::ClipboardItem, kind: &str, max: usize) -> Option<Vec<u8>> {
    let blob = blob_of(item, kind, max).await?;
    let buffer = JsFuture::from(blob.array_buffer()).await.ok()?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}
