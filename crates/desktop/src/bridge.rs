//! Wake Rune when the local agent or the preview worker has data. Never wait for
//! the renderer or an MCP client on the UI thread.
use hoop_core::{FrameId, library::Entry};
use hoop_design::Preview;
use hoop_ui::desktop::{Desktop, Update};
use std::{cell::RefCell, collections::BTreeMap, sync::mpsc, thread};

struct Job {
    id: FrameId,
    iteration: u64,
    source: String,
    width: u32,
    height: u32,
}

impl Job {
    fn new(entry: &Entry, id: FrameId) -> Option<Self> {
        let meta = entry.meta(id)?;
        let (_, w, h) = entry.project.frame(id)?.bounds.geometry();
        Some(Self {
            id,
            iteration: meta.iteration,
            source: meta.content.clone(),
            width: w.round() as u32,
            height: h.round() as u32,
        })
    }
    fn render(&self) -> Option<Preview> {
        match hoop_runtime::Renderer::default().render(&self.source, self.width, self.height) {
            Ok(p) => Preview::from_rgba(self.width, self.height, p.rgba.clone()),
            Err(e) => {
                eprintln!("Hoop: preview {:?}: {e}", self.id);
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
        .flat_map(|e| e.metadata.keys().filter_map(|&id| Job::new(e, id)))
        .collect();
    for job in jobs {
        s.preview_ready(job.id, job.iteration, job.render());
    }
}

pub struct Bridge {
    queue: mpsc::SyncSender<Job>,
    pending: RefCell<BTreeMap<FrameId, u64>>,
    ready: mpsc::Receiver<(FrameId, u64, Option<Preview>)>,
    requests: mpsc::Receiver<hoop_server::Request>,
}

impl Bridge {
    pub fn start(wake: rune::Waker, serve: bool) -> Self {
        let (queue, rx) = mpsc::sync_channel::<Job>(16);
        let (tx, ready) = mpsc::sync_channel(2);
        let notify = wake.clone();
        thread::spawn(move || {
            for job in rx {
                if tx.send((job.id, job.iteration, job.render())).is_err() {
                    break;
                }
                notify();
            }
        });
        let (send, requests) = mpsc::sync_channel(32);
        if serve
            && let Err(e) = hoop_server::start(move |request| {
                if send.send(request).is_ok() {
                    wake()
                }
            })
        {
            eprintln!("Hoop: cannot start local MCP server: {e}");
        }
        Self {
            queue,
            pending: Default::default(),
            ready,
            requests,
        }
    }
    pub fn request(&self, entry: &Entry, id: FrameId) {
        let Some(meta) = entry.meta(id) else { return };
        let mut pending = self.pending.borrow_mut();
        if pending.get(&id) != Some(&meta.iteration)
            && let Some(job) = Job::new(entry, id)
            && self.queue.try_send(job).is_ok()
        {
            pending.insert(id, meta.iteration);
        }
    }
    pub fn poll(&mut self) -> Option<Update> {
        if let Ok((id, iteration, preview)) = self.ready.try_recv() {
            if self.pending.get_mut().get(&id) == Some(&iteration) {
                self.pending.get_mut().remove(&id);
            }
            return Some(Box::new(move |s| s.preview_ready(id, iteration, preview)));
        }
        let request = self.requests.try_recv().ok()?;
        Some(Box::new(move |s| {
            s.agent_update(|library, host| {
                request.apply(
                    library,
                    |change| host.save(change),
                    hoop_storage::local_project,
                )
            });
        }))
    }
}
