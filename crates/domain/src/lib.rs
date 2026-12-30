//! Nanny payroll domain. Pure Rust: no I/O, no clock, no async, no browser.
//!
//! Money is integer cents ([`Cents`]), hours are hundredths ([`Hours`]), and tax rates are
//! data ([`TaxTable`], one JSON file per year). Not tax advice.

pub mod date;
pub mod identity;
pub mod money;
pub mod pay;
pub mod run;
pub mod summary;
pub mod table;
pub mod workday;

pub use date::Date;
pub use identity::{Address, EddAccount, Ein, SsnLast4};
pub use money::{Cents, Hours};
pub use pay::{PayResult, PaySettings, Warning, WeekInput, YearToDate, calculate};
pub use run::{DomainError, PayRun, newest_first, recompute_year, validate, year_to_date};
pub use summary::{
    KindOfEmployer, KindOfPayer, Totals, W2, W3, YearSummary, statement_ytd, years_with_runs,
};
pub use table::TaxTable;
pub use workday::{Punctuality, TimeOfDay, WorkWeek, Workday, WorkedTime, by_week};
