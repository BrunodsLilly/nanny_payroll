use nanny_domain::PaySettings;
use serde::{Deserialize, Serialize};

/// Who is paid and how. Names are only ever stored on this device; they appear on pay statements.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub employee_name: String,
    pub employer_name: String,
    pub pay: PaySettings,
}
