//! The few text helpers the documents need on top of the domain's `Display` (which stays the
//! only formatter of money, hours and dates).

use nanny_domain::{Cents, Date, Hours};

/// Basis points as a percent: 130 is "1.3%".
pub fn pct(bp: u32) -> String {
    let s = Hours(bp).to_string();
    format!("{s}%")
}

/// Hours with their unit: "1 hour", "6.5 hours".
pub fn hrs(h: Hours) -> String {
    let s = h.to_string();
    if s == "1" {
        "1 hour".into()
    } else {
        format!("{s} hours")
    }
}

/// An amount with its sign: "+$1.00", "-$1.00", "$0.00".
pub fn signed(c: Cents) -> String {
    if c.0 > 0 {
        format!("+{c}")
    } else {
        c.to_string()
    }
}

/// An amount as SSA's W-2 Online takes it: no dollar sign or commas, "60078.00".
pub fn plain(c: Cents) -> String {
    let sign = if c.0 < 0 { "-" } else { "" };
    let a = c.0.unsigned_abs();
    format!("{sign}{}.{:02}", a / 100, a % 100)
}

/// A deduction, with a minus sign (U+2212).
pub fn minus(c: Cents) -> String {
    format!("−{c}")
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
];

/// A date as people say it: "June 26". Next to a year or a heading that gives the year.
pub fn month_day(d: Date) -> String {
    format!("{} {}", MONTHS[usize::from(d.month) - 1], d.day)
}

/// "Friday, June 26".
pub fn weekday(d: Date) -> String {
    // 1970-01-01 was a Thursday.
    let i = d.days_since_epoch().rem_euclid(7) as usize;
    format!("{}, {}", DAYS[i], month_day(d))
}

/// An inclusive span: "June 20 to 26", "June 27 to July 3".
pub fn span(start: Date, end: Date) -> String {
    if start.year == end.year && start.month == end.month {
        format!("{} to {}", month_day(start), end.day)
    } else {
        format!("{} to {}", month_day(start), month_day(end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_people_say_them() {
        let d = |s: &str| Date::parse(s).unwrap();
        assert_eq!(weekday(d("2026-06-26")), "Friday, June 26");
        assert_eq!(weekday(d("1970-01-01")), "Thursday, January 1");
        assert_eq!(weekday(d("1969-12-31")), "Wednesday, December 31");
        assert_eq!(span(d("2026-06-20"), d("2026-06-26")), "June 20 to 26");
        assert_eq!(span(d("2026-06-27"), d("2026-07-03")), "June 27 to July 3");
        assert_eq!(
            span(d("2026-12-26"), d("2027-01-01")),
            "December 26 to January 1"
        );
    }

    #[test]
    fn helpers() {
        assert_eq!(pct(130), "1.3%");
        assert_eq!(pct(145), "1.45%");
        assert_eq!(hrs(Hours(100)), "1 hour");
        assert_eq!(hrs(Hours(650)), "6.5 hours");
        assert_eq!(hrs(Hours(0)), "0 hours");
        assert_eq!(signed(Cents(100)), "+$1.00");
        assert_eq!(signed(Cents(-100)), "-$1.00");
        assert_eq!(signed(Cents(0)), "$0.00");
        assert_eq!(minus(Cents(8498)), "−$84.98");
    }
}
