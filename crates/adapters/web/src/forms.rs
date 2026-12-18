//! Read the page's forms into domain values. Validation messages are for people.

use nanny_app::Profile;
use nanny_domain::{Cents, Date, Hours, PaySettings, WeekInput};
use web_sys::{FormData, HtmlFormElement};

pub struct Fields(FormData);

impl Fields {
    pub fn of(form: &HtmlFormElement) -> Option<Fields> {
        FormData::new_with_form(form).ok().map(Fields)
    }

    pub fn text(&self, name: &str) -> String {
        self.0
            .get(name)
            .as_string()
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    pub fn checked(&self, name: &str) -> bool {
        !self.text(name).is_empty()
    }

    fn hours(&self, name: &str, label: &str) -> Result<Hours, String> {
        let v = self.text(name);
        if v.is_empty() {
            return Ok(Hours::ZERO);
        }
        Hours::parse(&v).ok_or(format!(
            "{label}: \"{v}\" is not a number of hours (up to 2 decimals)."
        ))
    }

    fn percent_bp(&self, name: &str, label: &str) -> Result<u32, String> {
        let v = self.text(name);
        // "1.3" percent, parsed as hundredths, is 130 basis points.
        Hours::parse(&v)
            .map(|h| h.0)
            .ok_or(format!("{label}: \"{v}\" is not a percentage like 1.3."))
    }
}

pub fn week(f: &Fields) -> Result<WeekInput, String> {
    let d = f.text("pay_date");
    let pay_date = Date::parse(&d).ok_or("Pick the pay date.")?;
    let sent = f.text("amount_sent");
    let amount_sent = if sent.is_empty() {
        None
    } else {
        Some(Cents::parse(&sent).ok_or(format!("Amount sent: \"{sent}\" is not an amount."))?)
    };
    Ok(WeekInput {
        pay_date,
        hours: f.hours("hours", "Hours worked")?,
        daily_overtime: f.hours("daily_overtime", "Hours past 9 in a day")?,
        sick_hours_used: f.hours("sick_hours_used", "Sick hours used")?,
        amount_sent,
        note: f.text("note"),
    })
}

pub fn profile(f: &Fields) -> Result<Profile, String> {
    let rate = f.text("hourly_rate");
    let hourly_rate =
        Cents::parse(&rate).ok_or(format!("Hourly rate: \"{rate}\" is not an amount."))?;
    let allow = f.text("ca_allowances");
    let ca_allowances: u8 = allow
        .parse()
        .map_err(|_| format!("California allowances: \"{allow}\" is not a whole number."))?;
    Ok(Profile {
        employee_name: f.text("employee_name"),
        employer_name: f.text("employer_name"),
        pay: PaySettings {
            hourly_rate,
            sdi_bp: f.percent_bp("sdi", "CA SDI")?,
            withhold_federal: f.checked("withhold_federal"),
            withhold_california: f.checked("withhold_california"),
            ca_allowances,
            ca_ui_bp: f.percent_bp("ca_ui", "CA UI rate")?,
        },
    })
}
