//! Driven adapter: keeps everything in one JSON file, in the same format as the web app's
//! backup, so a backup downloaded from the site can be read and updated here and restored there.

use nanny_app::backup::{FORMAT, VERSION};
use nanny_app::{
    Backup, Clock, IdGenerator, PayRunStore, Profile, SettingsStore, StoreError, WorkdayStore,
};
use nanny_domain::{Date, PayRun, Workday};
use std::cell::Cell;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct FileStore {
    path: PathBuf,
}

impl FileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        FileStore { path: path.into() }
    }

    fn read(&self) -> Result<Backup, StoreError> {
        match std::fs::read_to_string(&self.path) {
            Ok(s) => Backup::from_json(&s).map_err(StoreError),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Backup {
                format: FORMAT.into(),
                version: VERSION,
                exported_on: SystemClock.today(),
                profile: Profile::default(),
                runs: Vec::new(),
                workdays: None,
            }),
            Err(e) => Err(StoreError(format!("{}: {e}", self.path.display()))),
        }
    }

    fn write(&self, mut b: Backup) -> Result<(), StoreError> {
        b.exported_on = SystemClock.today();
        b.runs
            .sort_by(|x, y| (x.input.pay_date, &x.id).cmp(&(y.input.pay_date, &y.id)));
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, b.to_json()).map_err(|e| StoreError(e.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| StoreError(e.to_string()))
    }
}

impl PayRunStore for FileStore {
    async fn list(&self) -> Result<Vec<PayRun>, StoreError> {
        Ok(self.read()?.runs)
    }

    async fn put_many(&self, runs: &[PayRun]) -> Result<(), StoreError> {
        let mut b = self.read()?;
        for r in runs {
            b.runs.retain(|x| x.id != r.id);
            b.runs.push(r.clone());
        }
        self.write(b)
    }

    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        let mut b = self.read()?;
        b.runs.retain(|x| x.id != id);
        self.write(b)
    }

    async fn replace_all(&self, runs: &[PayRun]) -> Result<(), StoreError> {
        let mut b = self.read()?;
        b.runs = runs.to_vec();
        self.write(b)
    }
}

impl WorkdayStore for FileStore {
    async fn workdays(&self) -> Result<Vec<Workday>, StoreError> {
        Ok(self.read()?.workdays.unwrap_or_default())
    }

    async fn save_workdays(&self, days: &[Workday]) -> Result<(), StoreError> {
        let mut b = self.read()?;
        b.workdays = Some(days.to_vec());
        self.write(b)
    }
}

impl SettingsStore for FileStore {
    async fn load(&self) -> Result<Option<Profile>, StoreError> {
        Ok(Some(self.read()?.profile))
    }

    async fn save(&self, profile: &Profile) -> Result<(), StoreError> {
        let mut b = self.read()?;
        b.profile = profile.clone();
        self.write(b)
    }
}

/// Today's date in UTC from the system clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn today(&self) -> Date {
        let days = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() / 86_400)
            .unwrap_or(0) as i64;
        civil_from_days(days)
    }
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> Date {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let y = (yoe + era * 400 + i64::from(m <= 2)) as i32;
    Date::new(y, m, d).expect("valid civil date")
}

/// `r-<unix ms>-<n>`.
#[derive(Default)]
pub struct TimeIds(Cell<u32>);

impl IdGenerator for TimeIds {
    fn next_id(&self) -> String {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let n = self.0.get() + 1;
        self.0.set(n);
        format!("r-{ms}-{n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0).to_string(), "1970-01-01");
        assert_eq!(civil_from_days(20_805).to_string(), "2026-12-18");
    }
}
