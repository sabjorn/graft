//! IndexedDB persistence for saved designs (F18/F19).
//!
//! All the decisions — what a record looks like, which saved design applies to a URL, how an
//! old record is brought forward — live in `graft_core::store`. This file is only the
//! IndexedDB around them.

use graft_core::store::{Design, StoredRecord, UrlPattern, best_match, migrate};
use idb::{Database, DatabaseEvent as _, Factory, KeyPath, ObjectStoreParams, TransactionMode};
use serde::Serialize as _;
use serde_json::Value;
use wasm_bindgen::JsValue;

const DB_NAME: &str = "graft";
const STORE: &str = "designs";

/// IndexedDB's own schema version, which is not the record version.
///
/// This changes only when the *store* layout changes — adding an index, say. Record shape is
/// versioned separately in `graft_core::store`, because a record written long ago can still
/// be sitting in a store whose layout never changed.
const DB_VERSION: u32 = 1;

/// Opens the database, creating the store on first use.
async fn open() -> Result<Database, String> {
    let factory = Factory::new().map_err(|e| format!("no IndexedDB: {e}"))?;
    let mut request = factory
        .open(DB_NAME, Some(DB_VERSION))
        .map_err(|e| format!("could not open {DB_NAME}: {e}"))?;

    request.on_upgrade_needed(|event| {
        let Ok(database) = event.database() else {
            return;
        };
        if database.store_names().iter().any(|name| name == STORE) {
            return;
        }
        let mut params = ObjectStoreParams::new();
        // Keyed by the pattern, so saving the same pattern twice replaces rather than
        // accumulates, and so a design can be looked up without scanning.
        params.key_path(Some(KeyPath::new_single("pattern")));
        let _ = database.create_object_store(STORE, params);
    });

    request
        .await
        .map_err(|e| format!("could not open {DB_NAME}: {e}"))
}

/// Saves a design under `pattern`, replacing any design already stored for it.
pub async fn save(pattern: &UrlPattern, surface: &Value, now: &str) -> Result<(), String> {
    let design = Design::new(pattern.clone(), surface.clone(), now);
    let value = serde_wasm(&design)?;

    let database = open().await?;
    let transaction = database
        .transaction(&[STORE], TransactionMode::ReadWrite)
        .map_err(|e| format!("could not start a write: {e}"))?;
    let store = transaction
        .object_store(STORE)
        .map_err(|e| format!("no {STORE} store: {e}"))?;
    store
        .put(&value, None)
        .map_err(|e| format!("could not save: {e}"))?
        .await
        .map_err(|e| format!("could not save: {e}"))?;
    transaction
        .commit()
        .map_err(|e| format!("could not commit: {e}"))?
        .await
        .map_err(|e| format!("could not commit: {e}"))?;
    Ok(())
}

/// Every saved design, migrated to the current record version.
///
/// Records that cannot be migrated — ones written by a newer build — are skipped rather than
/// failing the read, so one unreadable record does not cost the user every other design.
pub async fn load_all() -> Result<Vec<Design>, String> {
    let database = open().await?;
    let transaction = database
        .transaction(&[STORE], TransactionMode::ReadOnly)
        .map_err(|e| format!("could not start a read: {e}"))?;
    let store = transaction
        .object_store(STORE)
        .map_err(|e| format!("no {STORE} store: {e}"))?;
    let stored = store
        .get_all(None, None)
        .map_err(|e| format!("could not read: {e}"))?
        .await
        .map_err(|e| format!("could not read: {e}"))?;

    let mut designs = Vec::new();
    for value in stored {
        let Ok(record) = serde_wasm_bindgen::from_value::<StoredRecord>(value) else {
            continue;
        };
        if let Ok(design) = migrate(record) {
            designs.push(design);
        }
    }
    Ok(designs)
}

/// The saved design that applies to `url`, if any (F19).
pub async fn load_for(url: &str) -> Result<Option<Design>, String> {
    let designs = load_all().await?;
    Ok(best_match(&designs, url).cloned())
}

/// Removes the design saved under `pattern`.
pub async fn forget(pattern: &UrlPattern) -> Result<(), String> {
    let database = open().await?;
    let transaction = database
        .transaction(&[STORE], TransactionMode::ReadWrite)
        .map_err(|e| format!("could not start a write: {e}"))?;
    let store = transaction
        .object_store(STORE)
        .map_err(|e| format!("no {STORE} store: {e}"))?;
    store
        .delete(JsValue::from_str(pattern.as_str()))
        .map_err(|e| format!("could not delete: {e}"))?
        .await
        .map_err(|e| format!("could not delete: {e}"))?;
    transaction
        .commit()
        .map_err(|e| format!("could not commit: {e}"))?
        .await
        .map_err(|e| format!("could not commit: {e}"))?;
    Ok(())
}

fn serde_wasm(design: &Design) -> Result<JsValue, String> {
    // `Serializer::json_compatible` so maps become plain objects; the default emits ES `Map`,
    // which IndexedDB stores but `serde_json`-shaped reads cannot make sense of.
    design
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| format!("could not encode the design: {e}"))
}
