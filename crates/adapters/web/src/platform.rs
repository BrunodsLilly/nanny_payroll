//! Browser adapters for the clock and id ports, and small DOM helpers.

use nanny_app::{Clock, IdGenerator};
use nanny_domain::{Date, TimeOfDay};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, Window};

pub struct BrowserClock;

impl Clock for BrowserClock {
    fn today(&self) -> Date {
        let d = js_sys::Date::new_0();
        Date::new(
            d.get_full_year() as i32,
            d.get_month() as u8 + 1,
            d.get_date() as u8,
        )
        .expect("the browser gives a valid date")
    }
}

/// The local time of day, to the minute.
pub fn now() -> TimeOfDay {
    let d = js_sys::Date::new_0();
    TimeOfDay::new(d.get_hours() as u8, d.get_minutes() as u8)
        .expect("the browser gives a valid time")
}

/// Time-ordered ids with a random tail: `r-<ms base36>-<random base36>`.
pub struct BrowserIds;

impl IdGenerator for BrowserIds {
    fn next_id(&self) -> String {
        let ms = js_sys::Date::now() as u64;
        let rnd = (js_sys::Math::random() * 1e12) as u64;
        format!("r-{}-{}", base36(ms), base36(rnd))
    }
}

fn base36(mut n: u64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut s = Vec::new();
    loop {
        s.push(D[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

pub fn window() -> Window {
    web_sys::window().expect("runs in a browser window")
}

pub fn document() -> Document {
    window().document().expect("has a document")
}

pub fn by_id(id: &str) -> Option<Element> {
    document().get_element_by_id(id)
}

pub fn set_html(id: &str, html: &str) {
    if let Some(el) = by_id(id) {
        el.set_inner_html(html);
    }
}

pub fn hash() -> String {
    window().location().hash().unwrap_or_default()
}

pub fn go(hash: &str) {
    let _ = window().location().set_hash(hash);
}

pub fn confirm(msg: &str) -> bool {
    window().confirm_with_message(msg).unwrap_or(false)
}

/// Offer `text` as a file download. Nothing is uploaded anywhere.
pub fn download(filename: &str, text: &str, mime: &str) {
    let parts = js_sys::Array::of1(&JsValue::from_str(text));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    if let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts) {
        save(filename, &blob);
    }
}

/// Offer `bytes` (a PDF, say) as a file download. Nothing is uploaded anywhere.
pub fn download_bytes(filename: &str, bytes: &[u8], mime: &str) {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    if let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts) {
        save(filename, &blob);
    }
}

/// Hand a file to the phone's share sheet (Messages, Mail, AirDrop); where the browser can't
/// share files, download it instead. Nothing passes through any server of ours.
pub async fn share_or_download(filename: &str, bytes: &[u8], mime: &str) {
    use js_sys::{Array, Function, Object, Reflect};
    let parts = Array::of1(&js_sys::Uint8Array::from(bytes));
    let opts = web_sys::FilePropertyBag::new();
    opts.set_type(mime);
    let shared = async {
        let file =
            web_sys::File::new_with_u8_array_sequence_and_options(&parts, filename, &opts).ok()?;
        let nav: JsValue = window().navigator().into();
        let data = Object::new();
        Reflect::set(&data, &"files".into(), &Array::of1(&file)).ok()?;
        Reflect::set(&data, &"title".into(), &filename.into()).ok()?;
        let can: Function = Reflect::get(&nav, &"canShare".into())
            .ok()?
            .dyn_into()
            .ok()?;
        if !can.call1(&nav, &data).ok()?.is_truthy() {
            return None;
        }
        let share: Function = Reflect::get(&nav, &"share".into()).ok()?.dyn_into().ok()?;
        let p: js_sys::Promise = share.call1(&nav, &data).ok()?.dyn_into().ok()?;
        match wasm_bindgen_futures::JsFuture::from(p).await {
            Ok(_) => Some(()),
            // A cancelled share sheet is still "handled": don't also download. Any other refusal
            // (the phone took too long, or doesn't allow it) falls back to a download.
            Err(e) => {
                (Reflect::get(&e, &"name".into()).ok()?.as_string()? == "AbortError").then_some(())
            }
        }
    };
    if shared.await.is_none() {
        download_bytes(filename, bytes, mime);
    }
}

/// Save `blob` as `filename` through a temporary blob URL made in the page.
fn save(filename: &str, blob: &web_sys::Blob) {
    let Ok(url) = web_sys::Url::create_object_url_with_blob(blob) else {
        return;
    };
    if let Ok(a) = document().create_element("a") {
        let a: web_sys::HtmlAnchorElement = a.unchecked_into();
        a.set_href(&url);
        a.set_download(filename);
        let _ = document().body().map(|b| b.append_child(&a));
        a.click();
        a.remove();
    }
    let _ = web_sys::Url::revoke_object_url(&url);
}

/// Ask the browser not to evict our storage (helps on Safari when installed to the home screen).
pub fn request_persistent_storage() {
    let storage = window().navigator().storage();
    let _ = storage.persist();
}
