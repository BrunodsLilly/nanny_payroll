//! In-memory adapter. Clones share the same data, so one store can serve both ports.

use nanny_app::{Clock, IdGenerator, PayRunStore, Profile, SettingsStore, StoreError};
use nanny_domain::{Date, PayRun};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Default)]
pub struct MemoryStore {
    runs: Rc<RefCell<BTreeMap<String, PayRun>>>,
    profile: Rc<RefCell<Option<Profile>>>,
}

impl PayRunStore for MemoryStore {
    async fn list(&self) -> Result<Vec<PayRun>, StoreError> {
        Ok(self.runs.borrow().values().cloned().collect())
    }

    async fn put_many(&self, runs: &[PayRun]) -> Result<(), StoreError> {
        let mut m = self.runs.borrow_mut();
        for r in runs {
            m.insert(r.id.clone(), r.clone());
        }
        Ok(())
    }

    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        self.runs.borrow_mut().remove(id);
        Ok(())
    }

    async fn replace_all(&self, runs: &[PayRun]) -> Result<(), StoreError> {
        let mut m = self.runs.borrow_mut();
        m.clear();
        for r in runs {
            m.insert(r.id.clone(), r.clone());
        }
        Ok(())
    }
}

impl SettingsStore for MemoryStore {
    async fn load(&self) -> Result<Option<Profile>, StoreError> {
        Ok(self.profile.borrow().clone())
    }

    async fn save(&self, profile: &Profile) -> Result<(), StoreError> {
        *self.profile.borrow_mut() = Some(profile.clone());
        Ok(())
    }
}

/// A clock stuck on one date.
pub struct FixedClock(pub Date);

impl Clock for FixedClock {
    fn today(&self) -> Date {
        self.0
    }
}

/// Ids `run-0001`, `run-0002`, ...
#[derive(Default)]
pub struct SequentialIds(Cell<u32>);

impl IdGenerator for SequentialIds {
    fn next_id(&self) -> String {
        let n = self.0.get() + 1;
        self.0.set(n);
        format!("run-{n:04}")
    }
}
