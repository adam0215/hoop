//! Wake Rune when the local agent or the preview worker has data. Never wait for
//! the renderer or an MCP client on the UI thread.
use hoop_core::{FrameId, library::Entry};
use hoop_design::Preview;
use hoop_ui::desktop::{Desktop, PreviewRequest, Update, WebRequest};
use std::{cell::RefCell, collections::BTreeSet, sync::mpsc, thread};

const MAX_PENDING: usize = 16;

struct Job {
    request: PreviewRequest,
    source: hoop_core::library::Metadata,
    width: u32,
    height: u32,
}

impl Job {
    fn new(entry: &Entry, request: PreviewRequest) -> Option<Self> {
        let id = request.id;
        let meta = entry.meta(id)?;
        let (meta, bounds) = if request.iteration == meta.iteration {
            (meta, entry.project.frame(id)?.bounds)
        } else {
            let version = entry.version(id, request.iteration)?;
            (&version.meta, version.bounds)
        };
        let (_, w, h) = bounds.geometry();
        Some(Self {
            request,
            source: meta.clone(),
            width: w.round() as u32,
            height: h.round() as u32,
        })
    }
    fn render(&self) -> Option<Preview> {
        let target = self.request.target;
        let document = hoop_runtime::document(
            self.request.id.number,
            &self.source.content,
            &self.source.dependencies,
        );
        match hoop_runtime::Renderer::default().web(document, self.width, self.height, target) {
            Ok(p) => Preview::from_rgba(target.0, target.1, p.rgba.clone()),
            Err(e) => {
                eprintln!("Hoop: preview {:?}: {e}", self.request.id);
                None
            }
        }
    }
}

pub fn preload(s: &mut Desktop) {
    let jobs: Vec<_> = s
        .library
        .projects
        .iter()
        .flat_map(|e| {
            e.metadata
                .keys()
                .filter_map(|&id| Job::new(e, PreviewRequest::new(e, id, e.metadata.len())?))
        })
        .collect();
    for job in jobs {
        s.preview_ready(job.request, job.render());
    }
}

mod browser;

pub struct Bridge {
    web: browser::Stream,
    pub threads: Option<crate::threads::Worker>,
    queue: mpsc::SyncSender<Job>,
    pending: RefCell<BTreeSet<FrameId>>,
    ready: mpsc::Receiver<(PreviewRequest, Option<Preview>)>,
    requests: mpsc::Receiver<hoop_server::Request>,
}

impl Bridge {
    pub fn start(wake: rune::Waker, serve: bool, simulated: bool) -> Self {
        let web = browser::Stream::new(wake.clone());
        let (queue, rx) = mpsc::sync_channel::<Job>(MAX_PENDING);
        let (tx, ready) = mpsc::sync_channel(2);
        let notify = wake.clone();
        thread::spawn(move || {
            for job in rx {
                if tx.send((job.request, job.render())).is_err() {
                    break;
                }
                notify();
            }
        });
        let (send, requests) = mpsc::sync_channel(32);
        let signal = wake.clone();
        let mut online = serve;
        if serve
            && let Err(e) = hoop_server::start(move |request| {
                if send.send(request).is_ok() {
                    wake()
                }
            })
        {
            online = false;
            eprintln!("Hoop: cannot start local MCP server: {e}");
        }
        Self {
            web,
            threads: online.then(|| {
                let provider = if simulated {
                    hoop_integrations::Codex::simulator(
                        std::env::var_os("HOOP_SIM_SCENARIO").map(Into::into),
                        std::env::var_os("HOOP_SIM_LOG").map(Into::into),
                    )
                } else {
                    hoop_integrations::Codex::default()
                };
                crate::threads::Worker::start(provider, signal)
            }),
            queue,
            pending: Default::default(),
            ready,
            requests,
        }
    }
    pub fn request(&self, entry: &Entry, request: PreviewRequest) {
        // At most one in-flight job per frame. Completion wakes the UI,
        // which will request a newer iteration or raster size if necessary.
        let mut pending = self.pending.borrow_mut();
        if pending.len() < MAX_PENDING
            && !pending.contains(&request.id)
            && let Some(job) = Job::new(entry, request)
            && self.queue.try_send(job).is_ok()
        {
            pending.insert(request.id);
        }
    }
    pub fn web(&self, req: WebRequest) -> bool {
        self.web.send(req)
    }
    pub fn poll(&mut self) -> Option<Update> {
        if let Some(update) = self.web.poll() {
            return Some(update);
        }
        if let Some(response) = self.threads.as_ref().and_then(|w| w.poll()) {
            return Some(Box::new(move |s| {
                s.thread_response(response);
                true
            }));
        }
        if let Ok((request, preview)) = self.ready.try_recv() {
            self.pending.get_mut().remove(&request.id);
            // A tab can hibernate or close while the worker is decoding.
            return Some(Box::new(move |s| {
                if s.library.tabs.warm(request.id.project) {
                    s.preview_ready(request, preview)
                }
                true
            }));
        }
        let request = self.requests.try_recv().ok()?;
        Some(Box::new(move |s| {
            let mut relinked = None;
            let reply = s.agent_update(|library, host| {
                if host.save_failed() {
                    return request.recover(library);
                }
                request.apply(
                    library,
                    |change| {
                        if let hoop_core::library::Change::Link(id, _) = &change {
                            relinked = Some(*id);
                        }
                        host.save(change);
                    },
                    hoop_storage::local_project,
                )
            });
            if let Some(id) = relinked {
                s.thread_changed(id);
            }
            reply.finish(|destination| s.show_destination(destination));
            true
        }))
    }
}
