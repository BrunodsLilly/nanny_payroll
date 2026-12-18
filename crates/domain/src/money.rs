//! Money as integer cents and hours as hundredths of an hour. No floating point anywhere.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Add, AddAssign, Sub};

/// An amount of money in whole cents. Negative values are allowed (differences).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Cents(pub i64);

impl Cents {
    pub const ZERO: Cents = Cents(0);

    pub fn from_dollars(d: i64) -> Self {
        Cents(d * 100)
    }

    /// Parse "1,234.5", "$12", "-3.07". At most two decimals.
    pub fn parse(s: &str) -> Option<Self> {
        let t: String = s
            .trim()
            .chars()
            .filter(|c| *c != ',' && *c != '$')
            .collect();
        let (neg, t) = match t.strip_prefix('-') {
            Some(rest) => (true, rest.to_string()),
            None => (false, t),
        };
        let v = parse_fixed2(&t)?;
        Some(Cents(if neg { -v } else { v }))
    }

    pub fn max(self, o: Cents) -> Cents {
        Cents(self.0.max(o.0))
    }

    pub fn min(self, o: Cents) -> Cents {
        Cents(self.0.min(o.0))
    }

    /// This amount times a rate in basis points, rounded half up to the cent.
    pub fn times_bp(self, bp: u32) -> Cents {
        Cents(div_round(self.0 as i128 * bp as i128, 10_000) as i64)
    }
}

impl fmt::Display for Cents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let a = self.0.unsigned_abs();
        let dollars = (a / 100).to_string();
        let mut grouped = String::new();
        for (i, ch) in dollars.chars().enumerate() {
            if i > 0 && (dollars.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        write!(f, "{sign}${grouped}.{:02}", a % 100)
    }
}

impl Add for Cents {
    type Output = Cents;
    fn add(self, o: Cents) -> Cents {
        Cents(self.0 + o.0)
    }
}

impl AddAssign for Cents {
    fn add_assign(&mut self, o: Cents) {
        self.0 += o.0;
    }
}

impl Sub for Cents {
    type Output = Cents;
    fn sub(self, o: Cents) -> Cents {
        Cents(self.0 - o.0)
    }
}

impl std::iter::Sum for Cents {
    fn sum<I: Iterator<Item = Cents>>(iter: I) -> Cents {
        Cents(iter.map(|c| c.0).sum())
    }
}

/// Hours in hundredths (25.5 h = 2550). Never negative.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Hours(pub u32);

impl Hours {
    pub const ZERO: Hours = Hours(0);

    pub fn whole(h: u32) -> Self {
        Hours(h * 100)
    }

    /// Parse "25.5", "40", "0.25". At most two decimals, not negative.
    pub fn parse(s: &str) -> Option<Self> {
        let v = parse_fixed2(s.trim())?;
        u32::try_from(v).ok().map(Hours)
    }

    pub fn saturating_sub(self, o: Hours) -> Hours {
        Hours(self.0.saturating_sub(o.0))
    }
}

impl fmt::Display for Hours {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whole = self.0 / 100;
        let frac = self.0 % 100;
        if frac == 0 {
            write!(f, "{whole}")
        } else if frac.is_multiple_of(10) {
            write!(f, "{whole}.{}", frac / 10)
        } else {
            write!(f, "{whole}.{frac:02}")
        }
    }
}

impl Add for Hours {
    type Output = Hours;
    fn add(self, o: Hours) -> Hours {
        Hours(self.0 + o.0)
    }
}

impl AddAssign for Hours {
    fn add_assign(&mut self, o: Hours) {
        self.0 += o.0;
    }
}

/// Divide and round half up (away from zero for negatives). `den` must be positive.
pub fn div_round(num: i128, den: i128) -> i128 {
    debug_assert!(den > 0);
    if num >= 0 {
        (num + den / 2) / den
    } else {
        -((-num + den / 2) / den)
    }
}

/// Parse a non-negative decimal with at most two places into hundredths.
fn parse_fixed2(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, f),
        None => (s, ""),
    };
    if frac.len() > 2 || (int.is_empty() && frac.is_empty()) {
        return None;
    }
    if !int.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let i: i64 = if int.is_empty() { 0 } else { int.parse().ok()? };
    let mut f: i64 = if frac.is_empty() {
        0
    } else {
        frac.parse().ok()?
    };
    if frac.len() == 1 {
        f *= 10;
    }
    i.checked_mul(100)?.checked_add(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_money() {
        assert_eq!(Cents::parse("1,234.5"), Some(Cents(123_450)));
        assert_eq!(Cents::parse("$12"), Some(Cents(1200)));
        assert_eq!(Cents::parse("-3.07"), Some(Cents(-307)));
        assert_eq!(Cents::parse("1.234"), None);
        assert_eq!(Cents::parse("abc"), None);
        assert_eq!(Cents::parse(""), None);
    }

    #[test]
    fn formats_money() {
        assert_eq!(Cents(12_345_678).to_string(), "$123,456.78");
        assert_eq!(Cents(-5).to_string(), "-$0.05");
        assert_eq!(Cents(100_000).to_string(), "$1,000.00");
    }

    #[test]
    fn parses_and_formats_hours() {
        assert_eq!(Hours::parse("25.5"), Some(Hours(2550)));
        assert_eq!(Hours::parse(".25"), Some(Hours(25)));
        assert_eq!(Hours::parse("-1"), None);
        assert_eq!(Hours(2550).to_string(), "25.5");
        assert_eq!(Hours(4567).to_string(), "45.67");
        assert_eq!(Hours(4000).to_string(), "40");
    }

    #[test]
    fn rounds_half_up() {
        assert_eq!(div_round(5, 10), 1);
        assert_eq!(div_round(4, 10), 0);
        assert_eq!(div_round(-5, 10), -1);
        assert_eq!(Cents(100_000).times_bp(765), Cents(7650));
        assert_eq!(Cents(1).times_bp(5000), Cents(1));
    }
}
