//! The few text helpers the documents need on top of the domain's `Display` (which stays the
//! only formatter of money, hours and dates).

use nanny_domain::{Cents, Hours};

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

#[cfg(test)]
mod tests {
    use super::*;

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
