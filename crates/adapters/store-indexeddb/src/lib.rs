//! IndexedDB adapter for the payroll ports. Data never leaves the browser.
//!
//! Database `nanny-payroll`, schema version 1:
//! - object store `runs`, key path `id`, one pay run per record;
//! - object store `settings`, out-of-line keys, the profile under key `profile`, the arrival and
//!   departure times as one list under key `workdays` (so they needed no schema change, which an
//!   old tab left open would have blocked); other adapters
//!   keep small values there under their own keys (see [`IndexedDbStore::get_value`]), so they
//!   need no schema change.
//!
//! Records are plain JSON-compatible objects, so they are readable in the browser's dev tools.

use js_sys::{Array, Promise, Reflect};
use nanny_app::{PayRunStore, Profile, SettingsStore, StoreError, WorkdayStore};
use nanny_domain::{PayRun, Workday};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    IdbDatabase, IdbFactory, IdbObjectStoreParameters, IdbOpenDbRequest, IdbRequest,
    IdbTransaction, IdbTransactionMode,
};

pub const DB_NAME: &str = "nanny-payroll";
pub const DB_VERSION: u32 = 1;
const RUNS: &str = "runs";
const SETTINGS: &str = "settings";
const PROFILE_KEY: &str = "profile";
const WORKDAYS_KEY: &str = "workdays";

#[derive(Clone)]
pub struct IndexedDbStore {
    db: IdbDatabase,
}

fn err(context: &str, e: JsValue) -> StoreError {
    let detail = e
        .dyn_ref::<web_sys::DomException>()
        .map(|d| d.message())
        .or_else(|| e.as_string())
        .unwrap_or_else(|| format!("{e:?}"));
    StoreError(format!("{context}: {detail}"))
}

/// Wait for an IDBRequest to succeed and return its result.
async fn request(r: &IdbRequest) -> Result<JsValue, JsValue> {
    let promise = Promise::new(&mut |resolve, reject| {
        let ok_req = r.clone();
        let ok = Closure::once_into_js(move |_e: web_sys::Event| {
            let _ = resolve.call1(
                &JsValue::NULL,
                &ok_req.result().unwrap_or(JsValue::UNDEFINED),
            );
        });
        let bad_req = r.clone();
        let bad = Closure::once_into_js(move |_e: web_sys::Event| {
            let e = bad_req
                .error()
                .ok()
                .flatten()
                .map(JsValue::from)
                .unwrap_or(JsValue::NULL);
            let _ = reject.call1(&JsValue::NULL, &e);
        });
        r.set_onsuccess(Some(ok.unchecked_ref()));
        r.set_onerror(Some(bad.unchecked_ref()));
    });
    JsFuture::from(promise).await
}

/// Wait for a transaction to commit.
async fn committed(tx: &IdbTransaction) -> Result<(), JsValue> {
    let promise = Promise::new(&mut |resolve, reject| {
        let ok = Closure::once_into_js(move |_e: web_sys::Event| {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let bad_tx = tx.clone();
        let bad = Closure::once_into_js(move |_e: web_sys::Event| {
            let e = bad_tx
                .error()
                .map(JsValue::from)
                .unwrap_or(JsValue::from_str("aborted"));
            let _ = reject.call1(&JsValue::NULL, &e);
        });
        tx.set_oncomplete(Some(ok.unchecked_ref()));
        tx.set_onerror(Some(bad.unchecked_ref()));
        tx.set_onabort(Some(bad.unchecked_ref()));
    });
    JsFuture::from(promise).await.map(|_| ())
}

fn to_js<T: Serialize>(v: &T) -> Result<JsValue, StoreError> {
    v.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| StoreError(format!("could not encode: {e}")))
}

fn from_js<T: DeserializeOwned>(v: JsValue) -> Result<T, StoreError> {
    serde_wasm_bindgen::from_value(v).map_err(|e| StoreError(format!("could not decode: {e}")))
}

impl IndexedDbStore {
    /// Open (and on first use, create) the database.
    pub async fn open() -> Result<IndexedDbStore, StoreError> {
        Self::open_named(DB_NAME).await
    }

    pub async fn open_named(name: &str) -> Result<IndexedDbStore, StoreError> {
        let factory: IdbFactory = Reflect::get(&js_sys::global(), &"indexedDB".into())
            .ok()
            .and_then(|f| f.dyn_into().ok())
            .ok_or_else(|| StoreError("this browser has no IndexedDB (private mode?)".into()))?;
        let open: IdbOpenDbRequest = factory
            .open_with_u32(name, DB_VERSION)
            .map_err(|e| err("open", e))?;
        let upgrade_req = open.clone();
        let upgrade = Closure::once_into_js(move |_e: web_sys::Event| {
            let Ok(db) = upgrade_req
                .result()
                .and_then(|d| d.dyn_into::<IdbDatabase>())
            else {
                return;
            };
            let names = db.object_store_names();
            if !names.contains(RUNS) {
                let p = IdbObjectStoreParameters::new();
                p.set_key_path(&JsValue::from_str("id"));
                let _ = db.create_object_store_with_optional_parameters(RUNS, &p);
            }
            if !names.contains(SETTINGS) {
                let _ = db.create_object_store(SETTINGS);
            }
        });
        open.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
        let db = request(&open).await.map_err(|e| err("open", e))?;
        Ok(IndexedDbStore {
            db: db.unchecked_into(),
        })
    }

    fn tx(&self, stores: &[&str], mode: IdbTransactionMode) -> Result<IdbTransaction, StoreError> {
        let names = Array::new();
        for s in stores {
            names.push(&JsValue::from_str(s));
        }
        self.db
            .transaction_with_str_sequence_and_mode(&names, mode)
            .map_err(|e| err("transaction", e))
    }
}

impl IndexedDbStore {
    /// A value kept in the `settings` object store under `key` (never `profile`), for other
    /// adapters' small state. `None` when absent.
    pub async fn get_value<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, StoreError> {
        debug_assert_ne!(key, PROFILE_KEY);
        let tx = self.tx(&[SETTINGS], IdbTransactionMode::Readonly)?;
        let store = tx.object_store(SETTINGS).map_err(|e| err("settings", e))?;
        let v = request(
            &store
                .get(&JsValue::from_str(key))
                .map_err(|e| err("load", e))?,
        )
        .await
        .map_err(|e| err("load", e))?;
        if v.is_undefined() || v.is_null() {
            Ok(None)
        } else {
            from_js(v).map(Some)
        }
    }

    /// Store `value` under `key` in the `settings` object store (never `profile`).
    pub async fn put_value<T: Serialize>(&self, key: &str, value: &T) -> Result<(), StoreError> {
        debug_assert_ne!(key, PROFILE_KEY);
        let tx = self.tx(&[SETTINGS], IdbTransactionMode::Readwrite)?;
        let store = tx.object_store(SETTINGS).map_err(|e| err("settings", e))?;
        store
            .put_with_key(&to_js(value)?, &JsValue::from_str(key))
            .map_err(|e| err("save", e))?;
        committed(&tx).await.map_err(|e| err("save", e))
    }

    /// Remove `key` from the `settings` object store (never `profile`). Absent is fine.
    pub async fn delete_value(&self, key: &str) -> Result<(), StoreError> {
        debug_assert_ne!(key, PROFILE_KEY);
        let tx = self.tx(&[SETTINGS], IdbTransactionMode::Readwrite)?;
        let store = tx.object_store(SETTINGS).map_err(|e| err("settings", e))?;
        store
            .delete(&JsValue::from_str(key))
            .map_err(|e| err("delete", e))?;
        committed(&tx).await.map_err(|e| err("delete", e))
    }
}

impl PayRunStore for IndexedDbStore {
    async fn list(&self) -> Result<Vec<PayRun>, StoreError> {
        let tx = self.tx(&[RUNS], IdbTransactionMode::Readonly)?;
        let store = tx.object_store(RUNS).map_err(|e| err("runs", e))?;
        let all = request(&store.get_all().map_err(|e| err("list", e))?)
            .await
            .map_err(|e| err("list", e))?;
        Array::from(&all).iter().map(from_js).collect()
    }

    async fn put_many(&self, runs: &[PayRun]) -> Result<(), StoreError> {
        let tx = self.tx(&[RUNS], IdbTransactionMode::Readwrite)?;
        let store = tx.object_store(RUNS).map_err(|e| err("runs", e))?;
        for r in runs {
            store.put(&to_js(r)?).map_err(|e| err("save", e))?;
        }
        committed(&tx).await.map_err(|e| err("save", e))
    }

    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        let tx = self.tx(&[RUNS], IdbTransactionMode::Readwrite)?;
        let store = tx.object_store(RUNS).map_err(|e| err("runs", e))?;
        store
            .delete(&JsValue::from_str(id))
            .map_err(|e| err("delete", e))?;
        committed(&tx).await.map_err(|e| err("delete", e))
    }

    async fn replace_all(&self, runs: &[PayRun]) -> Result<(), StoreError> {
        let tx = self.tx(&[RUNS], IdbTransactionMode::Readwrite)?;
        let store = tx.object_store(RUNS).map_err(|e| err("runs", e))?;
        store.clear().map_err(|e| err("clear", e))?;
        for r in runs {
            store.put(&to_js(r)?).map_err(|e| err("save", e))?;
        }
        committed(&tx).await.map_err(|e| err("replace", e))
    }
}

impl WorkdayStore for IndexedDbStore {
    async fn workdays(&self) -> Result<Vec<Workday>, StoreError> {
        Ok(self.get_value(WORKDAYS_KEY).await?.unwrap_or_default())
    }

    async fn save_workdays(&self, days: &[Workday]) -> Result<(), StoreError> {
        self.put_value(WORKDAYS_KEY, &days).await
    }
}

impl SettingsStore for IndexedDbStore {
    async fn load(&self) -> Result<Option<Profile>, StoreError> {
        let tx = self.tx(&[SETTINGS], IdbTransactionMode::Readonly)?;
        let store = tx.object_store(SETTINGS).map_err(|e| err("settings", e))?;
        let v = request(
            &store
                .get(&JsValue::from_str(PROFILE_KEY))
                .map_err(|e| err("load", e))?,
        )
        .await
        .map_err(|e| err("load", e))?;
        if v.is_undefined() || v.is_null() {
            Ok(None)
        } else {
            from_js(v).map(Some)
        }
    }

    async fn save(&self, profile: &Profile) -> Result<(), StoreError> {
        let tx = self.tx(&[SETTINGS], IdbTransactionMode::Readwrite)?;
        let store = tx.object_store(SETTINGS).map_err(|e| err("settings", e))?;
        store
            .put_with_key(&to_js(profile)?, &JsValue::from_str(PROFILE_KEY))
            .map_err(|e| err("save settings", e))?;
        committed(&tx).await.map_err(|e| err("save settings", e))
    }
}
