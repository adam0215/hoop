//! Immutable objects are durable before SQLite switches any manifest pointers.
//! A failed transaction can leave an unreachable object, never a partial file.
use hoop_core::{
    Bounds, CanvasPoint,
    library::Metadata,
    workspace::{Files, Snapshot},
};
use rusqlite::{Error, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
};

pub struct Blobs {
    root: Option<PathBuf>,
    memory: RefCell<BTreeMap<String, Arc<str>>>,
    shared: RefCell<BTreeMap<String, Weak<str>>>,
}
fn io(e: std::io::Error) -> Error {
    Error::ToSqlConversionFailure(Box::new(e))
}
fn key(data: &str) -> String {
    format!("{:x}", Sha256::digest(data.as_bytes()))
}
impl Blobs {
    pub fn new(db: &Path) -> Self {
        Self {
            root: (db != Path::new(":memory:")).then(|| db.with_extension("blobs")),
            memory: RefCell::default(),
            shared: RefCell::default(),
        }
    }
    pub fn put(&self, data: &str) -> Result<String> {
        let id = key(data);
        if let Some(root) = &self.root {
            fs::create_dir_all(root).map_err(io)?;
            let path = root.join(&id);
            if !path.try_exists().map_err(io)? {
                let tmp = root.join(format!(".{id}.{}.part", std::process::id()));
                let mut file = fs::File::create(&tmp).map_err(io)?;
                file.write_all(data.as_bytes()).map_err(io)?;
                file.sync_all().map_err(io)?;
                drop(file);
                fs::rename(tmp, path).map_err(io)?;
                #[cfg(unix)]
                fs::File::open(root)
                    .and_then(|f| f.sync_all())
                    .map_err(io)?;
            }
        } else {
            self.memory
                .borrow_mut()
                .entry(id.clone())
                .or_insert_with(|| data.into());
        }
        Ok(id)
    }
    pub fn get(&self, id: &str) -> Result<Arc<str>> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::InvalidQuery);
        }
        if let Some(data) = self.shared.borrow().get(id).and_then(Weak::upgrade) {
            return Ok(data);
        }
        let data: Arc<str> = if let Some(root) = &self.root {
            fs::read_to_string(root.join(id)).map_err(io)?.into()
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
        self.shared
            .borrow_mut()
            .insert(id.into(), Arc::downgrade(&data));
        Ok(data)
    }
    pub fn save_files(&self, files: &Files) -> Result<String> {
        let refs = files
            .iter()
            .map(|(p, s)| Ok((p, self.put(s)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        self.put(&json!(refs).to_string())
    }
    pub fn files(&self, id: &str) -> Result<Files> {
        let refs: BTreeMap<String, String> =
            serde_json::from_str(&self.get(id)?).map_err(|_| Error::InvalidQuery)?;
        refs.into_iter()
            .map(|(path, key)| Ok((path, self.get(&key)?)))
            .collect()
    }
    pub fn save_snapshot(&self, s: &Snapshot) -> Result<String> {
        let (p, w, h) = s.bounds.geometry();
        let m = &s.meta;
        self.put(&json!({"source":self.put(&m.content)?,"deps":self.save_files(&m.dependencies)?,"name":s.name,
            "x":p.x,"y":p.y,"w":w,"h":h,"points":m.breakpoints,"pinned":m.pinned}).to_string())
    }
    pub fn snapshot(&self, id: &str, iteration: u64) -> Result<Snapshot> {
        let v: Value = serde_json::from_str(&self.get(id)?).map_err(|_| Error::InvalidQuery)?;
        let text = |k: &str| v[k].as_str().ok_or(Error::InvalidQuery);
        let num = |k: &str| v[k].as_f64().ok_or(Error::InvalidQuery);
        Ok(Snapshot {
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
                content: self.get(text("source")?)?.to_string(),
                dependencies: self.files(text("deps")?)?,
                pinned: v["pinned"] == true,
                breakpoints: serde_json::from_value(v["points"].clone())
                    .map_err(|_| Error::InvalidQuery)?,
                ..Default::default()
            },
        })
    }
}
