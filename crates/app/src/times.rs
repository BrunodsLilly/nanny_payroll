//! Arrival and departure times as CSV: a record for a spreadsheet, and the way to carry times
//! from the phone used at the door to the browser that holds the pay weeks.
//!
//! Columns: `date` (required to import), `arrived`, `left`, `expected`, `note`; then
//! `minutes_worked` and `minutes_late`, which import ignores. Times are 24-hour `HH:MM`.

use crate::csv::split;
use nanny_domain::{Date, TimeOfDay, Workday};

pub const HEADER: &str = "date,arrived,left,expected,note,minutes_worked,minutes_late";

/// One header line and one line per day, in the order given.
pub fn to_csv(days: &[Workday]) -> String {
    let mut out = format!("{HEADER}\n");
    let time = |t: Option<TimeOfDay>| t.map(|t| t.to_string()).unwrap_or_default();
    let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
    for d in days {
        // One line per day: the import reads line by line.
        let note = d.note.replace(['\n', '\r'], " ").replace('"', "\"\"");
        out.push_str(&format!(
            "{},{},{},{},\"{note}\",{},{}\n",
            d.date,
            time(d.arrived),
            time(d.left),
            time(d.expected),
            number(d.minutes()),
            number(d.minutes_late()),
        ));
    }
    out
}

/// Parse the whole file or report the first bad line (1-based, header is line 1).
pub fn parse(text: &str) -> Result<Vec<Workday>, String> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let (_, header) = lines.next().ok_or("The file is empty.")?;
    let cols: Vec<String> = split(header)
        .iter()
        .map(|c| c.trim().trim_start_matches('\u{feff}').to_lowercase())
        .collect();
    let find = |name: &str| cols.iter().position(|c| c == name);
    let date = find("date").ok_or("This is not a times file: the header needs a date column.")?;
    let (arrived, left) = (find("arrived"), find("left"));
    let (expected, note) = (find("expected"), find("note"));
    let mut out = Vec::new();
    for (i, line) in lines {
        let n = i + 1;
        let f = split(line);
        let get = |c: Option<usize>| c.and_then(|c| f.get(c)).map(|s| s.trim()).unwrap_or("");
        let time = |c: Option<usize>, what: &str| match get(c) {
            "" => Ok(None),
            v => TimeOfDay::parse(v).map(Some).ok_or(format!(
                "Line {n}: {what} \"{v}\" is not a time like 08:30."
            )),
        };
        let d = get(Some(date));
        out.push(Workday {
            date: Date::parse(d).ok_or(format!(
                "Line {n}: date \"{d}\" is not a date (use 2026-01-09)."
            ))?,
            arrived: time(arrived, "arrived")?,
            left: time(left, "left")?,
            expected: time(expected, "expected")?,
            note: get(note).to_string(),
        });
    }
    if out.is_empty() {
        return Err("The file has a header but no days.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_writes() {
        let days = vec![
            Workday {
                date: Date::new(2026, 3, 2).unwrap(),
                arrived: TimeOfDay::new(8, 12),
                left: TimeOfDay::new(16, 0),
                expected: TimeOfDay::new(8, 0),
                note: "traffic, \"again\"".into(),
            },
            Workday {
                date: Date::new(2026, 3, 3).unwrap(),
                arrived: TimeOfDay::new(8, 0),
                left: None,
                expected: None,
                note: String::new(),
            },
        ];
        let text = to_csv(&days);
        assert!(text.contains(",468,12\n"), "{text}");
        assert_eq!(parse(&text).unwrap(), days);
    }

    #[test]
    fn reports_bad_files() {
        assert!(parse("").is_err());
        assert!(
            parse("pay_date,hours\n2026-01-09,40")
                .unwrap_err()
                .contains("times file")
        );
        assert!(
            parse("date,arrived\n2026-01-09,late")
                .unwrap_err()
                .starts_with("Line 2")
        );
        assert!(parse("date\n").is_err());
    }
}
