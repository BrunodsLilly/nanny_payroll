//! Rendering for the driving adapters and the file archive: documents from `nanny_document` as
//! Maud HTML (in a page, with the driver's slots) and as self-contained HTML files (the
//! [`HtmlRenderer`] adapter of the `DocumentRenderer` port), and the pay-run CSV. Pure
//! functions; no I/O.

pub mod csv;
mod html;

pub use html::{block, html};

use maud::{DOCTYPE, Html, html};
use nanny_document::{Document, DocumentRenderer, Rendered};

const PAGE_CSS: &str = include_str!("page.css");

/// A complete, self-contained HTML document: inline CSS, no scripts, no outside links.
pub fn page(title: &str, body: Html) -> String {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                style { (Html::from_already_escaped(PAGE_CSS.to_string())) }
            }
            body { main { (body) } }
        }
    }
    .into_string()
}

/// Documents as self-contained HTML files ([`page`]); slots render nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct HtmlRenderer;

impl DocumentRenderer for HtmlRenderer {
    fn render(&self, doc: &Document) -> Rendered {
        Rendered {
            bytes: page(&doc.title, html::html(doc, &[])).into_bytes(),
            mime: "text/html",
            extension: "html",
        }
    }
}
