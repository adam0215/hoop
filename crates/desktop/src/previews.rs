//! Render the restored viewport while the native window is being created.
//! The same queue stays alive for later navigation and edits.
use hoop_core::{
    Bounds, Camera, FrameId, Project,
    library::{Entry, Metadata},
};
use hoop_design::Preview;
use hoop_storage::PreviewCache;
use hoop_ui::desktop::{Desktop, INITIAL_SIZE, PreviewRequest, Update, visible_previews};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, mpsc},
    thread,
};

const MAX_PENDING: usize = 16;

pub fn library_key(path: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    hash.finish()
}

struct Cache {
    library: u64,
    db: PreviewCache,
}

struct Cached {
    image: Preview,
    rgba: Arc<[u8]>,
}

struct Job {
    request: PreviewRequest,
    source: Metadata,
    width: u32,
    height: u32,
}

impl Job {
    fn new(entry: &Entry, request: PreviewRequest) -> Option<Self> {
        let id = request.id;
        let meta = entry.meta(id)?;
        if request.iteration == meta.iteration {
            Some(Self::from_frame(
                entry.project.frame(id)?.bounds,
                meta,
                request,
            ))
        } else {
            let version = entry.version(id, request.iteration)?;
            Some(Self::from_frame(version.bounds, &version.meta, request))
        }
    }

    fn from_frame(bounds: Bounds, meta: &Metadata, request: PreviewRequest) -> Self {
        let (_, w, h) = bounds.geometry();
        Self {
            request,
            source: meta.clone(),
            width: w.round() as u32,
            height: h.round() as u32,
        }
    }

    fn key(&self, library: u64) -> u64 {
        // Bump the format tag when the renderer changes.
        let mut hash = DefaultHasher::new();
        (
            "tsx-rgba-v1",
            env!("CARGO_PKG_VERSION"),
            library,
            self.request.id,
            &self.source.content,
            &self.source.dependencies,
            self.width,
            self.height,
            self.request.target,
            self.request.iteration,
        )
            .hash(&mut hash);
        hash.finish()
    }

    fn cached(&self, cache: &Cache, images: &rune::ImageCache) -> Option<Cached> {
        let (w, h) = self.request.target;
        let bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        let rgba: Arc<[u8]> = cache.db.get(self.key(cache.library), bytes)?.into();
        let image = Preview::warm(images, w, h, rgba.clone())?;
        rune::marks::mark("hoop.preview.hit");
        Some(Cached { image, rgba })
    }

    fn render(&self) -> Option<Arc<hoop_runtime::Preview>> {
        let document = hoop_runtime::document(
            self.request.id.number,
            &self.source.content,
            &self.source.dependencies,
        );
        match hoop_runtime::Renderer::default().web(
            document,
            self.width,
            self.height,
            self.request.target,
        ) {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("Hoop: preview {:?}: {e}", self.request.id);
                None
            }
        }
    }

    fn render_and_send(
        &self,
        cached: Option<Cached>,
        cache: Option<&mut Cache>,
        deliver: &impl Fn(Reply) -> bool,
    ) -> bool {
        let request = self.request;
        let pixels = self.render();
        if let (Some(previous), Some(current)) = (cached, &pixels)
            && previous.rgba.as_ref() == current.rgba
        {
            // Reuse the warmed texture. No disk write or second GPU upload.
            return deliver(Reply {
                request,
                image: Some(previous.image),
                provisional: false,
            });
        }

        if !deliver(Reply {
            request,
            image: pixels.as_ref().and_then(|p| self.image(p)),
            provisional: false,
        }) {
            return false;
        }
        // Wake the UI before doing any cache maintenance.
        if let (Some(cache), Some(p)) = (cache, pixels) {
            let _ = cache.db.put(self.key(cache.library), &p.rgba);
        }
        true
    }

    fn image(&self, pixels: &hoop_runtime::Preview) -> Option<Preview> {
        let (w, h) = self.request.target;
        Preview::from_rgba(w, h, pixels.rgba.clone())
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
        s.preview_ready(job.request, job.render().and_then(|p| job.image(&p)));
    }
}

fn open_cache(library: u64) -> Option<Cache> {
    let dir = crate::startup::cache()?;
    std::fs::create_dir_all(&dir).ok()?;
    let db = PreviewCache::open(&dir.join("preview-cache.sqlite")).ok()?;
    Some(Cache { library, db })
}

struct Reply {
    request: PreviewRequest,
    image: Option<Preview>,
    provisional: bool,
}

pub struct Worker {
    queue: mpsc::SyncSender<Job>,
    pending: RefCell<BTreeSet<FrameId>>,
    ready: mpsc::Receiver<Reply>,
    resume: Option<mpsc::Sender<()>>,
}

impl Worker {
    pub fn restore(
        status: Arc<super::SaveStatus>,
        library: Option<u64>,
        project: &Project,
        metadata: &BTreeMap<FrameId, Metadata>,
        camera: Camera,
    ) -> Option<Self> {
        let jobs: Vec<_> = visible_previews(project, camera, INITIAL_SIZE)
            .filter_map(|(id, count)| {
                let meta = metadata.get(&id)?;
                let request = PreviewRequest::for_frame(project, id, meta.iteration, count)?;
                Some(Job::from_frame(project.frame(id)?.bounds, meta, request))
            })
            .collect();
        (!jobs.is_empty()).then(|| Self::spawn(status, jobs, move || library.and_then(open_cache)))
    }

    pub fn start(status: Arc<super::SaveStatus>, library: Option<u64>) -> Self {
        Self::spawn(status, Vec::new(), move || library.and_then(open_cache))
    }

    fn spawn(
        status: Arc<super::SaveStatus>,
        initial: Vec<Job>,
        open: impl FnOnce() -> Option<Cache> + Send + 'static,
    ) -> Self {
        let pending = RefCell::new(initial.iter().map(|j| j.request.id).collect());
        let (queue, rx) = mpsc::sync_channel::<Job>(MAX_PENDING);
        let (tx, ready) = mpsc::sync_channel(4);
        let (resume, launched) = mpsc::channel();
        thread::spawn(move || {
            let deliver = |reply: Reply| {
                if reply.image.is_some() {
                    rune::marks::mark("hoop.preview.ready");
                }
                if tx.send(reply).is_err() {
                    return false;
                }
                if let Some(wake) = status.wake.get() {
                    wake();
                }
                true
            };

            let mut cache = open();
            let mut missing = Vec::new();
            let mut refresh = Vec::new();
            // The UI is notified by deliver after decoding. Do not initialize
            // Rune's image workers on launches with no saved viewport.
            if let Some(cache) = &cache
                && !initial.is_empty()
            {
                let images = rune::ImageCache::new(Arc::new(|| {}));
                for job in initial {
                    rune::marks::mark("hoop.preview.start");
                    if let Some(cached) = job.cached(cache, &images) {
                        if !deliver(Reply {
                            request: job.request,
                            image: Some(cached.image.clone()),
                            provisional: true,
                        }) {
                            return;
                        }
                        refresh.push((job, cached));
                    } else {
                        missing.push(job);
                    }
                }
            } else {
                missing = initial;
            }

            let mut render =
                |job: Job, cached| job.render_and_send(cached, cache.as_mut(), &deliver);
            for job in missing {
                if !render(job, None) {
                    return;
                }
            }
            // Only initial cache hits need a second pass. Keep them pending until
            // the same renderer as MCP has checked fonts and dynamic programs.
            if !refresh.is_empty() && launched.recv().is_err() {
                return;
            }
            for (job, cached) in refresh {
                if !render(job, Some(cached)) {
                    return;
                }
            }
            for job in rx {
                if !render(job, None) {
                    break;
                }
            }
        });
        Self {
            queue,
            pending,
            ready,
            resume: Some(resume),
        }
    }

    pub fn request(&self, entry: &Entry, request: PreviewRequest) {
        // In-flight requests survive the handoff from storage to the UI.
        let mut pending = self.pending.borrow_mut();
        if pending.len() < MAX_PENDING
            && !pending.contains(&request.id)
            && let Some(job) = Job::new(entry, request)
            && self.queue.try_send(job).is_ok()
        {
            pending.insert(request.id);
        }
    }

    pub fn poll(&mut self, launched: bool) -> Option<Update> {
        if launched && let Some(resume) = self.resume.take() {
            let _ = resume.send(());
        }
        let Reply {
            request,
            image,
            provisional,
        } = self.ready.try_recv().ok()?;
        if !provisional {
            self.pending.get_mut().remove(&request.id);
        }
        Some(Box::new(move |s| {
            if s.library.tabs.warm(request.id.project) && s.preview_ready(request, image) {
                rune::marks::mark("hoop.preview.installed");
                if !provisional {
                    rune::marks::mark("hoop.preview.rendered");
                }
            }
            true
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn job() -> Job {
        Job {
            request: PreviewRequest {
                id: FrameId {
                    project: hoop_core::ProjectId(1),
                    number: 0,
                },
                target: (64, 64),
                iteration: 1,
            },
            source: Metadata::default(),
            width: 128,
            height: 128,
        }
    }

    #[test]
    fn cache_tracks_library_program_and_dimensions() {
        let mut job = job();
        let original = job.key(1);
        assert_ne!(original, job.key(2));
        job.source.content = "export default () => <div/>".into();
        assert_ne!(original, job.key(1));
        job.source.content = "".into();
        job.source
            .dependencies
            .insert("tokens.ts".into(), "export const tone = 'red'".into());
        assert_ne!(original, job.key(1));
        job.source.dependencies.clear();
        job.request.target = (32, 32);
        assert_ne!(original, job.key(1));
        job.request.target = (64, 64);
        job.width = 129;
        assert_ne!(original, job.key(1));
        job.width = 128;
        job.request.iteration += 1;
        assert_ne!(original, job.key(1));
    }

    #[test]
    fn stale_hit_is_provisional_until_the_shared_renderer_runs()
    -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("hoop-stale-{}.sqlite", std::process::id()));
        let mut db = PreviewCache::open(&path)?;
        let mut job = job();
        job.source.content =
            "import Swatch from '../components/Swatch'; export default Swatch".into();
        job.source.dependencies.insert(
            "components/Swatch.tsx".into(),
            "export default () => <div className='h-screen' style={{background:'red'}}/>".into(),
        );
        let key = job.key(1);
        db.put(key, &vec![0; 64 * 64 * 4])?;
        let mut worker = Worker::spawn(Default::default(), vec![job], move || {
            Some(Cache { library: 1, db })
        });
        let timeout = Duration::from_secs(30);
        let cached = worker.ready.recv_timeout(timeout)?;
        assert!(cached.provisional && cached.image.is_some());
        assert!(worker.ready.try_recv().is_err());
        worker
            .resume
            .take()
            .ok_or("missing launch signal")?
            .send(())?;
        let checked = worker.ready.recv_timeout(timeout)?;
        assert!(!checked.provisional && checked.image.is_some());

        // The worker delivers before writing. Wait for the queue to close,
        // then reopen and verify that the stale transparent pixels are gone.
        drop(worker.queue);
        assert!(matches!(
            worker.ready.recv_timeout(timeout),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        let db = PreviewCache::open(&path)?;
        assert_eq!(
            db.get(key, 64 * 64 * 4),
            Some([255, 0, 0, 255].repeat(64 * 64))
        );
        drop(db);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
