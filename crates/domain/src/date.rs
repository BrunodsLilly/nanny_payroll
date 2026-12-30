//! Calendar dates without a clock. The current date comes in through the app's `Clock` port.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl Date {
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(1900..=9999).contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        if day == 0 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date { year, month, day })
    }

    /// Parse ISO `YYYY-MM-DD`, or US `M/D/YYYY`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some((m, rest)) = s.split_once('/') {
            let (d, y) = rest.split_once('/')?;
            return Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
        }
        let mut it = s.splitn(3, '-');
        let (y, m, d) = (it.next()?, it.next()?, it.next()?);
        if y.len() != 4 {
            return None;
        }
        Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
    }

    /// Days since 1970-01-01 (negative before).
    pub fn days_since_epoch(&self) -> i64 {
        // Howard Hinnant's days_from_civil.
        let y = self.year as i64 - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = self.month as i64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + self.day as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The date `n` days later (earlier when negative). `None` outside years 1900 to 9999.
    pub fn add_days(&self, n: i64) -> Option<Date> {
        let z = self.days_since_epoch() + n + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let y = yoe + era * 400 + i64::from(m <= 2);
        Date::new(i32::try_from(y).ok()?, m, d)
    }

    /// Days after Monday, 0 to 6.
    fn weekday_index(&self) -> i64 {
        // 1970-01-01 was a Thursday.
        (self.days_since_epoch() + 3).rem_euclid(7)
    }

    /// `Mon` to `Sun`.
    pub fn weekday(&self) -> &'static str {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][self.weekday_index() as usize]
    }

    /// The Monday of this date's week.
    pub fn monday(&self) -> Date {
        self.add_days(-self.weekday_index()).unwrap_or(*self)
    }

    /// Calendar quarter, 1 to 4.
    pub fn quarter(&self) -> u8 {
        (self.month - 1) / 3 + 1
    }
}

fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl TryFrom<String> for Date {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Date::parse(&s).ok_or_else(|| format!("not a date: {s}"))
    }
}

impl From<Date> for String {
    fn from(d: Date) -> String {
        d.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dates() {
        assert_eq!(Date::parse("2026-12-18"), Date::new(2026, 12, 18));
        assert_eq!(Date::parse("12/18/2026"), Date::new(2026, 12, 18));
        assert_eq!(Date::parse("2026-02-29"), None);
        assert_eq!(Date::parse("2028-02-29").unwrap().to_string(), "2028-02-29");
        assert_eq!(Date::parse("nope"), None);
    }

    #[test]
    fn day_arithmetic() {
        let d = Date::parse("2026-03-01").unwrap();
        assert_eq!(d.add_days(-1).unwrap().to_string(), "2026-02-28");
        assert_eq!(
            Date::parse("2028-03-01")
                .unwrap()
                .add_days(-1)
                .unwrap()
                .to_string(),
            "2028-02-29"
        );
        assert_eq!(
            Date::parse("2026-12-31")
                .unwrap()
                .add_days(1)
                .unwrap()
                .to_string(),
            "2027-01-01"
        );
        assert_eq!(Date::parse("1970-01-01").unwrap().days_since_epoch(), 0);
        assert_eq!(
            Date::parse("2026-12-18").unwrap().days_since_epoch(),
            20_805
        );
        for n in [-400, -1, 0, 1, 59, 365, 1000] {
            assert_eq!(
                d.add_days(n).unwrap().days_since_epoch() - d.days_since_epoch(),
                n
            );
        }
    }

    #[test]
    fn weekdays() {
        let d = |s| Date::parse(s).unwrap();
        assert_eq!(d("1970-01-01").weekday(), "Thu");
        assert_eq!(d("2026-12-30").weekday(), "Wed");
        assert_eq!(d("1969-12-28").weekday(), "Sun");
        assert_eq!(d("2027-01-03").monday(), d("2026-12-28"));
        assert_eq!(d("2026-12-28").monday(), d("2026-12-28"));
    }

    #[test]
    fn quarters() {
        assert_eq!(Date::parse("2026-03-31").unwrap().quarter(), 1);
        assert_eq!(Date::parse("2026-04-01").unwrap().quarter(), 2);
        assert_eq!(Date::parse("2026-12-01").unwrap().quarter(), 4);
    }
}
