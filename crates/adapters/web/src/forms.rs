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

#[cfg(test)]
mod tests {
    //! The settings form read through `profile_from`, the pure part of [`profile`].
    use super::*;
    use std::collections::HashMap;

    fn form(extra: &[(&str, &str)]) -> HashMap<String, String> {
        let mut m: HashMap<String, String> = [
            ("hourly_rate", "28.50"),
            ("sdi", "1.3"),
            ("ca_ui", "3.4"),
            ("ca_allowances", "1"),
            ("employer_name", "Test Household"),
            ("employee_name", "Test Employee"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        for (k, v) in extra {
            m.insert(k.to_string(), v.to_string());
        }
        m
    }

    fn read(m: &HashMap<String, String>) -> Result<Profile, String> {
        profile_from(&|name: &str| m.get(name).cloned().unwrap_or_default())
    }

    const FULL: [(&str, &str); 11] = [
        ("employer_ein", "00-0000000"),
        ("employer_street", "1 Test Street"),
        ("employer_city", "Testville"),
        ("employer_state", "CA"),
        ("employer_zip", "90000"),
        ("employer_state_id", "00000000"),
        ("employee_street", "1 Test Street"),
        ("employee_city", "Testville"),
        ("employee_state", "CA"),
        ("employee_zip", "90000"),
        ("employee_ssn_last4", "0000"),
    ];

    #[test]
    fn identity_fields_are_optional() {
        let p = read(&form(&[])).unwrap();
        assert_eq!(p.employer_ein, None);
        assert_eq!(p.employer_address, None);
        assert_eq!(p.employee_address, None);
        assert_eq!(p.employee_ssn_last4, None);
        assert_eq!(p.employer_state_id, None);
        assert!(!p.employee_lives_in);
    }

    #[test]
    fn identity_fields_read_into_domain_values() {
        let mut extra = FULL.to_vec();
        extra.push(("employee_lives_in", "1"));
        let p = read(&form(&extra)).unwrap();
        assert_eq!(p.employer_ein.unwrap().to_string(), "00-0000000");
        assert_eq!(
            p.employer_address.unwrap().to_string(),
            "1 Test Street, Testville, CA 90000"
        );
        assert_eq!(
            p.employee_address.unwrap().to_string(),
            "1 Test Street, Testville, CA 90000"
        );
        assert_eq!(p.employee_ssn_last4.unwrap().to_string(), "XXX-XX-0000");
        assert_eq!(p.employer_state_id.as_deref(), Some("00000000"));
        assert!(p.employee_lives_in);
    }

    #[test]
    fn bad_identity_values_are_refused_with_a_message() {
        for (field, value, words) in [
            ("employer_ein", "00-000000", "EIN"),
            ("employee_ssn_last4", "00000", "last 4"),
            ("employer_zip", "9000", "Employer address"),
            ("employee_state", "California", "Employee address"),
            (
                "employer_state_id",
                "0000000a",
                "EDD employer account number",
            ),
        ] {
            let mut extra = FULL.to_vec();
            extra.retain(|(k, _)| *k != field);
            extra.push((field, value));
            let err = read(&form(&extra)).unwrap_err();
            assert!(err.contains(words), "{field}={value:?}: {err}");
        }
    }

    #[test]
    fn a_partly_filled_address_is_refused() {
        let err = read(&form(&[("employee_street", "1 Test Street")])).unwrap_err();
        assert!(err.contains("Employee address"), "{err}");
    }
}
