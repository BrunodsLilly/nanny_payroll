//! Rendering shared by the driving adapters and the file archive: the pay statement and the
//! year summary as Maud HTML, self-contained HTML files of both, and the pay-run CSV.
//! Pure functions of domain values; no I/O.

pub mod csv;
mod html;

pub use html::{employer, hrs, minus, pct, row, signed, slip, statement, year};

use maud::{DOCTYPE, Html, html};
use nanny_app::Profile;
use nanny_domain::{PayRun, Totals, YearSummary};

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

/// The pay statement for one run, as a file.
pub fn statement_file(run: &PayRun, profile: &Profile, ytd: &Totals) -> String {
    page(
        &format!("Pay statement {}", run.input.pay_date),
        statement(run, profile, ytd, html! {}),
    )
}

/// The year summary, as a file.
pub fn year_file(sum: &YearSummary) -> String {
    page(&format!("{} summary", sum.year), year(sum, None))
}
