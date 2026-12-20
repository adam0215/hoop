//! Disposable rasters. Never attach this database to the library transaction.
use flate2::{Compression, Decompress, FlushDecompress, Status, write::ZlibEncoder};
use rusqlite::{Connection, Result, params};
use std::{io::Write, path::Path, sync::Mutex, time::Duration};

pub struct PreviewCache(Connection);

const MAX_IMAGE: usize = 8 << 20;
const MAX_PACKED: usize = MAX_IMAGE + (64 << 10);
const BUDGET: i64 = 128 << 20;
const ENTRIES: i64 = 2048;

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
        // Concurrent first opens can race to change the journal mode. Readers
        // and writers use independent connections after the initial setup.
        static OPEN: Mutex<()> = Mutex::new(());
        let _guard = OPEN.lock().unwrap_or_else(|err| err.into_inner());
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_millis(100))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS previews(
                 key INTEGER UNIQUE NOT NULL, pixels BLOB NOT NULL
             );
             CREATE INDEX IF NOT EXISTS preview_sizes ON previews(length(pixels));",
        )?;
        Ok(Self(db))
    }

    pub fn get(&self, key: u64, bytes: usize) -> Option<Vec<u8>> {
        if bytes == 0 || bytes > MAX_IMAGE {
            return None;
        }
        let packed: Vec<u8> = self
            .0
            .prepare_cached(
                "SELECT pixels FROM previews WHERE key=? AND typeof(pixels)='blob' AND length(pixels)<=?",
            )
            .ok()?
            .query_row(params![key as i64, MAX_PACKED as i64], |row| row.get(0))
            .ok()?;

        // Use the size requested by the renderer as a hard bound. A partial,
        // overlong or corrupt stream is just a cache miss.
        let mut pixels = vec![0; bytes];
        let mut decoder = Decompress::new(true);
        let status = decoder
            .decompress(&packed, &mut pixels, FlushDecompress::Finish)
            .ok()?;
        (status == Status::StreamEnd
            && decoder.total_in() == packed.len() as u64
            && decoder.total_out() == bytes as u64)
            .then_some(pixels)
    }

    pub fn put(&mut self, key: u64, rgba: &[u8]) -> Result<()> {
        if rgba.is_empty() || rgba.len() > MAX_IMAGE {
            return Ok(());
        }

        // Keep compression outside the SQLite write lock.
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        let packed = encoder
            .write_all(rgba)
            .and_then(|_| encoder.finish())
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO previews(key,pixels) VALUES(?,?)",
            params![key as i64, packed],
        )?;
        trim(&tx, BUDGET, ENTRIES)?;
        tx.commit()
    }
}

// Check the small length index rather than scanning image blobs on each
// write. Evict in batches to keep sustained panning cheap at capacity.
fn trim(db: &Connection, budget: i64, entries: i64) -> Result<()> {
    let (size, count): (i64, i64) = db.query_row(
        "SELECT coalesce(sum(length(pixels)),0), count(*) FROM previews INDEXED BY preview_sizes",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if size > budget || count > entries {
        db.execute(
            "DELETE FROM previews WHERE rowid IN (
               SELECT rowid FROM (
                 SELECT rowid, sum(length(pixels)) OVER (ORDER BY rowid DESC) AS bytes,
                        row_number() OVER (ORDER BY rowid DESC) AS n FROM previews
               ) WHERE bytes > ? OR n > ?
            )",
            params![budget * 7 / 8, entries * 7 / 8],
        )?;
    }
    Ok(())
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
        for i in 0..512 {
            cache.put(i, &[1, 2, 3, 4])?;
        }
        assert_eq!(cache.get(0, 4), Some(vec![1, 2, 3, 4]));
        cache.put(0, &vec![0; MAX_IMAGE + 1])?;
        assert_eq!(cache.get(0, 4), Some(vec![1, 2, 3, 4]));

        trim(&cache.0, BUDGET, 256)?;
        assert_eq!(cache.get(0, 4), None);
        assert!(cache.get(511, 4).is_some());
        trim(&cache.0, 128, ENTRIES)?;
        assert!(cache.get(511, 4).is_some());
        assert!(cache.get(450, 4).is_none());
        Ok(())
    }

    #[test]
    fn rejects_damaged_or_incomplete_pixels() -> Result<()> {
        let mut cache = PreviewCache::open(Path::new(":memory:"))?;
        cache.put(1, &[45; 4096])?;
        assert_eq!(cache.get(1, 4096), Some(vec![45; 4096]));
        assert_eq!(cache.get(1, 64), None);
        cache.0.execute(
            "UPDATE previews SET pixels=substr(pixels,1,length(pixels)-1)",
            [],
        )?;
        assert_eq!(cache.get(1, 4096), None);
        cache.put(1, &[78; 4096])?;
        assert_eq!(cache.get(1, 4096), Some(vec![78; 4096]));
        Ok(())
    }

    #[test]
    fn workers_share_complete_images() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("hoop-workers-{}.sqlite", std::process::id()));
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..4)
                .map(|key| {
                    let (path, start) = (&path, &start);
                    scope.spawn(move || {
                        start.wait();
                        let mut cache = PreviewCache::open(path)?;
                        cache.put(key, &[key as u8; 4096])
                    })
                })
                .collect();
            for job in jobs {
                job.join().map_err(|_| "worker failed")??;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        })?;
        let cache = PreviewCache::open(&path)?;
        for key in 0..4 {
            assert_eq!(cache.get(key, 4096), Some(vec![key as u8; 4096]));
        }
        drop(cache);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
