//! The pay-run CSV: the columns `nanny_app::csv` imports, then the calculated results.
//! Amounts are plain decimals (`1234.50`), hours as entered (`32.5`), so the file opens in a
//! spreadsheet and imports back.

use nanny_domain::{Cents, Hours, PayRun};

/// Columns `nanny_app::csv::parse` reads, in this order.
pub const INPUT_COLUMNS: [&str; 8] = [
    "pay_date",
    "hours",
    "daily_overtime",
    "sick_hours_used",
    "bonus",
    "amount_sent",
    "hourly_rate",
    "note",
];

/// Result columns after the input ones.
pub const RESULT_COLUMNS: [&str; 18] = [
    "gross",
    "social_security",
    "medicare",
    "sdi",
    "federal_income_tax",
    "california_income_tax",
    "withheld",
    "net",
    "employer_social_security",
    "employer_medicare",
    "futa",
    "ca_ui",
    "ca_ett",
    "set_aside",
    "regular_hours",
    "overtime_hours",
    "sick_hours_accrued",
    "id",
];

fn money(c: Cents) -> String {
    let sign = if c.0 < 0 { "-" } else { "" };
    let a = c.0.unsigned_abs();
    format!("{sign}{}.{:02}", a / 100, a % 100)
}

fn hours(h: Hours) -> String {
    h.to_string()
}

fn field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// One header line and one line per run, in the order given. Lines end with `\n`.
pub fn pay_runs(runs: &[PayRun]) -> String {
    let mut out = String::new();
    let header: Vec<&str> = INPUT_COLUMNS
        .iter()
        .chain(&RESULT_COLUMNS)
        .copied()
        .collect();
    out.push_str(&header.join(","));
    out.push('\n');
    for r in runs {
        let x = &r.result;
        let cells = [
            r.input.pay_date.to_string(),
            hours(r.input.hours),
            hours(r.input.daily_overtime),
            hours(r.input.sick_hours_used),
            money(r.input.bonus),
            r.input.amount_sent.map(money).unwrap_or_default(),
            money(r.settings.hourly_rate),
            r.input.note.clone(),
            money(x.gross),
            money(x.social_security),
            money(x.medicare),
            money(x.sdi),
            money(x.federal_income_tax),
            money(x.california_income_tax),
            money(x.withheld),
            money(x.net),
            money(x.employer_social_security),
            money(x.employer_medicare),
            money(x.futa),
            money(x.ca_ui),
            money(x.ca_ett),
            money(x.set_aside),
            hours(x.regular_hours),
            hours(x.overtime_hours),
            hours(x.sick_hours_accrued),
            r.id.clone(),
        ];
        let line: Vec<String> = cells.iter().map(|c| field(c)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanny_domain::{Date, PayResult, PaySettings, WeekInput};

    #[test]
    fn imports_back_and_quotes_what_needs_it() {
        let run = PayRun {
            id: "run-0001".into(),
            input: WeekInput {
                pay_date: Date::new(2026, 1, 9).unwrap(),
                hours: Hours(3250),
                amount_sent: Some(Cents(-5)),
                note: "late, \"short\" week".into(),
                ..WeekInput::default()
            },
            settings: PaySettings {
                hourly_rate: Cents(2550),
                ..PaySettings::default()
            },
            result: PayResult {
                gross: Cents(123_456_789),
                ..PayResult::default()
            },
        };
        let text = pay_runs(std::slice::from_ref(&run));
        let rows = nanny_app::csv::parse(&text).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].input, run.input);
        assert_eq!(rows[0].hourly_rate, Some(Cents(2550)));
        assert!(text.contains(",\"late, \"\"short\"\" week\",1234567.89,"));
        assert_eq!(text.lines().next().unwrap().split(',').count(), 26);
    }

    #[test]
    fn a_bonus_exports_after_the_sick_hours_and_imports_back() {
        let run = PayRun {
            id: "run-0001".into(),
            input: WeekInput {
                pay_date: Date::new(2026, 1, 9).unwrap(),
                hours: Hours(4000),
                sick_hours_used: Hours(150),
                bonus: Cents(100_050),
                ..WeekInput::default()
            },
            settings: PaySettings::default(),
            result: PayResult::default(),
        };
        let text = pay_runs(std::slice::from_ref(&run));
        assert!(text.starts_with("pay_date,hours,daily_overtime,sick_hours_used,bonus,"));
        assert!(text.contains("\n2026-01-09,40,0,1.5,1000.50,"), "{text}");
        assert_eq!(nanny_app::csv::parse(&text).unwrap()[0].input, run.input);
    }

    #[test]
    fn header_only_when_empty() {
        assert_eq!(pay_runs(&[]).lines().count(), 1);
    }
}
