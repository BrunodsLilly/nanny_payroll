//! Arrival and departure times: one [`Workday`] per date, how late it began, and what a pay
//! period's days add up to. Times are the household's local wall clock, to the minute.

use crate::date::Date;
use crate::money::Hours;
use crate::run::DomainError;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Daily overtime starts after this many minutes (9 hours, California personal attendants).
const DAILY_OVERTIME_AFTER: u32 = 9 * 60;

/// A time of day, in minutes after midnight. Written `HH:MM` (24 hours) in files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TimeOfDay(u16);

impl TimeOfDay {
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then(|| TimeOfDay(u16::from(hour) * 60 + u16::from(minute)))
    }

    /// Parse `HH:MM` or `H:MM`, 24 hours. Seconds, which some browsers add, are dropped.
    pub fn parse(s: &str) -> Option<Self> {
        let mut it = s.trim().split(':');
        let (h, m) = (it.next()?, it.next()?);
        if let Some(sec) = it.next() {
            sec.parse::<f32>()
                .ok()
                .filter(|s| (0.0..60.0).contains(s))?;
        }
        if it.next().is_some() || m.len() != 2 {
            return None;
        }
        TimeOfDay::new(h.parse().ok()?, m.parse().ok()?)
    }

    pub fn minutes(self) -> u32 {
        u32::from(self.0)
    }

    /// `7:05 AM`, for people.
    pub fn clock(self) -> String {
        let (h, m) = (self.0 / 60, self.0 % 60);
        let half = if h < 12 { "AM" } else { "PM" };
        let h = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h}:{m:02} {half}")
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.0 / 60, self.0 % 60)
    }
}

impl TryFrom<String> for TimeOfDay {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        TimeOfDay::parse(&s).ok_or_else(|| format!("not a time: {s}"))
    }
}

impl From<TimeOfDay> for String {
    fn from(t: TimeOfDay) -> String {
        t.to_string()
    }
}

/// One day at work. A day in progress, or one with a forgotten tap, lacks a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workday {
    pub date: Date,
    #[serde(default)]
    pub arrived: Option<TimeOfDay>,
    #[serde(default)]
    pub left: Option<TimeOfDay>,
    /// The agreed start that day, kept with the day so a later change of schedule doesn't
    /// rewrite history. `None`: no start was set, so the day is neither late nor on time.
    #[serde(default)]
    pub expected: Option<TimeOfDay>,
    #[serde(default)]
    pub note: String,
}

impl Workday {
    pub fn validate(&self) -> Result<(), DomainError> {
        match (self.arrived, self.left) {
            (None, None) => Err(DomainError::NoTimes),
            (Some(a), Some(l)) if l <= a => Err(DomainError::LeftBeforeArriving),
            _ => Ok(()),
        }
    }

    /// Minutes worked, once both times are known.
    pub fn minutes(&self) -> Option<u32> {
        let (a, l) = (self.arrived?, self.left?);
        l.minutes().checked_sub(a.minutes())
    }

    /// Minutes after the agreed start; 0 is on time or early. `None` when either is unknown.
    pub fn minutes_late(&self) -> Option<u32> {
        let (a, e) = (self.arrived?, self.expected?);
        Some(a.minutes().saturating_sub(e.minutes()))
    }
}

/// How punctual a set of days was. Days without an arrival or an agreed start don't count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Punctuality {
    pub days: u32,
    pub late_days: u32,
    pub minutes_late: u32,
}

impl Punctuality {
    pub fn of<'a>(days: impl IntoIterator<Item = &'a Workday>) -> Self {
        let mut p = Punctuality::default();
        for late in days.into_iter().filter_map(Workday::minutes_late) {
            p.days += 1;
            p.late_days += u32::from(late > 0);
            p.minutes_late += late;
        }
        p
    }
}

/// What the recorded days of a pay period add up to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkedTime {
    /// Days with both times.
    pub days: u32,
    pub hours: Hours,
    /// Of those, hours past 9 in a day.
    pub daily_overtime: Hours,
    /// Days missing a time, left out of the hours.
    pub incomplete: Vec<Date>,
}

impl WorkedTime {
    /// Days from `start` to `end`, both included. Minutes are added up first, then rounded up
    /// to the next hundredth of an hour, so rounding never pays less than was worked.
    pub fn between(days: &[Workday], start: Date, end: Date) -> Self {
        let (mut total, mut over) = (0, 0);
        let mut t = WorkedTime::default();
        for d in days.iter().filter(|d| (start..=end).contains(&d.date)) {
            match d.minutes() {
                Some(m) => {
                    t.days += 1;
                    total += m;
                    over += m.saturating_sub(DAILY_OVERTIME_AFTER);
                }
                None => t.incomplete.push(d.date),
            }
        }
        t.incomplete.sort_unstable();
        t.hours = Hours((total * 100).div_ceil(60));
        t.daily_overtime = Hours((over * 100).div_ceil(60));
        t
    }
}

/// The days of one Monday-to-Sunday week, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkWeek {
    pub monday: Date,
    pub days: Vec<Workday>,
}

impl WorkWeek {
    pub fn minutes(&self) -> u32 {
        self.days.iter().filter_map(Workday::minutes).sum()
    }
}

/// Days grouped by week, newest first.
pub fn by_week(days: &[Workday]) -> Vec<WorkWeek> {
    let mut days = days.to_vec();
    days.sort_by_key(|d| std::cmp::Reverse(d.date));
    let mut weeks: Vec<WorkWeek> = Vec::new();
    for d in days {
        let monday = d.date.monday();
        match weeks.last_mut() {
            Some(w) if w.monday == monday => w.days.push(d),
            _ => weeks.push(WorkWeek {
                monday,
                days: vec![d],
            }),
        }
    }
    weeks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Option<TimeOfDay> {
        Some(TimeOfDay::parse(s).unwrap())
    }

    fn day(date: &str, arrived: &str, left: &str) -> Workday {
        Workday {
            date: Date::parse(date).unwrap(),
            arrived: TimeOfDay::parse(arrived),
            left: TimeOfDay::parse(left),
            expected: t("08:00"),
            note: String::new(),
        }
    }

    #[test]
    fn times_parse_and_print() {
        assert_eq!(TimeOfDay::parse("7:05").unwrap().to_string(), "07:05");
        assert_eq!(TimeOfDay::parse("15:30:00").unwrap().clock(), "3:30 PM");
        assert_eq!(TimeOfDay::parse("00:00").unwrap().clock(), "12:00 AM");
        assert_eq!(TimeOfDay::parse("12:00").unwrap().clock(), "12:00 PM");
        for bad in [
            "",
            "7",
            "24:00",
            "7:60",
            "7:5",
            "a:00",
            "7:00:99",
            "7:00:00:0",
        ] {
            assert_eq!(TimeOfDay::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn validation() {
        assert!(day("2026-03-02", "08:00", "").validate().is_ok());
        assert_eq!(
            day("2026-03-02", "", "").validate(),
            Err(DomainError::NoTimes)
        );
        for left in ["08:00", "07:59"] {
            assert_eq!(
                day("2026-03-02", "08:00", left).validate(),
                Err(DomainError::LeftBeforeArriving)
            );
        }
    }

    #[test]
    fn lateness_counts_only_minutes_after_the_agreed_start() {
        assert_eq!(day("2026-03-02", "08:00", "").minutes_late(), Some(0));
        assert_eq!(day("2026-03-02", "07:45", "").minutes_late(), Some(0));
        assert_eq!(day("2026-03-02", "08:12", "").minutes_late(), Some(12));
        assert_eq!(day("2026-03-02", "", "16:00").minutes_late(), None);
        let mut unset = day("2026-03-02", "08:12", "");
        unset.expected = None;
        let p = Punctuality::of(&[
            day("2026-03-02", "07:45", ""),
            day("2026-03-03", "08:12", ""),
            day("2026-03-04", "08:03", ""),
            unset,
        ]);
        assert_eq!((p.days, p.late_days, p.minutes_late), (3, 2, 15));
    }

    #[test]
    fn a_period_adds_minutes_then_rounds_up() {
        let days = [
            day("2026-03-01", "08:00", "16:00"), // before the period
            day("2026-03-02", "08:00", "16:20"),
            day("2026-03-03", "08:00", "17:21"), // 21 minutes past 9 hours
            day("2026-03-04", "08:00", ""),
        ];
        let (s, e) = (days[1].date, Date::parse("2026-03-08").unwrap());
        let w = WorkedTime::between(&days, s, e);
        // 500 + 561 minutes = 17.683 hours.
        assert_eq!(
            (w.days, w.hours, w.daily_overtime),
            (2, Hours(1769), Hours(35))
        );
        assert_eq!(w.incomplete, vec![days[3].date]);
        assert_eq!(WorkedTime::between(&[], s, e), WorkedTime::default());
    }

    #[test]
    fn weeks_run_monday_to_sunday_newest_first() {
        let w = by_week(&[
            day("2026-03-01", "08:00", "16:00"), // a Sunday
            day("2026-03-02", "08:00", "16:00"),
            day("2026-03-06", "08:00", "12:30"),
        ]);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].monday.to_string(), "2026-03-02");
        assert_eq!(w[0].days[0].date.to_string(), "2026-03-06");
        assert_eq!(w[0].minutes(), 12 * 60 + 30);
        assert_eq!(w[1].monday.to_string(), "2026-02-23");
    }
}
