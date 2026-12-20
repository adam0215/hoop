//! Render the restored viewport while the native window is being created.
//! The same queue stays alive for later navigation and edits.
use hoop_core::{
    Camera, FrameId, Project,
    library::{Entry, Metadata, Revision},
};
use hoop_design::Preview;
use hoop_storage::PreviewCache;
use hoop_ui::desktop::{Desktop, INITIAL_SIZE, PreviewRequest, Update, visible_previews};
use std::{
    collections::{BTreeMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Condvar, Mutex, MutexGuard, mpsc},
    thread,
};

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
}

impl Job {
    fn new(entry: &Entry, request: PreviewRequest) -> Option<Self> {
        let id = request.id;
        let meta = entry.meta(id)?;
        let source = if request.iteration == meta.iteration {
            meta
        } else {
            &entry.version(id, request.iteration)?.meta
        };
        Some(Self {
            request,
            source: source.clone(),
        })
    }

    fn key(&self, library: u64) -> u64 {
        self.key_at(library, self.request.target)
    }

    fn key_at(&self, library: u64, target: (u32, u32)) -> u64 {
        // Bump the format tag when the renderer changes.
        let mut hash = DefaultHasher::new();
        (
            "tsx-rgba-v2",
            env!("CARGO_PKG_VERSION"),
            library,
            self.request.id,
            &self.source.content,
            &self.source.dependencies,
            self.request.layout.0,
            self.request.layout.1,
            target,
            self.request.iteration,
        )
            .hash(&mut hash);
        hash.finish()
    }

    fn cached(&self, cache: &Cache, images: &rune::ImageCache) -> Option<Cached> {
        let (w, h) = self.request.target;
        if w == 0 || h == 0 {
            return None;
        }
        let bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        let rgba: Arc<[u8]> = cache
            .db
            .get(self.key(cache.library), bytes)
            .or_else(|| {
                // The MCP validator captures full resolution. Supply a bounded
                // placeholder at the requested size until Chromium refreshes it.
                let full = self.request.layout;
                if full == (w, h) || self.request.layout.0 < w || self.request.layout.1 < h {
                    return None;
                }
                let len = (self.request.layout.0 as usize)
                    .checked_mul(self.request.layout.1 as usize)?
                    .checked_mul(4)?;
                let source = cache.db.get(self.key_at(cache.library, full), len)?;
                Some(reduce(source, full, (w, h)))
            })?
            .into();
        // Only the cache worker waits for mip levels and texture preparation.
        let decoded = images.rgba(w, h, rgba.clone());
        decoded.warm();
        decoded.wait().ok()?;
        let image = Preview::from_pixels(decoded.pixels().clone());
        rune::marks::mark("hoop.preview.hit");
        Some(Cached { image, rgba })
    }

    fn document(&self) -> serde_json::Value {
        hoop_runtime::document(
            self.request.id.number,
            &self.source.content,
            &self.source.dependencies,
        )
    }

    fn validated(&self) -> Option<Arc<hoop_runtime::Preview>> {
        if self.request.target != self.request.layout {
            return None;
        }
        hoop_runtime::Renderer::default().recent(
            self.document(),
            self.request.layout.0,
            self.request.layout.1,
            self.request.target,
        )
    }

    fn finish(
        self: &Arc<Self>,
        result: Result<Arc<hoop_runtime::Preview>, String>,
        cached: Option<Cached>,
        cache: Option<&mut Cache>,
        deliver: &impl Fn(Reply) -> bool,
    ) -> bool {
        let pixels = match result {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Hoop: preview {:?}: {e}", self.request.id);
                return deliver(Reply {
                    job: self.clone(),
                    image: None,
                    provisional: false,
                });
            }
        };
        if let Some(previous) = cached
            && previous.rgba.as_ref() == pixels.rgba
        {
            // Reuse the warmed texture. No disk write or second GPU upload.
            return deliver(Reply {
                job: self.clone(),
                image: Some(previous.image),
                provisional: false,
            });
        }

        if !deliver(Reply {
            job: self.clone(),
            image: self.image(&pixels),
            provisional: false,
        }) {
            return false;
        }
        // Wake the UI before doing any cache maintenance.
        if let Some(cache) = cache {
            let _ = cache.db.put(self.key(cache.library), &pixels.rgba);
        }
        true
    }

    fn image(&self, pixels: &hoop_runtime::Preview) -> Option<Preview> {
        let (w, h) = self.request.target;
        Preview::from_rgba(w, h, pixels.rgba.clone())
    }
}

/// Preview targets follow the same ceil-halved mip levels as the UI.
/// Each pass can safely overwrite the preceding, larger level in place.
fn reduce(mut pixels: Vec<u8>, (mut w, mut h): (u32, u32), target: (u32, u32)) -> Vec<u8> {
    while w > target.0 || h > target.1 {
        let mut dest = 0;
        for y in (0..h).step_by(2) {
            for x in (0..w).step_by(2) {
                let left = (y * w + x) as usize * 4;
                let right = left + if x + 1 < w { 4 } else { 0 };
                let row = if y + 1 < h { w as usize * 4 } else { 0 };
                for c in 0..4 {
                    let sum = u16::from(pixels[left + c])
                        + u16::from(pixels[right + c])
                        + u16::from(pixels[left + row + c])
                        + u16::from(pixels[right + row + c]);
                    pixels[dest] = ((sum + 2) / 4) as u8;
                    dest += 1;
                }
            }
        }
        pixels.truncate(dest);
        w = w.div_ceil(2);
        h = h.div_ceil(2);
    }
    pixels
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
        s.preview_ready(
            job.request,
            hoop_runtime::Renderer::default()
                .web(
                    job.document(),
                    job.request.layout.0,
                    job.request.layout.1,
                    job.request.target,
                )
                .ok()
                .and_then(|p| job.image(&p)),
        );
    }
}

fn open_cache(library: u64) -> Option<Cache> {
    let dir = crate::startup::cache()?;
    std::fs::create_dir_all(&dir).ok()?;
    let db = PreviewCache::open(&dir.join("preview-cache.sqlite")).ok()?;
    Some(Cache { library, db })
}

struct Reply {
    job: Arc<Job>,
    image: Option<Preview>,
    provisional: bool,
}

type Work = (Arc<Job>, Option<Cached>);

enum Read {
    Lookup(Arc<Job>),
    Published(Job),
}

enum Stage {
    Lookup,
    Reading,
    Render,
    Refresh(Cached),
    Checking,
    Busy,
}

struct Task {
    job: Arc<Job>,
    stage: Stage,
}

impl Task {
    fn new(job: Job) -> Self {
        Self {
            job: Arc::new(job),
            stage: Stage::Lookup,
        }
    }
}

/// The order belongs to the current viewport, never to the order in which
/// individual tiles happened to enter it. Only work already running can linger.
#[derive(Default)]
struct Plan {
    visible: Vec<PreviewRequest>,
    tasks: BTreeMap<PreviewRequest, Task>,
    speculative: VecDeque<PreviewRequest>,
    published: VecDeque<Job>,
    launched: bool,
    closed: bool,
}

impl Plan {
    fn replace(
        &mut self,
        requests: &[PreviewRequest],
        make: impl Fn(PreviewRequest) -> Option<Job>,
    ) {
        if self.visible == requests {
            return;
        }
        let mut old = std::mem::take(&mut self.tasks);
        self.visible.clear();
        for &r in requests {
            // The UI can reject a speculative disk hit while its tab is
            // inactive. Read it again on promotion, even during revalidation.
            let task = old.remove(&r).filter(|task| {
                !matches!(
                    task.stage,
                    Stage::Reading | Stage::Refresh(_) | Stage::Checking
                ) || !self.speculative.contains(&r)
            });
            if let Some(task) = task.or_else(|| make(r).map(Task::new)) {
                self.tasks.insert(r, task);
                self.visible.push(r);
            }
        }
        self.speculative.retain(|r| {
            if let Some(task) = old.remove(r) {
                self.tasks.insert(*r, task);
                true
            } else {
                false
            }
        });
    }

    fn remove(&mut self, key: PreviewRequest) {
        self.tasks.remove(&key);
        self.visible.retain(|r| *r != key);
        self.speculative.retain(|r| *r != key);
    }

    fn current(&self, job: &Arc<Job>) -> bool {
        self.tasks
            .get(&job.request)
            .is_some_and(|t| Arc::ptr_eq(&t.job, job))
    }

    fn next_lookup(&mut self) -> Option<Arc<Job>> {
        let r = self
            .visible
            .iter()
            .chain(&self.speculative)
            .find(|r| matches!(self.tasks[r].stage, Stage::Lookup))?;
        let t = self.tasks.get_mut(r)?;
        t.stage = Stage::Reading;
        Some(t.job.clone())
    }

    fn batch(&mut self, lanes: usize) -> Option<Vec<Work>> {
        let mut batch = Vec::new();
        while batch.len() < lanes {
            let Some(work) = self.next_render() else {
                break;
            };
            let large = work.0.request.target.0 as u64 * work.0.request.target.1 as u64 > 1 << 22;
            batch.push(work);
            if large {
                break;
            }
        }
        (!batch.is_empty()).then_some(batch)
    }

    fn next_render(&mut self) -> Option<Work> {
        // Give blank frames a turn before rechecking pixels that are already visible.
        let find = |r: &&PreviewRequest| matches!(self.tasks[r].stage, Stage::Render);
        let check =
            |r: &&PreviewRequest| self.launched && matches!(self.tasks[r].stage, Stage::Refresh(_));
        // A newly visible center that is still being looked up takes
        // precedence over a previously queued miss near the edge.
        let mut next = None;
        for r in &self.visible {
            match self.tasks[r].stage {
                Stage::Reading | Stage::Lookup => return None,
                Stage::Render => {
                    next = Some(r);
                    break;
                }
                Stage::Refresh(_) | Stage::Checking | Stage::Busy => {}
            }
        }
        let r = next
            .or_else(|| self.speculative.iter().find(find))
            .or_else(|| self.visible.iter().find(check))
            .or_else(|| self.speculative.iter().find(check))?;
        let t = self.tasks.get_mut(r)?;
        let cached = match std::mem::replace(&mut t.stage, Stage::Busy) {
            Stage::Refresh(hit) => {
                t.stage = Stage::Checking;
                Some(hit)
            }
            Stage::Lookup | Stage::Reading | Stage::Checking | Stage::Render | Stage::Busy => None,
        };
        Some((t.job.clone(), cached))
    }
}

#[derive(Default)]
struct Queue {
    plan: Mutex<Plan>,
    changed: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Plan> {
        self.plan.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn take<T>(&self, next: impl Fn(&mut Plan) -> Option<T>) -> Option<T> {
        let mut plan = self.lock();
        while !plan.closed {
            if let Some(task) = next(&mut plan) {
                return Some(task);
            }
            plan = self.changed.wait(plan).unwrap_or_else(|e| e.into_inner());
        }
        None
    }
}

pub struct Worker {
    queue: Arc<Queue>,
    ready: mpsc::Receiver<Reply>,
    launched: bool,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.queue.lock().closed = true;
        self.queue.changed.notify_all();
    }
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
                let request =
                    PreviewRequest::for_camera(project, id, meta.iteration, count, camera)?;
                Some(Job {
                    request,
                    source: meta.clone(),
                })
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
        open: impl Fn() -> Option<Cache> + Clone + Send + 'static,
    ) -> Self {
        let queue = Arc::new(Queue::default());
        {
            let mut plan = queue.lock();
            for job in initial {
                plan.visible.push(job.request);
                plan.tasks.insert(job.request, Task::new(job));
            }
        }
        let (tx, ready) = mpsc::sync_channel::<Reply>(12);
        let deliver = move |reply: Reply| {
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
        // A cache hit must not wait behind a browser launch or a slow document.
        // Never hold the scheduling lock across I/O, image work or delivery.
        let reader = queue.clone();
        let open_reader = open.clone();
        let send = deliver.clone();
        thread::spawn(move || {
            let mut cache = open_reader();
            let images = cache
                .as_ref()
                .map(|_| rune::ImageCache::new(Arc::new(|| {})));
            while let Some(work) = reader.take(|plan| {
                plan.next_lookup()
                    .map(Read::Lookup)
                    .or_else(|| plan.published.pop_front().map(Read::Published))
            }) {
                let job = match work {
                    Read::Lookup(job) => job,
                    Read::Published(job) => {
                        if let Some(cache) = &mut cache
                            && let Some(p) = job.validated()
                        {
                            let _ = cache.db.put(job.key(cache.library), &p.rgba);
                        }
                        continue;
                    }
                };
                rune::marks::mark("hoop.preview.start");
                let hit = cache
                    .as_ref()
                    .zip(images.as_ref())
                    .and_then(|(c, i)| job.cached(c, i));
                if let Some(hit) = &hit
                    && !send(Reply {
                        job: job.clone(),
                        image: Some(hit.image.clone()),
                        provisional: true,
                    })
                {
                    break;
                }
                let mut plan = reader.lock();
                if plan.current(&job)
                    && let Some(task) = plan.tasks.get_mut(&job.request)
                {
                    task.stage = hit.map_or(Stage::Render, Stage::Refresh);
                    reader.changed.notify_all();
                }
            }
        });
        let lanes = thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4));
        let render = queue.clone();
        thread::spawn(move || {
            let renderer = hoop_runtime::Renderer::independent();

            let mut cache = None;
            // Avoid making the center wait for three additional cold pages.
            let mut width = 1;
            while let Some(batch) = render.take(|plan| plan.batch(width)) {
                let db = cache.get_or_insert_with(&open);
                let mut documents = Vec::with_capacity(batch.len());
                let mut pending = Vec::with_capacity(batch.len());
                for (job, hit) in batch {
                    let target = job.request.target;
                    let result = if let Some(p) = job.validated() {
                        Ok(p)
                    } else {
                        match hoop_runtime::Thumbnail::new(
                            job.document(),
                            job.request.layout.0,
                            job.request.layout.1,
                            target,
                            job.request.id.project.0,
                        ) {
                            Ok(doc) => {
                                documents.push(doc);
                                pending.push((job, hit));
                                continue;
                            }
                            Err(e) => Err(e),
                        }
                    };
                    if !job.finish(result, hit, db.as_mut(), &deliver) {
                        return;
                    }
                }
                if !documents.is_empty() {
                    width = lanes;
                    for ((job, hit), result) in
                        pending.into_iter().zip(renderer.thumbnails(documents))
                    {
                        if !job.finish(result, hit, db.as_mut(), &deliver) {
                            return;
                        }
                    }
                }
            }
        });
        Self {
            queue,
            ready,
            launched: false,
        }
    }

    /// MCP just validated these frames. Persist those pixels even if the
    /// project is in an inactive tab. Never launch Chromium for this path.
    pub fn published(&self, revisions: &[Revision]) {
        let mut plan = self.queue.lock();
        for row in revisions.iter().rev().take(128).rev() {
            if plan.published.len() == 128 {
                plan.published.pop_front();
            }
            let (_, w, h) = row.frame.bounds.geometry();
            let request = PreviewRequest {
                id: row.frame.id,
                iteration: row.meta.iteration,
                layout: (w.round() as u32, h.round() as u32),
                target: (w.round() as u32, h.round() as u32),
            };
            plan.published.push_back(Job {
                request,
                source: row.meta.clone(),
            });
        }
        self.queue.changed.notify_all();
    }

    pub fn visible(&self, entry: &Entry, requests: &[PreviewRequest]) {
        let mut plan = self.queue.lock();
        if plan.visible != requests {
            plan.replace(requests, |r| Job::new(entry, r));
            self.queue.changed.notify_all();
        }
    }

    pub fn clear(&self) {
        self.queue.lock().replace(&[], |_| None);
        self.queue.changed.notify_all();
    }

    pub fn request(&self, entry: &Entry, request: PreviewRequest) {
        let mut plan = self.queue.lock();
        if plan.tasks.contains_key(&request) {
            return;
        }
        if let Some(job) = Job::new(entry, request) {
            if plan.speculative.len() >= 8
                && let Some(old) = plan.speculative.pop_front()
            {
                plan.tasks.remove(&old);
            }
            plan.speculative.push_back(request);
            plan.tasks.insert(request, Task::new(job));
            self.queue.changed.notify_all();
        }
    }

    pub fn poll(&mut self, launched: bool) -> Option<Update> {
        if launched && !self.launched {
            self.launched = true;
            self.queue.lock().launched = true;
            self.queue.changed.notify_all();
        }
        while let Ok(Reply {
            job,
            image,
            provisional,
        }) = self.ready.try_recv()
        {
            let request = job.request;
            let mut plan = self.queue.lock();
            if !plan.current(&job) {
                continue;
            }
            if !provisional {
                plan.remove(request);
            }
            return Some(Box::new(move |s| {
                if !s.library.tabs.warm(request.id.project) {
                    return false;
                }
                if !provisional
                    && image
                        .as_ref()
                        .is_some_and(|p| s.confirm_preview(request, p))
                {
                    rune::marks::mark("hoop.preview.rendered");
                    return false;
                }
                let loaded = if provisional {
                    image.is_some_and(|p| s.preview_provisional(request, p))
                } else {
                    s.preview_ready(request, image)
                };
                if loaded {
                    rune::marks::mark("hoop.preview.installed");
                    if !provisional {
                        rune::marks::mark("hoop.preview.rendered");
                    }
                }
                !provisional || loaded
            }));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoop_core::Iteration;
    use std::time::Duration;

    fn job() -> Job {
        Job {
            request: PreviewRequest {
                id: FrameId {
                    project: hoop_core::ProjectId(1),
                    number: 0,
                },
                layout: (128, 128),
                target: (64, 64),
                iteration: Iteration(1),
            },
            source: Metadata::default(),
        }
    }

    fn make(request: PreviewRequest) -> Option<Job> {
        Some(Job { request, ..job() })
    }

    #[test]
    fn pan_replaces_pending_work_and_ignores_late_replies() -> Result<(), &'static str> {
        let [a, b, c, d] = [1, 2, 3, 4].map(|n| {
            let mut r = job().request;
            r.id.number = n;
            r
        });
        let mut plan = Plan::default();
        plan.replace(&[a, b, c], make);
        let old = plan.next_lookup().ok_or("a")?;
        assert_eq!(old.request, a);
        plan.replace(&[c, b, d], make);
        assert!(!plan.current(&old));
        let kept = plan.next_lookup().ok_or("c")?;
        assert_eq!(kept.request, c);
        plan.replace(&[d, c, b, a], make);
        assert!(plan.current(&kept));
        assert!(!plan.current(&old));
        assert_eq!(plan.next_lookup().ok_or("d")?.request, d);
        for task in plan.tasks.values_mut() {
            task.stage = Stage::Render;
        }
        plan.replace(&[b, c, d], make);
        let first = plan.batch(2).ok_or("batch")?;
        assert_eq!(
            first.iter().map(|(j, _)| j.request).collect::<Vec<_>>(),
            [b, c]
        );
        let mut zoom = d;
        zoom.target = (128, 128);
        plan.replace(&[zoom], make);
        assert!(plan.batch(4).is_none());
        let running = plan.next_lookup().ok_or("zoom")?;
        plan.replace(&[], make);
        assert!(!plan.current(&running));
        Ok(())
    }

    #[test]
    fn new_center_blocks_a_previous_edge_miss_until_lookup() -> Result<(), &'static str> {
        let mut plan = Plan::default();
        let edge = job().request;
        let mut center = edge;
        center.id.number = 1;
        plan.replace(&[edge], make);
        plan.tasks.get_mut(&edge).ok_or("edge")?.stage = Stage::Render;
        plan.replace(&[center, edge], make);
        assert!(plan.batch(4).is_none());
        assert_eq!(plan.next_lookup().ok_or("missing center")?.request, center);
        assert!(plan.batch(4).is_none());
        plan.tasks.get_mut(&center).ok_or("center")?.stage = Stage::Render;
        assert_eq!(plan.batch(1).ok_or("batch")?[0].0.request, center);
        Ok(())
    }

    #[test]
    fn promoting_a_tab_replays_a_cache_hit_during_validation() -> Result<(), &'static str> {
        let mut plan = Plan::default();
        let r = job().request;
        plan.speculative.push_back(r);
        plan.tasks.insert(r, Task::new(job()));
        let hover = plan.next_lookup().ok_or("hover")?;
        plan.tasks.get_mut(&r).ok_or("hit")?.stage = Stage::Checking;
        plan.replace(&[r], make);
        assert!(!plan.current(&hover));
        assert_eq!(plan.next_lookup().ok_or("foreground")?.request, r);
        assert!(plan.speculative.is_empty());
        Ok(())
    }

    #[test]
    fn reduced_preview_averages_samples_including_odd_edges() {
        let source = (0..9).flat_map(|i| [i * 4; 4]).collect();
        assert_eq!(
            reduce(source, (3, 3), (2, 2)),
            [[8; 4], [14; 4], [26; 4], [32; 4]].concat()
        );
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
        job.request.layout.0 = 129;
        assert_ne!(original, job.key(1));
        job.request.layout.0 = 128;
        job.request.iteration = Iteration(2);
        assert_ne!(original, job.key(1));
    }

    #[test]
    fn stale_hit_is_provisional_until_the_renderer_runs() -> Result<(), Box<dyn std::error::Error>>
    {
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
        drop(db);
        let copy = path.clone();
        let mut worker = Worker::spawn(Default::default(), vec![job], move || {
            Some(Cache {
                library: 1,
                db: PreviewCache::open(&copy).ok()?,
            })
        });
        let timeout = Duration::from_secs(30);
        let cached = worker.ready.recv_timeout(timeout)?;
        assert!(cached.provisional && cached.image.is_some());
        assert!(worker.ready.try_recv().is_err());
        worker.poll(true);
        let checked = worker.ready.recv_timeout(timeout)?;
        assert!(!checked.provisional && checked.image.is_some());

        // The worker delivers before writing. Wait for the queue to close,
        // then reopen and verify that the stale transparent pixels are gone.
        worker.queue.lock().closed = true;
        worker.queue.changed.notify_all();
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
