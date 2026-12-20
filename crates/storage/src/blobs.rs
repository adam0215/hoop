//! Immutable objects are durable before SQLite switches any manifest pointers.
//! A failed transaction can leave an unreachable object, never a partial file.
use hoop_core::{
    Bounds, CanvasPoint, Iteration,
    library::Metadata,
    workspace::{Files, Snapshot},
};
use rusqlite::{Error, Result, Transaction};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

pub struct Blobs {
    root: Option<PathBuf>,
    memory: RefCell<HashMap<String, Arc<str>>>,
    // The store holds the exclusive DB lock. Only trust objects we've verified
    // or published ourselves, never just the existence of a matching filename.
    known: RefCell<HashSet<String>>,
    sources: RefCell<HashMap<usize, (Weak<str>, String)>>,
    dirty: Cell<bool>,
}

// Decode each immutable manifest once across the entire staged load. Release
// the lookup tables when the canvases are ready, leaving ownership with core.
pub struct Reader<'a> {
    blobs: &'a Blobs,
    sources: HashMap<String, Arc<str>>,
    files: HashMap<String, Files>,
    snapshots: HashMap<String, Arc<Snapshot>>,
}

fn io(e: std::io::Error) -> Error {
    Error::ToSqlConversionFailure(Box::new(e))
}

fn key(data: &str) -> String {
    format!("{:x}", Sha256::digest(data.as_bytes()))
}

// These names never become host paths. Reject ambiguous virtual paths on
// both sides of the persistence boundary, even for hand-crafted manifests.
fn validate(path: &str) -> Result<()> {
    if path.contains(['\\', ':', '\0'])
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        || path.starts_with("legacy/")
    {
        return Err(Error::InvalidQuery);
    }
    Ok(())
}

fn check_root(root: &Path) -> Result<()> {
    if !root.symlink_metadata().map_err(io)?.is_dir() {
        return Err(Error::InvalidQuery);
    }
    Ok(())
}

fn read_object(path: &Path) -> Result<String> {
    if !path.symlink_metadata().map_err(io)?.is_file() {
        return Err(Error::InvalidQuery);
    }
    fs::read_to_string(path).map_err(io)
}

fn publish(root: &Path, id: &str, data: &str) -> Result<()> {
    let path = root.join(id);
    let verify = || {
        if read_object(&path)? != data {
            return Err(Error::InvalidQuery);
        }
        Ok(())
    };
    if path.try_exists().map_err(io)? {
        return verify();
    }

    // A previous process may have left a partial file. Never open it for
    // writing, and never replace an object a concurrent publisher installed.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = root.join(format!(".{}.{n}.part", std::process::id()));
        match fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io(e)),
        }
    };
    let result = (|| {
        file.write_all(data.as_bytes()).map_err(io)?;
        file.sync_all().map_err(io)?;
        drop(file);
        match fs::hard_link(&tmp, &path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => verify(),
            Err(e) => Err(io(e)),
        }
    })();
    let cleanup = fs::remove_file(tmp);
    result?;
    cleanup.map_err(io)
}

impl Blobs {
    pub fn new(db: Option<&Path>) -> Self {
        Self {
            root: db.map(|path| path.with_extension("blobs")),
            memory: RefCell::default(),
            known: RefCell::default(),
            sources: RefCell::default(),
            dirty: Cell::new(false),
        }
    }

    pub fn put(&self, data: &str) -> Result<String> {
        let id = key(data);
        if self.known.borrow().contains(&id) {
            return Ok(id);
        }
        if let Some(root) = &self.root {
            if !self.dirty.get() {
                fs::create_dir_all(root).map_err(io)?;
                check_root(root)?;
                self.dirty.set(true);
            }
            publish(root, &id, data)?;
        } else {
            self.memory.borrow_mut().insert(id.clone(), data.into());
        }
        self.known.borrow_mut().insert(id.clone());
        Ok(id)
    }

    pub fn commit(&self, tx: Transaction<'_>) -> Result<()> {
        // One directory barrier for the whole batch. Sync its parent too:
        // the blob directory itself may be new, including after a retry.
        #[cfg(unix)]
        if let Some(root) = &self.root
            && self.dirty.get()
        {
            fs::File::open(root)
                .and_then(|f| f.sync_all())
                .map_err(io)?;
            fs::File::open(root.join(".."))
                .and_then(|f| f.sync_all())
                .map_err(io)?;
        }
        self.dirty.set(false);
        tx.commit()
    }

    pub fn reader(&self) -> Result<Reader<'_>> {
        if let Some(root) = &self.root
            && root.try_exists().map_err(io)?
        {
            check_root(root)?;
        }
        Ok(Reader {
            blobs: self,
            sources: HashMap::new(),
            files: HashMap::new(),
            snapshots: HashMap::new(),
        })
    }

    fn get(&self, id: &str) -> Result<Arc<str>> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::InvalidQuery);
        }
        let data: Arc<str> = if let Some(root) = &self.root {
            read_object(&root.join(id))?.into()
        } else {
            self.memory
                .borrow()
                .get(id)
                .cloned()
                .ok_or(Error::InvalidQuery)?
        };
        if key(&data) != id {
            return Err(Error::InvalidQuery);
        }
        self.known.borrow_mut().insert(id.into());
        Ok(data)
    }

    // Files and snapshots clone the same immutable Arc. A weak reference
    // guards against allocator address reuse without retaining a strong owner.
    fn remember(&self, data: &Arc<str>, id: &str) {
        let mut sources = self.sources.borrow_mut();
        if sources.len() == sources.capacity() {
            sources.retain(|_, (weak, _)| weak.strong_count() != 0);
        }
        sources.insert(data.as_ptr() as usize, (Arc::downgrade(data), id.into()));
    }

    fn put_source(&self, data: &Arc<str>) -> Result<String> {
        if let Some((weak, id)) = self.sources.borrow().get(&(data.as_ptr() as usize))
            && weak.ptr_eq(&Arc::downgrade(data))
        {
            return Ok(id.clone());
        }
        let id = self.put(data)?;
        self.remember(data, &id);
        Ok(id)
    }

    pub fn save_files(&self, files: &Files) -> Result<String> {
        let refs = files
            .iter()
            .map(|(path, source)| {
                validate(path)?;
                Ok((path, self.put_source(source)?))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        self.put(&serde_json::to_string(&refs).map_err(|_| Error::InvalidQuery)?)
    }

    pub fn save_snapshot(&self, s: &Snapshot) -> Result<String> {
        let (p, w, h) = s.bounds.geometry();
        let m = &s.meta;
        self.put(
            &json!({
                "source": self.put_source(&m.content)?, "deps": self.save_files(&m.dependencies)?,
                "name": s.name, "x": p.x, "y": p.y, "w": w, "h": h,
                "points": m.breakpoints, "pinned": m.pinned, "favorite": m.favorite,
                "created": m.created, "updated": m.updated,
            })
            .to_string(),
        )
    }
}

impl Reader<'_> {
    pub fn source(&mut self, id: &str) -> Result<Arc<str>> {
        if let Some(source) = self.sources.get(id) {
            return Ok(source.clone());
        }
        let source = self.blobs.get(id)?;
        self.blobs.remember(&source, id);
        self.sources.insert(id.into(), source.clone());
        Ok(source)
    }

    pub fn files(&mut self, id: &str) -> Result<Files> {
        if let Some(files) = self.files.get(id) {
            return Ok(files.clone());
        }
        let refs: BTreeMap<String, String> =
            serde_json::from_str(&self.blobs.get(id)?).map_err(|_| Error::InvalidQuery)?;
        let files = refs
            .into_iter()
            .map(|(path, key)| {
                validate(&path)?;
                Ok((path, self.source(&key)?))
            })
            .collect::<Result<Files>>()?;
        self.files.insert(id.into(), files.clone());
        Ok(files)
    }

    pub fn snapshot(&mut self, id: &str, iteration: Iteration) -> Result<Arc<Snapshot>> {
        if let Some(snapshot) = self.snapshots.get(id) {
            // Iteration belongs to the referencing SQLite row, not the blob.
            let mut snapshot = snapshot.clone();
            if snapshot.meta.iteration != iteration {
                Arc::make_mut(&mut snapshot).meta.iteration = iteration;
            }
            return Ok(snapshot);
        }
        let v: Value =
            serde_json::from_str(&self.blobs.get(id)?).map_err(|_| Error::InvalidQuery)?;
        let text = |k: &str| v[k].as_str().ok_or(Error::InvalidQuery);
        let num = |k: &str| v[k].as_f64().ok_or(Error::InvalidQuery);
        let snapshot = Arc::new(Snapshot {
            bounds: Bounds::new(
                CanvasPoint {
                    x: num("x")?,
                    y: num("y")?,
                },
                num("w")?,
                num("h")?,
            )
            .map_err(|_| Error::InvalidQuery)?,
            name: text("name")?.into(),
            meta: Metadata {
                iteration,
                content: self.source(text("source")?)?,
                dependencies: self.files(text("deps")?)?,
                pinned: v["pinned"] == true,
                favorite: v["favorite"] == true,
                created: v["created"].as_i64().unwrap_or_default(),
                updated: v["updated"].as_i64().unwrap_or_default(),
                breakpoints: serde_json::from_value(v["points"].clone())
                    .map_err(|_| Error::InvalidQuery)?,
            },
        });
        self.snapshots.insert(id.into(), snapshot.clone());
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_sources_are_never_written_to_disk() -> Result<()> {
        for name in [":memory:", "", "file:hoop?mode=memory&cache=private"] {
            let store = crate::Store::open(name)?;
            assert!(store.blobs.root.is_none());
        }
        Ok(())
    }

    #[test]
    fn one_load_reuses_decoded_manifests_but_keeps_row_iterations() -> Result<()> {
        let blobs = Blobs::new(None);
        let files = Files::from([(
            "components/title.tsx".into(),
            "export const title = 1".into(),
        )]);
        let deps = blobs.save_files(&files)?;
        let snapshot = Snapshot {
            bounds: Bounds::new(CanvasPoint { x: 0., y: 1. }, 20., 30.)
                .map_err(|_| Error::InvalidQuery)?,
            name: "Cover".into(),
            meta: Metadata {
                dependencies: files,
                ..Default::default()
            },
        };
        let id = blobs.save_snapshot(&snapshot)?;
        let mut reader = blobs.reader()?;
        let first = reader.snapshot(&id, Iteration(1))?;
        // Force a failure on any reread, even if an Arc still owns the data.
        blobs.memory.borrow_mut().clear();
        assert!(Arc::ptr_eq(&first, &reader.snapshot(&id, Iteration(1))?));
        let next = reader.snapshot(&id, Iteration(2))?;
        assert_eq!(next.meta.iteration, Iteration(2));
        assert_eq!(first.meta.iteration, Iteration(1));
        assert_eq!(reader.files(&deps)?, first.meta.dependencies);
        assert!(blobs.reader()?.snapshot(&id, Iteration(1)).is_err());
        Ok(())
    }
}
