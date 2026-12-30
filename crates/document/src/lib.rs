//! Nanny payroll documents: the pay statement, the year summary and a year of statements as a
//! format-neutral [`Document`], built from the read models of `nanny_app`, and the
//! [`DocumentRenderer`] port that turns one into a file (HTML in `nanny_render`, PDF later).
//!
//! Knows no HTML or PDF. Money is integer cents until it becomes text here, only through
//! `Cents`'s `Display` and the helpers in [`format`].

mod build;
pub mod format;
mod model;
mod tax;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use build::{employer, slip, statement, statement_for_employee, statements, year};
pub use format::{hrs, minus, month_day, pct, plain, signed, span, weekday};
pub use model::{
    Align, Block, Cell, Document, Grid, GridRow, Kind, Line, LineKind, Run, Slot, Styles, Text,
};
pub use tax::{w2_employee_copies, w2_entry_sheet};

/// A rendered file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    /// Without the dot: "html", "pdf".
    pub extension: &'static str,
}

/// Port: turns a document into a file. Synchronous and pure (no I/O, no clock, no
/// randomness): the same document always gives the same bytes. Slots render nothing.
pub trait DocumentRenderer {
    fn render(&self, doc: &Document) -> Rendered;
}

#[cfg(test)]
mod tests;
