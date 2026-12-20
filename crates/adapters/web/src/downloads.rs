//! Downloads: a statement, a year summary, a year of statements and the year's tax forms as
//! PDF, and a year's pay runs as CSV, made in the page from the use cases' read models and
//! offered as files. Nothing is sent anywhere.

use nanny_app::{AppError, Statement};
use nanny_archive_files::layout::safe;
use nanny_document::DocumentRenderer;
use nanny_render_pdf::PdfRenderer;

thread_local! {
    /// The PDF renderer, built on first use (it parses the embedded fonts).
    static PDF: PdfRenderer = PdfRenderer::new();
}

/// The PDF renderer, for the archive too.
pub fn pdf_renderer() -> PdfRenderer {
    PDF.with(Clone::clone)
}

/// `Pay statement <pay date> <run id>.pdf`
pub fn statement_name(st: &Statement) -> String {
    format!(
        "Pay statement {} {}.pdf",
        st.run.input.pay_date,
        safe(&st.run.id)
    )
}

/// `Year summary <year>.pdf`
pub fn year_name(year: i32) -> String {
    format!("Year summary {year}.pdf")
}

/// `Pay statements <year>.pdf`
pub fn statements_name(year: i32) -> String {
    format!("Pay statements {year}.pdf")
}

/// `W-2 <year> employee copies.pdf`
pub fn w2_copies_name(year: i32) -> String {
    format!("W-2 {year} employee copies.pdf")
}

/// `W-2 W-3 entry sheet <year>.pdf`
pub fn w2_entry_sheet_name(year: i32) -> String {
    format!("W-2 W-3 entry sheet {year}.pdf")
}

/// `Pay runs <year>.csv`
pub fn csv_name(year: i32) -> String {
    format!("Pay runs {year}.csv")
}

fn offer_pdf(name: &str, doc: &nanny_document::Document) {
    let file = PDF.with(|p| p.render(doc));
    crate::platform::download_bytes(name, &file.bytes, file.mime);
}

pub async fn statement(id: &str) -> Result<(), AppError> {
    let st = crate::app().statement(id).await?;
    offer_pdf(&statement_name(&st), &nanny_document::statement(&st));
    Ok(())
}

/// The employee's copy (no private note), to the share sheet.
pub async fn share_statement(id: &str) -> Result<(), AppError> {
    let st = crate::app().statement(id).await?;
    let file = PDF.with(|p| p.render(&nanny_document::statement_for_employee(&st)));
    crate::platform::share_or_download(&statement_name(&st), &file.bytes, file.mime).await;
    Ok(())
}

pub async fn year(y: i32) -> Result<(), AppError> {
    let rep = crate::app().year_report(y).await?;
    offer_pdf(&year_name(y), &nanny_document::year(&rep));
    Ok(())
}

pub async fn statements(y: i32) -> Result<(), AppError> {
    let rep = crate::app().year_report(y).await?;
    offer_pdf(&statements_name(y), &nanny_document::statements(&rep));
    Ok(())
}

/// The year's W-2 employee copies; a year with no runs offers nothing.
pub async fn w2_copies(y: i32) -> Result<(), AppError> {
    if let Some(f) = crate::app().tax_forms(y).await? {
        offer_pdf(&w2_copies_name(y), &nanny_document::w2_employee_copies(&f));
    }
    Ok(())
}

/// The year's W-2 and W-3 entry sheet; a year with no runs offers nothing.
pub async fn w2_entry_sheet(y: i32) -> Result<(), AppError> {
    if let Some(f) = crate::app().tax_forms(y).await? {
        offer_pdf(&w2_entry_sheet_name(y), &nanny_document::w2_entry_sheet(&f));
    }
    Ok(())
}

pub async fn csv(y: i32) -> Result<(), AppError> {
    let rep = crate::app().year_report(y).await?;
    let text = nanny_render::csv::pay_runs(&rep.runs());
    crate::platform::download(&csv_name(y), &text, "text/csv");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanny_document::test_support;

    #[test]
    fn file_names() {
        let mut st = test_support::year(1).statements.remove(0);
        assert_eq!(statement_name(&st), "Pay statement 2026-01-02 run-0001.pdf");
        st.run.id = "a/b c".into();
        assert_eq!(statement_name(&st), "Pay statement 2026-01-02 a_b_c.pdf");
        assert_eq!(year_name(2026), "Year summary 2026.pdf");
        assert_eq!(statements_name(2026), "Pay statements 2026.pdf");
        assert_eq!(csv_name(2026), "Pay runs 2026.csv");
    }

    #[test]
    fn tax_form_file_names() {
        assert_eq!(w2_copies_name(2026), "W-2 2026 employee copies.pdf");
        assert_eq!(w2_entry_sheet_name(2026), "W-2 W-3 entry sheet 2026.pdf");
    }
}
