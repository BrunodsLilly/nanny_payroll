use nanny_domain::{Address, EddAccount, Ein, PaySettings, SsnLast4, TimeOfDay};
use serde::{Deserialize, Serialize};

/// Who is paid and how. Names are only ever stored on this device; they appear on pay statements.
/// The identity fields are for tax forms; the employee's full SSN is never kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub employee_name: String,
    pub employer_name: String,
    pub pay: PaySettings,
    pub employer_ein: Option<Ein>,
    pub employer_address: Option<Address>,
    pub employee_address: Option<Address>,
    pub employee_ssn_last4: Option<SsnLast4>,
    /// The EDD employer payroll tax account number (W-2 box 15).
    pub employer_state_id: Option<EddAccount>,
    /// A live-in domestic worker is exempt from FLSA overtime, so has no code TT.
    pub employee_lives_in: bool,
    /// When the workday starts, to tell a late arrival. `None`: lateness is not tracked.
    pub usual_start: Option<TimeOfDay>,
}
