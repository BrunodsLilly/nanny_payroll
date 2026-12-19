//! In-memory [`StateStore`] and a [`Sleep`] that does not wait, for tests. Clones share state.

use crate::{Sleep, StateStore, SyncState};
use std::cell::RefCell;
use std::rc::Rc;

/// Keeps the saved [`SyncState`] in memory; a clone sees the same state, like a reload would.
#[derive(Clone, Default)]
pub struct MemoryState {
    saved: Rc<RefCell<Option<SyncState>>>,
}

impl MemoryState {
    /// The last saved state.
    pub fn saved(&self) -> Option<SyncState> {
        self.saved.borrow().clone()
    }
}

impl StateStore for MemoryState {
    async fn load(&self) -> Option<SyncState> {
        self.saved.borrow().clone()
    }

    async fn save(&self, state: &SyncState) {
        *self.saved.borrow_mut() = Some(state.clone());
    }
}

/// Returns at once and records each requested delay.
#[derive(Clone, Default)]
pub struct NoSleep {
    delays: Rc<RefCell<Vec<u32>>>,
}

impl NoSleep {
    /// Every delay asked for since the last call, in order.
    pub fn take_delays(&self) -> Vec<u32> {
        std::mem::take(&mut self.delays.borrow_mut())
    }
}

impl Sleep for NoSleep {
    async fn sleep(&self, ms: u32) {
        self.delays.borrow_mut().push(ms);
    }
}
