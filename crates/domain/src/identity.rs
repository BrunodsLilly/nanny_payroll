//! Who is on a tax form: the employer's EIN, the last 4 of the employee's SSN (the full SSN is
//! never kept) and postal addresses. Validated on the way in; no I/O.

use serde::{Deserialize, Serialize};
use std::fmt;

fn all_digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

/// An employer identification number: 9 digits, always shown whole as `00-0000000`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Ein(String);

impl Ein {
    /// `00-0000000` or `000000000`, surrounding spaces ignored.
    pub fn parse(s: &str) -> Option<Ein> {
        let s = s.trim();
        let digits = match s.split_once('-') {
            Some((a, b)) if a.len() == 2 && b.len() == 7 => format!("{a}{b}"),
            Some(_) => return None,
            None => s.to_string(),
        };
        (digits.len() == 9 && all_digits(&digits)).then_some(Ein(digits))
    }
}

impl fmt::Display for Ein {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", &self.0[..2], &self.0[2..])
    }
}

impl TryFrom<String> for Ein {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Ein::parse(&s).ok_or_else(|| "not an EIN".to_string())
    }
}

impl From<Ein> for String {
    fn from(e: Ein) -> String {
        e.to_string()
    }
}

/// The last 4 digits of the employee's SSN, shown `XXX-XX-0000` (allowed on employee copies).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SsnLast4(String);

impl SsnLast4 {
    pub fn parse(s: &str) -> Option<SsnLast4> {
        let s = s.trim();
        (s.len() == 4 && all_digits(s)).then(|| SsnLast4(s.to_string()))
    }

    pub fn digits(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SsnLast4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "XXX-XX-{}", self.0)
    }
}

impl TryFrom<String> for SsnLast4 {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        SsnLast4::parse(&s).ok_or_else(|| "not the last 4 of an SSN".to_string())
    }
}

impl From<SsnLast4> for String {
    fn from(s: SsnLast4) -> String {
        s.0
    }
}

/// A US postal address: street, city, two-letter state, ZIP or ZIP+4.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawAddress")]
pub struct Address {
    street: String,
    city: String,
    state: String,
    zip: String,
}

impl Address {
    pub fn new(street: &str, city: &str, state: &str, zip: &str) -> Option<Address> {
        let (street, city, state, zip) = (street.trim(), city.trim(), state.trim(), zip.trim());
        let state_ok = state.len() == 2 && state.bytes().all(|b| b.is_ascii_alphabetic());
        let zip_ok = match zip.split_once('-') {
            Some((a, b)) => a.len() == 5 && b.len() == 4 && all_digits(a) && all_digits(b),
            None => zip.len() == 5 && all_digits(zip),
        };
        (!street.is_empty() && !city.is_empty() && state_ok && zip_ok).then(|| Address {
            street: street.into(),
            city: city.into(),
            state: state.to_ascii_uppercase(),
            zip: zip.into(),
        })
    }

    pub fn street(&self) -> &str {
        &self.street
    }

    pub fn city(&self) -> &str {
        &self.city
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    pub fn zip(&self) -> &str {
        &self.zip
    }
}

/// An address as stored, checked by [`Address::new`] when read.
#[derive(Deserialize)]
struct RawAddress {
    street: String,
    city: String,
    state: String,
    zip: String,
}

impl TryFrom<RawAddress> for Address {
    type Error = String;
    fn try_from(r: RawAddress) -> Result<Self, String> {
        Address::new(&r.street, &r.city, &r.state, &r.zip)
            .ok_or_else(|| "not a valid address".to_string())
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}, {}, {} {}",
            self.street, self.city, self.state, self.zip
        )
    }
}

/// A California EDD employer payroll tax account number (W-2 box 15): 8 digits, shown
/// `000-0000-0`. Hyphens and spaces are accepted on input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EddAccount(String);

impl EddAccount {
    pub fn parse(s: &str) -> Option<EddAccount> {
        let digits: String = s.chars().filter(|c| *c != '-' && *c != ' ').collect();
        (digits.len() == 8 && all_digits(&digits)).then_some(EddAccount(digits))
    }
}

impl fmt::Display for EddAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}-{}", &self.0[..3], &self.0[3..7], &self.0[7..])
    }
}

impl TryFrom<String> for EddAccount {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        EddAccount::parse(&s).ok_or_else(|| "not an EDD employer account number".to_string())
    }
}

impl From<EddAccount> for String {
    fn from(e: EddAccount) -> String {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edd_account_takes_eight_digits_and_shows_them_grouped() {
        let a = EddAccount::parse("00000000").unwrap();
        assert_eq!(a.to_string(), "000-0000-0");
        assert_eq!(EddAccount::parse("000-0000-0"), Some(a.clone()));
        assert_eq!(EddAccount::parse(" 000 0000 0 "), Some(a));
        for bad in ["", "0000000", "000000000", "0000000a", "000-0000-x"] {
            assert_eq!(EddAccount::parse(bad), None, "{bad:?} should be rejected");
        }
    }

    #[test]
    fn edd_account_serializes_as_its_display_and_validates_on_read() {
        let a = EddAccount::parse("00000000").unwrap();
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(json, "\"000-0000-0\"");
        assert_eq!(serde_json::from_str::<EddAccount>(&json).unwrap(), a);
        assert_eq!(
            serde_json::from_str::<EddAccount>("\"00000000\"").unwrap(),
            a
        );
        assert!(serde_json::from_str::<EddAccount>("\"0000\"").is_err());
    }
}
