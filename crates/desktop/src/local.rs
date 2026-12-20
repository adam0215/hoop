//! Bridge the live desktop to background storage, preview and provider workers.
use crate::{bridge, chrono_now, previews};
use hoop_core::library::{Change, Details};
use hoop_storage::{Canvases, Store, date, local_project};
use hoop_ui::desktop::{Desktop, Host};
use std::{
    env, fs,
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread,
};

#[derive(Default)]
pub(crate) struct SaveStatus {
    failed: AtomicBool,
    pub(crate) wake: OnceLock<rune::Waker>,
}

impl SaveStatus {
    fn fail(&self) {
        self.failed.store(true, Ordering::Release);
        if let Some(wake) = self.wake.get() {
            wake();
        }
    }
}

type Restored = (Canvases, Option<previews::Worker>);

#[derive(Default)]
pub(crate) struct Local {
    status: Arc<SaveStatus>,
    restore: Option<Receiver<Result<Restored, String>>>,
    previews: std::cell::OnceCell<previews::Worker>,
    preview_cache: Option<u64>,
    connecting: Option<Receiver<bridge::Bridge>>,
    bridge: Option<bridge::Bridge>,
    simulated: bool,
    updates: Option<Sender<Change>>,
    writer: Option<thread::JoinHandle<()>>,
}
impl Host for Local {
    fn web(&self, req: hoop_ui::desktop::WebRequest) -> bool {
        self.bridge.as_ref().is_some_and(|b| b.web(req))
    }
    fn start(&mut self, wake: rune::Waker) {
        let _ = self.status.wake.set(wake.clone());
        let serve = self.updates.is_some();
        let simulated = self.simulated;
        let (tx, rx) = channel();
        self.connecting = Some(rx);
        // Binding the MCP socket and starting the provider worker
        // must not delay the first paint.
        thread::spawn(move || {
            let bridge = bridge::Bridge::start(wake.clone(), serve, simulated);
            if tx.send(bridge).is_ok() {
                wake();
            }
        });
    }
    fn poll(&mut self) -> Option<hoop_ui::desktop::Update> {
        // No MCP command may observe an incomplete library.
        if let Some(restore) = &self.restore {
            let result = match restore.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("Storage worker stopped".into()),
                Ok(data) => data.map(|(canvases, worker)| {
                    if let Some(worker) = worker {
                        self.previews = worker.into();
                    }
                    canvases
                }),
            };
            if result.is_err() {
                self.connecting = None;
                self.bridge = None;
            }
            self.restore = None;
            return Some(Box::new(move |s| match result {
                Ok(data) => {
                    data.install(&mut s.library);
                    // Navigation and cameras belong to the index. Repaint the
                    // current tab without replaying a stale open over user input.
                    matches!(s.route(), hoop_ui::desktop::Route::Canvas(_))
                }
                Err(error) => {
                    eprintln!("Hoop: cannot load canvases: {error}");
                    s.restore_failed();
                    true
                }
            }));
        }
        if let Some(previews) = self.previews.get_mut()
            && let Some(update) = previews.poll(self.status.wake.get().is_some())
        {
            return Some(update);
        }
        if let Some(rx) = &self.connecting {
            self.bridge = Some(rx.try_recv().ok()?);
            self.connecting = None;
            return Some(Box::new(Desktop::connected));
        }
        self.bridge.as_mut()?.poll()
    }
    fn request(
        &self,
        entry: &hoop_core::library::Entry,
        request: hoop_ui::desktop::PreviewRequest,
    ) {
        // A restored worker already owns the first viewport. Defer ordinary
        // jobs until the window opens, including CPU-first launches on Linux.
        if self.status.wake.get().is_some() {
            self.previews
                .get_or_init(|| previews::Worker::start(self.status.clone(), self.preview_cache))
                .request(entry, request);
        }
    }
    fn request_visible(
        &self,
        entry: &hoop_core::library::Entry,
        requests: &[hoop_ui::desktop::PreviewRequest],
    ) {
        if requests.is_empty() {
            self.clear_visible();
        } else if self.status.wake.get().is_some() {
            self.previews
                .get_or_init(|| previews::Worker::start(self.status.clone(), self.preview_cache))
                .visible(entry, requests);
        }
    }

    fn clear_visible(&self) {
        if let Some(worker) = self.previews.get() {
            worker.clear();
        }
    }

    fn integrated(&self) -> bool {
        self.bridge.as_ref().is_some_and(|b| b.threads.is_some())
    }
    fn thread_request(&self, request: hoop_ui::desktop::threads::Request) -> bool {
        self.bridge
            .as_ref()
            .and_then(|b| b.threads.as_ref())
            .is_some_and(|w| w.request(request))
    }
    fn now(&self) -> i64 {
        chrono_now()
    }
    fn date(&self, unix: i64) -> String {
        date(unix)
    }
    fn time(&self, unix: i64) -> String {
        hoop_storage::time(unix)
    }
    fn save_failed(&self) -> bool {
        self.status.failed.load(Ordering::Acquire)
    }
    fn save(&mut self, change: Change) {
        if self.preview_cache.is_some()
            && let Change::Workspace(_, _, rows) = &change
            && !rows.is_empty()
        {
            self.previews
                .get_or_init(|| previews::Worker::start(self.status.clone(), self.preview_cache))
                .published(rows);
        }
        if !self.save_failed()
            && let Some(tx) = &self.updates
            && tx.send(change).is_err()
        {
            self.status.fail();
            eprintln!("Hoop: database writer stopped");
        }
    }
    fn local_details(&self, name: String) -> Details {
        local_project(name)
    }
}
impl Drop for Local {
    fn drop(&mut self) {
        drop(self.updates.take());
        if let Some(worker) = self.writer.take()
            && worker.join().is_err()
        {
            eprintln!("Hoop: could not flush changes");
        }
    }
}

pub(crate) fn database() -> std::io::Result<PathBuf> {
    if let Some(path) = env::var_os("HOOP_DB") {
        return Ok(path.into());
    }
    let base = if cfg!(target_os = "windows") {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|v| PathBuf::from(v).join("Library/Application Support"))
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/share")))
    };
    let dir = base
        .ok_or(std::io::Error::other("Missing data directory"))?
        .join("Hoop");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("hoop.sqlite"))
}

/// Start I/O before Rune enters the native event loop. The initializer
/// only joins the index read, leaving canvas restoration on the same worker.
pub(crate) fn launch(
    path: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static,
    simulated: bool,
    staged: bool,
) -> impl FnOnce() -> Result<Desktop, Box<dyn std::error::Error>> {
    let (tx, rx) = channel();
    let (ready, start) = channel();
    let status = Arc::new(SaveStatus::default());
    let worker_status = status.clone();
    let (complete, canvases) = channel();
    let writer = thread::spawn(move || {
        let store = match path().and_then(|path| Store::open(path).map_err(std::io::Error::other)) {
            Ok(store) => store,
            Err(e) => {
                let _ = ready.send(Err(e.to_string()));
                return;
            }
        };
        rune::marks::mark("hoop.storage.open");
        let eager = cfg!(target_os = "macos") && staged && !simulated;
        let preview_cache = if staged && !simulated && !cfg!(test) {
            store.file_path().map(previews::library_key)
        } else {
            None
        };
        let mut published = false;
        let mut previews = None;
        let result = store
            .load_with_previews(
                |library| {
                    rune::marks::mark("hoop.index.ready");
                    published = ready.send(Ok((library, preview_cache))).is_ok();
                },
                |project, metadata, camera| {
                    if eager {
                        previews = previews::Worker::restore(
                            worker_status.clone(),
                            preview_cache,
                            project,
                            metadata,
                            camera,
                        );
                    }
                },
            )
            .map(|canvases| (canvases, previews))
            .map_err(|e| e.to_string());
        if !published {
            if let Err(e) = result {
                let _ = ready.send(Err(e));
            }
            return;
        }
        if complete.send(result).is_ok()
            && let Some(wake) = worker_status.wake.get()
        {
            wake();
        }
        if let Err(e) = store.writer(&rx) {
            worker_status.fail();
            eprintln!("Hoop: save failed: {e}");
            // Keep exclusive ownership until shutdown. Later changes may depend
            // on the failed write, so never replay them.
            rx.iter().for_each(drop);
        }
    });
    move || {
        rune::marks::mark("hoop.index.wait");
        let (mut library, preview_cache) = start.recv()??;
        rune::marks::mark("hoop.index.installed");
        let restore = if staged {
            Some(canvases)
        } else {
            canvases.recv()??.0.install(&mut library);
            None
        };
        Ok(Desktop::new(
            library,
            Box::new(Local {
                status,
                restore,
                simulated,
                updates: Some(tx),
                writer: Some(writer),
                bridge: None,
                connecting: None,
                previews: Default::default(),
                preview_cache,
            }),
        ))
    }
}
