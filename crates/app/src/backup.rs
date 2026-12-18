//! The backup file: everything, as versioned JSON the owner keeps.

use crate::profile::Profile;
use nanny_domain::{Date, PayRun};
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "nanny-payroll-backup";
pub const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backup {
    pub format: String,
    pub version: u32,
    pub exported_on: Date,
    pub profile: Profile,
    pub runs: Vec<PayRun>,
}

impl Backup {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("backup serializes")
    }

    pub fn from_json(s: &str) -> Result<Backup, String> {
        #[derive(Deserialize)]
        struct Head {
            format: Option<String>,
            version: Option<u32>,
        }
        let head: Head = serde_json::from_str(s).map_err(|e| format!("Not a JSON file: {e}"))?;
        if head.format.as_deref() != Some(FORMAT) {
            return Err("This file is not a nanny payroll backup.".into());
        }
        match head.version {
            Some(VERSION) => {}
            Some(v) => {
                return Err(format!(
                    "Backup version {v} is newer than this app understands."
                ));
            }
            None => return Err("The backup has no version.".into()),
        }
        serde_json::from_str(s).map_err(|e| format!("The backup is damaged: {e}"))
    }
}
