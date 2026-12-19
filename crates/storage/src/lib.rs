//! Open connections on the storage worker. Keep SQL inside this crate.
use rusqlite::{Connection, Result};
use std::path::Path;

pub struct Store {
    connection: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "foreign_keys", true)?;
        Ok(Self { connection })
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
