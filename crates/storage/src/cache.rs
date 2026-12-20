//! Disposable rasters. Never attach this database to the library transaction.
use rusqlite::{Connection, Result, params};
use std::path::Path;
use std::time::Duration;

pub struct PreviewCache(Connection);

const MAX_IMAGE: usize = 8 << 20;
const BUDGET: i64 = 32 << 20;

impl PreviewCache {
    pub fn open(path: &Path) -> Result<Self> {
        #[cfg(unix)]
        if path != Path::new(":memory:") {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

            // Pre-create the cache privately. SQLite also copies these permissions
            // to its journal. Ignore an existing cache with broader access.
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(path)
                .map_err(|_| rusqlite::Error::InvalidPath(path.into()))?;
            if !file
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o077 == 0)
            {
                return Err(rusqlite::Error::InvalidPath(path.into()));
            }
        }
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::ZERO)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS rasters(
                key INTEGER UNIQUE NOT NULL, rgba BLOB NOT NULL
            );",
        )?;
        Ok(Self(db))
    }

    pub fn get(&self, key: u64, bytes: usize) -> Option<Vec<u8>> {
        if bytes > MAX_IMAGE {
            return None;
        }
        self.0
            .query_row(
                "SELECT rgba FROM rasters WHERE key=? AND length(rgba)=?",
                params![key as i64, bytes as i64],
                |row| row.get(0),
            )
            .ok()
    }

    pub fn put(&mut self, key: u64, rgba: &[u8]) -> Result<()> {
        if rgba.len() > MAX_IMAGE {
            return Ok(());
        }
        let tx = self.0.transaction()?;
        if tx.execute(
            "INSERT INTO rasters(key,rgba) VALUES(?,?)
             ON CONFLICT(key) DO UPDATE SET rgba=excluded.rgba WHERE rgba<>excluded.rgba",
            params![key as i64, rgba],
        )? == 0
        {
            return Ok(());
        }
        tx.execute(
            "DELETE FROM rasters WHERE rowid IN (
               SELECT rowid FROM (
                 SELECT rowid, sum(length(rgba)) OVER (ORDER BY rowid DESC) AS bytes,
                        row_number() OVER (ORDER BY rowid DESC) AS n FROM rasters
               ) WHERE bytes > ? OR n > 128
            )",
            [BUDGET],
        )?;
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_images_survive_reopening() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("hoop-preview-{}.sqlite", std::process::id()));
        {
            let mut cache = PreviewCache::open(&path)?;
            cache.put(3, &[1, 2, 3, 4])?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path)?.permissions().mode() & 0o077, 0);
        }
        let cache = PreviewCache::open(&path)?;
        assert_eq!(cache.get(3, 4), Some(vec![1, 2, 3, 4]));
        assert_eq!(cache.get(3, 8), None);
        assert_eq!(cache.get(4, 4), None);
        drop(cache);
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn bounds_the_working_set_and_skips_oversized_images() -> Result<()> {
        let mut cache = PreviewCache::open(Path::new(":memory:"))?;
        for i in 0..129 {
            cache.put(i, &[1, 2, 3, 4])?;
        }
        assert_eq!(cache.get(0, 4), None);
        assert_eq!(cache.get(128, 4), Some(vec![1, 2, 3, 4]));
        let pixels = vec![0; MAX_IMAGE + 1];
        cache.put(129, &pixels)?;
        assert_eq!(
            cache
                .0
                .query_row("SELECT COUNT(*) FROM rasters", [], |r| r.get::<_, i64>(0))?,
            128
        );
        for i in 130..134 {
            cache.put(i, &pixels[..MAX_IMAGE])?;
        }
        assert_eq!(cache.get(128, 4), None);
        assert!(cache.get(130, MAX_IMAGE).is_some());
        Ok(())
    }
}
