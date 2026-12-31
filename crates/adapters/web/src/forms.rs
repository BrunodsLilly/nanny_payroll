//! Read the page's forms into domain values. Validation messages are for people.

use nanny_app::Profile;
use nanny_domain::{
    Address, Cents, Date, EddAccount, Ein, Hours, PaySettings, SsnLast4, TimeOfDay, WeekInput,
    Workday,
};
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

    fn hours(&self, name: &str, label: &str) -> Result<Hours, String> {
        let v = self.text(name);
        if v.is_empty() {
            return Ok(Hours::ZERO);
        }
        Hours::parse(&v).ok_or(format!(
            "{label}: \"{v}\" is not a number of hours (up to 2 decimals)."
        ))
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
    let bonus = f.text("bonus");
    let bonus = if bonus.is_empty() {
        Cents::ZERO
    } else {
        Cents::parse(&bonus).ok_or(format!("Bonus: \"{bonus}\" is not an amount."))?
    };
    Ok(WeekInput {
        pay_date,
        hours: f.hours("hours", "Hours worked")?,
        daily_overtime: f.hours("daily_overtime", "Hours past 9 in a day")?,
        sick_hours_used: f.hours("sick_hours_used", "Sick hours used")?,
        bonus,
        amount_sent,
        note: f.text("note"),
        period_start: optional_date(f, "period_start", "Pay period start")?,
        period_end: optional_date(f, "period_end", "Pay period end")?,
    })
}

/// Only the pay date and period of the pay form, while the rest is still being typed.
pub fn week_dates(f: &Fields) -> Result<WeekInput, String> {
    Ok(WeekInput {
        pay_date: Date::parse(&f.text("pay_date")).ok_or("Pick the pay date.")?,
        period_start: optional_date(f, "period_start", "Pay period start")?,
        period_end: optional_date(f, "period_end", "Pay period end")?,
        ..WeekInput::default()
    })
}

fn optional_date(f: &Fields, name: &str, label: &str) -> Result<Option<Date>, String> {
    let v = f.text(name);
    if v.is_empty() {
        return Ok(None);
    }
    Date::parse(&v)
        .map(Some)
        .ok_or(format!("{label}: \"{v}\" is not a date."))
}

fn optional_time(v: &str, label: &str) -> Result<Option<TimeOfDay>, String> {
    if v.is_empty() {
        return Ok(None);
    }
    TimeOfDay::parse(v)
        .map(Some)
        .ok_or(format!("{label}: \"{v}\" is not a time like 08:30."))
}

/// One day's times, and the date being corrected, if any.
pub fn workday(f: &Fields) -> Result<(Workday, Option<Date>), String> {
    let day = Workday {
        date: Date::parse(&f.text("date")).ok_or("Pick the date.")?,
        arrived: optional_time(&f.text("arrived"), "Arrived")?,
        left: optional_time(&f.text("left"), "Left")?,
        expected: None,
        note: f.text("note"),
    };
    Ok((day, optional_date(f, "editing", "Date")?))
}

pub fn profile(f: &Fields) -> Result<Profile, String> {
    profile_from(&|name: &str| f.text(name))
}

/// The settings form, read through `text` (a field's trimmed value, empty when absent).
pub fn profile_from(text: &dyn Fn(&str) -> String) -> Result<Profile, String> {
    let rate = text("hourly_rate");
    let hourly_rate =
        Cents::parse(&rate).ok_or(format!("Hourly rate: \"{rate}\" is not an amount."))?;
    let allow = text("ca_allowances");
    let ca_allowances: u8 = allow
        .parse()
        .map_err(|_| format!("California allowances: \"{allow}\" is not a whole number."))?;
    let percent_bp = |name: &str, label: &str| {
        let v = text(name);
        // "1.3" percent, parsed as hundredths, is 130 basis points.
        Hours::parse(&v)
            .map(|h| h.0)
            .ok_or(format!("{label}: \"{v}\" is not a percentage like 1.3."))
    };
    // Messages for identity numbers never repeat what was typed.
    let ein = text("employer_ein");
    let employer_ein = if ein.is_empty() {
        None
    } else {
        Some(Ein::parse(&ein).ok_or("Employer EIN: enter 9 digits, like 00-0000000.")?)
    };
    let last4 = text("employee_ssn_last4");
    let employee_ssn_last4 = if last4.is_empty() {
        None
    } else {
        Some(SsnLast4::parse(&last4).ok_or("Employee SSN last 4: enter the last 4 digits only.")?)
    };
    let state_id = text("employer_state_id");
    let employer_state_id = if state_id.is_empty() {
        None
    } else {
        Some(
            EddAccount::parse(&state_id)
                .ok_or("EDD employer account number: enter 8 digits, like 000-0000-0.")?,
        )
    };
    Ok(Profile {
        employee_name: text("employee_name"),
        employer_name: text("employer_name"),
        pay: PaySettings {
            hourly_rate,
            sdi_bp: percent_bp("sdi", "CA SDI")?,
            withhold_federal: !text("withhold_federal").is_empty(),
            withhold_california: !text("withhold_california").is_empty(),
            ca_allowances,
            ca_ui_bp: percent_bp("ca_ui", "CA UI rate")?,
        },
        employer_ein,
        employer_address: address(text, "employer", "Employer address")?,
        employee_address: address(text, "employee", "Employee address")?,
        employee_ssn_last4,
        employer_state_id,
        employee_lives_in: !text("employee_lives_in").is_empty(),
        usual_start: optional_time(&text("usual_start"), "Usual start time")?,
    })
}

/// `<who>_street`, `_city`, `_state` and `_zip`: all empty is no address; otherwise all must
/// make a valid one.
fn address(
    text: &dyn Fn(&str) -> String,
    who: &str,
    label: &str,
) -> Result<Option<Address>, String> {
    let [street, city, state, zip] =
        ["street", "city", "state", "zip"].map(|p| text(&format!("{who}_{p}")));
    if [&street, &city, &state, &zip].iter().all(|s| s.is_empty()) {
        return Ok(None);
    }
    Address::new(&street, &city, &state, &zip)
        .map(Some)
        .ok_or(format!(
            "{label}: fill in the street, city, two-letter state and 5-digit ZIP."
        ))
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
        assert_eq!(p.employer_state_id.unwrap().to_string(), "000-0000-0");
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
    fn identity_number_errors_never_repeat_the_input() {
        for (field, value) in [
            ("employer_ein", "98-765432"),
            ("employee_ssn_last4", "98765"),
            ("employer_state_id", "9876543"),
        ] {
            let mut extra = FULL.to_vec();
            extra.retain(|(k, _)| *k != field);
            extra.push((field, value));
            let err = read(&form(&extra)).unwrap_err();
            assert!(
                !err.contains(value) && !err.contains("9876"),
                "{field}: {err}"
            );
        }
    }

    #[test]
    fn the_usual_start_is_optional() {
        assert_eq!(read(&form(&[])).unwrap().usual_start, None);
        let p = read(&form(&[("usual_start", "08:30")])).unwrap();
        assert_eq!(p.usual_start, TimeOfDay::new(8, 30));
        assert!(read(&form(&[("usual_start", "early")])).is_err());
    }

    #[test]
    fn a_partly_filled_address_is_refused() {
        let err = read(&form(&[("employee_street", "1 Test Street")])).unwrap_err();
        assert!(err.contains("Employee address"), "{err}");
    }
}
