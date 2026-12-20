//! Resolve a revision to a render request and deliver its pixels to the desktop.
use super::{
    Reply,
    cache::{Cache, Cached},
};
use hoop_core::library::{Entry, Metadata};
use hoop_design::Preview;
use hoop_ui::desktop::{Desktop, PreviewRequest};
use std::sync::Arc;

pub(super) struct Job {
    pub(super) request: PreviewRequest,
    pub(super) source: Metadata,
}

impl Job {
    pub(super) fn new(entry: &Entry, request: PreviewRequest) -> Option<Self> {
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

    pub(super) fn document(&self) -> serde_json::Value {
        hoop_runtime::document(
            self.request.id.number,
            &self.source.content,
            &self.source.dependencies,
        )
    }

    pub(super) fn validated(&self) -> Option<Arc<hoop_runtime::Preview>> {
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

    pub(super) fn finish(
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

    pub(super) fn image(&self, pixels: &hoop_runtime::Preview) -> Option<Preview> {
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
