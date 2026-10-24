//! htmx front end: the server returns HTML fragments instead of JSON.
//!
//! Same pipeline as the JSON API and the CLI:
//! form -> `PayRequest` -> `into_input()` -> `calculate()`; only the rendering differs.

use axum::{
    Form,
    response::{Html, IntoResponse, Response},
};
use nanny_payroll::{FilingStatus, PayFrequency, PayRequest, PayrollResult, calculate};
use serde::Deserialize;

/// Browsers submit every field as a string, and empty inputs arrive as `""`,
/// which serde cannot read as `Option<f64>`. Parse by hand instead.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct CalcForm {
    gross: String,
    rate: String,
    hours: String,
    overtime_hours: String,
    ytd: String,
    frequency: Option<PayFrequency>,
    filing: Option<FilingStatus>,
    /// Checkbox: present ("on") when checked, absent otherwise.
    include_income_tax_estimates: Option<String>,
}

fn parse_opt(name: &str, s: &str) -> Result<Option<f64>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    s.parse::<f64>()
        .map(Some)
        .map_err(|_| format!("{name} must be a number"))
}

impl CalcForm {
    fn into_request(self) -> Result<PayRequest, String> {
        Ok(PayRequest {
            gross: parse_opt("gross", &self.gross)?,
            rate: parse_opt("rate", &self.rate)?,
            hours: parse_opt("hours", &self.hours)?.unwrap_or(0.0),
            overtime_hours: parse_opt("overtime_hours", &self.overtime_hours)?.unwrap_or(0.0),
            ytd: parse_opt("ytd", &self.ytd)?.unwrap_or(0.0),
            frequency: self.frequency,
            filing: self.filing,
            include_income_tax_estimates: self.include_income_tax_estimates.is_some(),
        })
    }
}

/// POST /htmx/calc. Always 200: htmx does not swap 4xx/5xx responses by default,
/// and validation errors are meant to be shown in the page.
pub async fn calc(Form(form): Form<CalcForm>) -> Response {
    let outcome = form
        .into_request()
        .and_then(|r| r.into_input().map_err(|e| e.to_string()))
        .map(|input| calculate(&input));
    match outcome {
        Ok(result) => Html(render_result(&result)).into_response(),
        Err(msg) => Html(render_error(&msg)).into_response(),
    }
}

/// Only static strings and our own error text reach here, but escape anyway
/// so this stays safe if someone later echoes user input.
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn render_error(msg: &str) -> String {
    format!(r#"<p class="error" role="alert">{}</p>"#, escape(msg))
}

fn row(label: &str, v: f64, class: &str) -> String {
    format!(r#"<tr class="{class}"><td>{label}</td><td>${v:.2}</td></tr>"#)
}

/// Zero-valued optional lines (Additional Medicare, income tax estimates) are hidden.
fn optional_row(label: &str, v: f64) -> String {
    if v == 0.0 { String::new() } else { row(label, v, "") }
}

pub fn render_result(r: &PayrollResult) -> String {
    let mut h = String::from("<table>");
    h.push_str(r#"<tr><th colspan="2">Employee</th></tr>"#);
    h.push_str(&row("Gross pay", r.gross, ""));
    h.push_str(&row("Social Security (6.2%)", r.ss_withheld, ""));
    h.push_str(&row("Medicare (1.45%)", r.medicare_withheld, ""));
    h.push_str(&optional_row("Additional Medicare (0.9%)", r.addl_medicare_withheld));
    h.push_str(&row("CA SDI (1.3%)", r.sdi_withheld, ""));
    h.push_str(&optional_row("Est. federal income tax", r.estimated_fed_income_tax));
    h.push_str(&optional_row("Est. CA income tax", r.estimated_ca_income_tax));
    h.push_str(&row("Total withheld", r.total_employee_withholdings, "total"));
    h.push_str(&row("Net pay", r.net_pay, "total"));
    h.push_str(r#"<tr><th colspan="2">Employer</th></tr>"#);
    h.push_str(&row("Social Security match", r.ss_employer, ""));
    h.push_str(&row("Medicare match", r.medicare_employer, ""));
    h.push_str(&row("FUTA", r.futa, ""));
    h.push_str(&row("CA SUI", r.sui, ""));
    h.push_str(&row("CA ETT", r.ett, ""));
    h.push_str(&row("Total employer taxes", r.total_employer_taxes, "total"));
    h.push_str(&row("Total employer cost", r.total_employer_cost, "total"));
    h.push_str("</table>");
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(gross: &str) -> CalcForm {
        CalcForm { gross: gross.into(), ..Default::default() }
    }

    #[test]
    fn empty_strings_are_none_not_errors() {
        let req = CalcForm { rate: "25".into(), ..Default::default() }.into_request().unwrap();
        assert_eq!(req.gross, None);
        assert_eq!(req.rate, Some(25.0));
        assert_eq!(req.hours, 0.0);
    }

    #[test]
    fn garbage_number_reports_field() {
        let e = form("12abc").into_request().unwrap_err();
        assert_eq!(e, "gross must be a number");
    }

    #[test]
    fn checkbox_presence_means_true() {
        let on = CalcForm { include_income_tax_estimates: Some("on".into()), ..Default::default() };
        assert!(on.into_request().unwrap().include_income_tax_estimates);
        assert!(!CalcForm::default().into_request().unwrap().include_income_tax_estimates);
    }

    #[test]
    fn error_fragment_is_escaped() {
        assert_eq!(render_error("<b>"), r#"<p class="error" role="alert">&lt;b&gt;</p>"#);
    }
}
