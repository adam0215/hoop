//! Keep the requested working set within the cache's byte and count limits.
//! Otherwise a miss can evict another visible image on every redraw.
use super::{Desktop, Route};
use crate::Previews;
use alloc::collections::{BTreeSet, VecDeque};
use core::{cell::Cell, cmp::Reverse};
use hoop_core::{FrameId, ScreenRect, library::Entry};
use hoop_design::{
    Preview,
    board::{PAD, Panel},
};

const BYTE_LIMIT: u64 = 128 << 20;

// Keep the foreground cache intact for instant restoration on pointer leave.
// Budget 32 MiB separately for two windows of four historical images.
const WINDOW: usize = 4;
const HISTORY_IMAGE_LIMIT: u64 = 4 << 20;

#[derive(Default)]
pub(super) struct History {
    pub(super) hovered: Option<(FrameId, u64)>,
    wanted: Cell<[Option<PreviewRequest>; WINDOW]>,
    images: VecDeque<(PreviewRequest, Option<Preview>)>,
}

impl History {
    fn ready(&mut self, request: PreviewRequest, preview: Option<Preview>) {
        let wanted = self.wanted.get();
        if !wanted.contains(&Some(request)) {
            return;
        }
        self.images.retain(|(r, _)| *r != request);
        if self.images.len() == WINDOW * 2
            && let Some(index) = self
                .images
                .iter()
                .position(|(r, _)| !wanted.contains(&Some(*r)))
        {
            self.images.remove(index);
        }
        // Remember failed renders as well to avoid retrying on every redraw.
        self.images.push_back((
            request,
            preview.filter(|p| p.byte_len() <= HISTORY_IMAGE_LIMIT),
        ));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewRequest {
    pub id: FrameId,
    pub iteration: u64,
    pub target: (u32, u32),
}

impl PreviewRequest {
    pub fn new(entry: &Entry, id: FrameId, count: usize) -> Option<Self> {
        let (_, width, height) = entry.project.frame(id)?.bounds.geometry();
        let size = ((width + 0.5) as u32, (height + 0.5) as u32);
        Some(Self {
            id,
            iteration: entry.meta(id)?.iteration,
            target: raster_size(
                size,
                BYTE_LIMIT / count.clamp(1, Previews::MAX_ENTRIES) as u64,
            ),
        })
    }
}

// Quantize to powers of two to reuse thumbnails as the visible set changes.
fn raster_size((mut w, mut h): (u32, u32), bytes: u64) -> (u32, u32) {
    let pixels = bytes / 4;
    while u64::from(w) * u64::from(h) > pixels {
        w = w.div_ceil(2);
        h = h.div_ceil(2);
    }
    (w, h)
}

pub(super) fn on_screen(rect: &ScreenRect, (width, height): (f32, f32)) -> bool {
    let x = rect.origin.x - f64::from(PAD);
    let y = rect.origin.y - f64::from(PAD);
    x < width.into() && y < height.into() && x + rect.width > 0. && y + rect.height > 0.
}

// In a dense overview prefer the selected frame, then on-screen frames,
// then overscan. Break ties in favor of frontmost frames without repainting
// the underlying scene in a different order.
pub(super) fn candidates(
    visible: &[(FrameId, ScreenRect)],
    selected: Option<FrameId>,
    (width, height): (f32, f32),
) -> Option<BTreeSet<FrameId>> {
    if visible.len() <= Previews::MAX_ENTRIES {
        return None;
    }
    let mut ranked = visible.to_vec();
    ranked.sort_unstable_by_key(|(id, rect)| {
        Reverse((Some(*id) == selected, on_screen(rect, (width, height)), *id))
    });
    Some(
        ranked
            .into_iter()
            .take(Previews::MAX_ENTRIES)
            .map(|(id, _)| id)
            .collect(),
    )
}

impl Desktop {
    // Called after submitting the visible canvas. Start with recent versions,
    // then follow the pointer, warming both directions for quick scrubbing.
    pub(super) fn preload_history(&self, entry: &Entry) {
        let history = &self.sidebar.history;
        let selected = entry.project.selected();
        let anchor = history
            .hovered
            .and_then(|key| {
                entry
                    .log
                    .iter()
                    .rposition(|r| (r.frame, r.iteration) == key)
            })
            .map_or(entry.log.len(), |index| index + 1);
        let (older, newer) = entry.log.split_at(anchor);
        let request = |row: &hoop_core::library::Log| {
            if selected.is_some_and(|id| id != row.frame)
                || entry.meta(row.frame)?.iteration == row.iteration
            {
                return None;
            }
            let (_, w, h) = row.snapshot.as_ref()?.bounds.geometry();
            Some(PreviewRequest {
                id: row.frame,
                iteration: row.iteration,
                target: raster_size(((w + 0.5) as u32, (h + 0.5) as u32), HISTORY_IMAGE_LIMIT),
            })
        };
        let mut older = older.iter().rev().filter_map(request);
        let mut newer = newer.iter().filter_map(request);
        let wanted = core::array::from_fn(|i| {
            if i == 2 {
                newer.next().or_else(|| older.next())
            } else {
                older.next().or_else(|| newer.next())
            }
        });
        history.wanted.set(wanted);
        for request in wanted.into_iter().flatten() {
            if !history.images.iter().any(|(r, _)| *r == request) {
                self.host.request(entry, request);
            }
        }
    }

    pub fn preview_ready(&mut self, request: PreviewRequest, preview: Option<Preview>) {
        let id = request.id;
        let Some(meta) = self.library.entry(id.project).and_then(|e| e.meta(id)) else {
            return;
        };
        if meta.iteration == request.iteration {
            // Speculative loads must never evict a foreground image. Leave
            // this as a miss so selection can retry at foreground priority.
            if let Some(image) = &preview
                && self
                    .library
                    .tabs
                    .active()
                    .project
                    .is_some_and(|active| active != id.project)
                && (self.previews.bytes + image.byte_len() > BYTE_LIMIT
                    || self.previews.entries.len() >= Previews::MAX_ENTRIES)
            {
                return;
            }
            let loaded = preview.is_some_and(|p| self.previews.insert(id, p, BYTE_LIMIT));
            self.versions.insert(id, (request, loaded));
        } else if self.route == Route::Canvas(id.project) && self.panel() == Some(Panel::History) {
            self.sidebar.history.ready(request, preview);
        }
    }

    pub(super) fn preview(&self, entry: &Entry, id: FrameId, count: usize) -> Option<&Preview> {
        // Continue loading the current version even while displaying history.
        let current = self.current_preview(entry, id, count);
        self.history_preview(entry, id).or(current)
    }

    pub(super) fn history_preview(&self, entry: &Entry, id: FrameId) -> Option<&Preview> {
        let history = &self.sidebar.history;
        let (frame, iteration) = history.hovered?;
        if frame != id
            || self.route != Route::Canvas(id.project)
            || self.panel() != Some(Panel::History)
            || entry
                .project
                .selected()
                .is_some_and(|selected| selected != id)
        {
            return None;
        }
        history
            .images
            .iter()
            .find(|(r, _)| r.id == id && r.iteration == iteration)?
            .1
            .as_ref()
    }

    fn current_preview(&self, entry: &Entry, id: FrameId, count: usize) -> Option<&Preview> {
        let request = PreviewRequest::new(entry, id, count)?;
        let mut fallback = None;
        if let Some(&(previous, loaded)) = self.versions.get(&id)
            && previous.iteration == request.iteration
        {
            if loaded {
                fallback = self.previews.get(id);
            }
            if previous == request && (!loaded || fallback.is_some()) {
                return fallback;
            }
        }
        self.host.request(entry, request);
        // Keep showing the same design while a different resolution loads.
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoop_core::{ProjectId, ScreenPoint};

    #[test]
    fn dense_overview_prioritizes_selected_and_on_screen_frames() -> Result<(), &'static str> {
        let id = |number| FrameId {
            project: ProjectId(1),
            number,
        };
        let mut visible = alloc::vec![];
        for number in 0..(Previews::MAX_ENTRIES as u64 + 2) {
            let origin = ScreenPoint {
                x: if number == 1 { PAD.into() } else { 0. },
                y: PAD.into(),
            };
            visible.push((
                id(number),
                ScreenRect {
                    origin,
                    width: 40.,
                    height: 40.,
                },
            ));
        }
        let chosen = candidates(&visible, Some(id(0)), (800., 600.)).ok_or("expected overflow")?;
        assert_eq!(chosen.len(), Previews::MAX_ENTRIES);
        assert!(chosen.contains(&id(0)) && chosen.contains(&id(1)));
        assert!(!chosen.contains(&id(2)));
        Ok(())
    }
}
