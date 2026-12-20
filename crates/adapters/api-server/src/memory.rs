//! [`ObjectStore`] in memory, for tests and the local mock API. Clones share the same objects.

use crate::{ObjectStore, Space, StoreError};
use axum::body::Bytes;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct MemoryObjects {
    objects: Arc<Mutex<BTreeMap<(Space, String), Bytes>>>,
}

impl MemoryObjects {
    /// Every `(space, id)` held, in order.
    pub fn ids(&self) -> Vec<(Space, String)> {
        self.objects.lock().unwrap().keys().cloned().collect()
    }

    pub fn bytes(&self, space: Space, id: &str) -> Option<Bytes> {
        self.objects
            .lock()
            .unwrap()
            .get(&(space, id.to_string()))
            .cloned()
    }
}

impl ObjectStore for MemoryObjects {
    async fn put(&self, space: Space, id: &str, body: Bytes) -> Result<(), StoreError> {
        self.objects
            .lock()
            .unwrap()
            .insert((space, id.to_string()), body);
        Ok(())
    }

    async fn get(&self, space: Space, id: &str) -> Result<Option<Bytes>, StoreError> {
        Ok(self.bytes(space, id))
    }

    async fn delete(&self, space: Space, id: &str) -> Result<(), StoreError> {
        self.objects
            .lock()
            .unwrap()
            .remove(&(space, id.to_string()));
        Ok(())
    }

    async fn list(
        &self,
        space: Space,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, StoreError> {
        Ok(self
            .objects
            .lock()
            .unwrap()
            .keys()
            .filter(|(s, id)| *s == space && after.is_none_or(|a| id.as_str() > a))
            .take(limit)
            .map(|(_, id)| id.clone())
            .collect())
    }
}
