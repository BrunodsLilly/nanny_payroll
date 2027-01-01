//! Import past pay weeks from a simple CSV, for history kept elsewhere.
//!
//! Header row required. Columns, in any order (case-insensitive; extra columns are ignored):
//! `pay_date` (required), `hours`, `daily_overtime`, `sick_hours_used`, `bonus`,
//! `amount_sent`, `hourly_rate` (defaults to the rate in Settings), `note`, `period_start`, `period_end`.

use nanny_domain::{Cents, Date, Hours, WeekInput};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvRow {
    pub input: WeekInput,
    pub hourly_rate: Option<Cents>,
}

/// Parse the whole file or report the first bad line (1-based, header is line 1).
pub fn parse(text: &str) -> Result<Vec<CsvRow>, String> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let (_, header) = lines.next().ok_or("The file is empty.")?;
    let cols: Vec<String> = split(header)
        .iter()
        .map(|c| c.trim().to_lowercase())
        .collect();
    let find = |name: &str| cols.iter().position(|c| c == name);
    let date_col = find("pay_date").ok_or("The header needs a pay_date column.")?;
    let (h, dot, sick, bonus, sent, rate, note) = (
        find("hours"),
        find("daily_overtime"),
        find("sick_hours_used"),
        find("bonus"),
        find("amount_sent"),
        find("hourly_rate"),
        find("note"),
    );
    let (ps, pe) = (find("period_start"), find("period_end"));
    let mut out = Vec::new();
    for (i, line) in lines {
        let n = i + 1;
        let f = split(line);
        let get = |c: Option<usize>| c.and_then(|c| f.get(c)).map(|s| s.trim()).unwrap_or("");
        let hours_of = |c: Option<usize>, what: &str| -> Result<Hours, String> {
            let v = get(c);
            if v.is_empty() {
                return Ok(Hours::ZERO);
            }
            Hours::parse(v).ok_or(format!(
                "Line {n}: {what} \"{v}\" is not a number of hours."
            ))
        };
        let money_of = |c: Option<usize>, what: &str| -> Result<Option<Cents>, String> {
            let v = get(c);
            if v.is_empty() {
                return Ok(None);
            }
            Cents::parse(v)
                .map(Some)
                .ok_or(format!("Line {n}: {what} \"{v}\" is not an amount."))
        };
        let date_of = |c: Option<usize>, what: &str| -> Result<Option<Date>, String> {
            let v = get(c);
            if v.is_empty() {
                return Ok(None);
            }
            Date::parse(v)
                .map(Some)
                .ok_or(format!("Line {n}: {what} \"{v}\" is not a date."))
        };
        let d = get(Some(date_col));
        let pay_date = Date::parse(d).ok_or(format!(
            "Line {n}: pay_date \"{d}\" is not a date (use 2026-01-09)."
        ))?;
        out.push(CsvRow {
            input: WeekInput {
                pay_date,
                hours: hours_of(h, "hours")?,
                daily_overtime: hours_of(dot, "daily_overtime")?,
                sick_hours_used: hours_of(sick, "sick_hours_used")?,
                bonus: money_of(bonus, "bonus")?.unwrap_or(Cents::ZERO),
                amount_sent: money_of(sent, "amount_sent")?,
                note: get(note).to_string(),
                period_start: date_of(ps, "period_start")?,
                period_end: date_of(pe, "period_end")?,
            },
            hourly_rate: money_of(rate, "hourly_rate")?,
        });
    }
    if out.is_empty() {
        return Err("The file has a header but no rows.".into());
    }
    Ok(out)
}

/// Split one CSV line, honouring double quotes.
pub(crate) fn split(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rows() {
        let t = "Pay_Date,hours,amount_sent,note\n2026-01-09,40,\"1,000.00\",\"first, week\"\n\n1/16/2026,32.5,,\n";
        let rows = parse(t).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].input.amount_sent, Some(Cents(100_000)));
        assert_eq!(rows[0].input.note, "first, week");
        assert_eq!(rows[1].input.hours, Hours(3250));
        assert_eq!(rows[1].input.amount_sent, None);
    }

    #[test]
    fn reports_bad_lines() {
        assert!(parse("hours\n40").unwrap_err().contains("pay_date"));
        assert!(
            parse("pay_date,hours\n2026-01-09,x")
                .unwrap_err()
                .starts_with("Line 2")
        );
        assert!(parse("pay_date\n").is_err());
    }
}
