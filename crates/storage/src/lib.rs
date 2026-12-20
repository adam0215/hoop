//! Open connections on the storage worker. Keep SQL inside this crate.
mod cache;
pub use cache::PreviewCache;

use rusqlite::{Connection, Error, ErrorCode, Result};
use std::{path::Path, time::Duration};

mod blobs;
pub struct Store {
    blobs: blobs::Blobs,
    connection: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let connection = Connection::open(path)?;
        // SQLite understands temporary databases and memory URIs. Their design
        // sources must have the same lifetime as the database.
        // Preserve the original blob path for existing disk-backed stores,
        // including paths SQLite cannot report as UTF-8.
        let blobs = blobs::Blobs::new((connection.path() != Some("")).then_some(path));
        // Each desktop keeps its own snapshot and allocates IDs from it. Take the
        // lock before loading, and keep it between transactions until close.
        connection.busy_timeout(Duration::ZERO)?;
        connection.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        connection
            .execute_batch("BEGIN EXCLUSIVE; COMMIT;")
            .map_err(|mut error| {
                if let Error::SqliteFailure(code, message) = &mut error
                    && matches!(code.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                {
                    *message = Some(format!(
                        "{} is already in use. Close the other app using this database and reopen Hoop.",
                        path.display()
                    ));
                }
                error
            })?;
        connection.pragma_update(None, "foreign_keys", true)?;
        Ok(Self { connection, blobs })
    }

    /// SQLite resolves URI filenames and returns no file for memory and temporary databases.
    pub fn file_path(&self) -> Option<&str> {
        self.connection.path().filter(|path| !path.is_empty())
    }

    pub fn schema_version(&self) -> Result<u32> {
        self.connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_libraries_have_no_persistent_identity() -> Result<()> {
        for path in [":memory:", "", "file:hoop?mode=memory&cache=private"] {
            assert_eq!(Store::open(path)?.file_path(), None);
        }
        Ok(())
    }

    #[test]
    fn only_one_owner_per_database_even_before_loading() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!(
            "hoop-lock-{}-{}.sqlite",
            std::process::id(),
            chrono::Local::now().timestamp_micros()
        ));
        let other_path = path.with_extension("other.sqlite");
        let owner = Store::open(&path)?;
        let busy = Store::open(&path).err().ok_or("second open succeeded")?;
        assert_eq!(busy.sqlite_error_code(), Some(ErrorCode::DatabaseBusy));
        assert!(busy.to_string().contains("already in use"));
        let other = Store::open(&other_path)?;
        other.load()?;
        let memory = Store::open(":memory:")?;
        Store::open(":memory:")?.load()?;
        memory.load()?;
        owner.load()?;
        owner.save(hoop_core::library::Change::Register("Alma".into()))?;
        assert!(Store::open(&path).is_err());
        drop(owner);
        assert_eq!(Store::open(&path)?.load()?.users.len(), 1);
        drop(other);
        std::fs::remove_file(path)?;
        std::fs::remove_file(other_path)?;
        Ok(())
    }

    #[test]
    fn fresh_database_enforces_foreign_keys() -> Result<()> {
        let store = Store::open(":memory:")?;
        assert_eq!(store.schema_version()?, 0);
        let enabled: bool = store
            .connection
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
        assert!(enabled);
        Ok(())
    }
}

mod library;
pub use library::{Canvases, date, local_project, time};
