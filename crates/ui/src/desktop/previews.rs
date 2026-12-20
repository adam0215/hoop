//! Keep the requested working set within the cache's byte and count limits.
//! Otherwise a miss can evict another visible image on every redraw.
use super::{Desktop, Route};
use crate::Previews;
use alloc::{collections::VecDeque, vec::Vec};
use core::{cell::Cell, cmp::Reverse};
use hoop_core::{Bounds, Camera, FrameId, Iteration, Project, ScreenRect, library::Entry};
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
    pub(super) hovered: Option<(FrameId, Iteration)>,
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Provisional,
    Ready,
    Fallback,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PreviewRequest {
    pub id: FrameId,
    pub iteration: Iteration,
    /// CSS viewport. Breakpoints can change it without changing iteration
    /// or the dimensions of a rounded thumbnail.
    pub layout: (u32, u32),
    pub target: (u32, u32),
}

fn dimensions(bounds: Bounds) -> (u32, u32) {
    let (_, w, h) = bounds.geometry();
    ((w + 0.5) as u32, (h + 0.5) as u32)
}

impl PreviewRequest {
    fn fits(self, entry: &Entry) -> bool {
        entry
            .project
            .frame(self.id)
            .is_some_and(|f| dimensions(f.bounds) == self.layout)
    }

    fn covers(self, other: Self) -> bool {
        self.iteration == other.iteration
            && self.layout == other.layout
            && self.target.0 >= other.target.0
            && self.target.1 >= other.target.1
    }

    pub fn new(entry: &Entry, id: FrameId, count: usize) -> Option<Self> {
        Self::for_camera(
            &entry.project,
            id,
            entry.meta(id)?.iteration,
            count,
            entry.camera,
        )
    }

    pub fn for_frame(
        project: &Project,
        id: FrameId,
        iteration: Iteration,
        count: usize,
    ) -> Option<Self> {
        Self::for_camera(project, id, iteration, count, Camera::default())
    }

    pub fn for_camera(
        project: &Project,
        id: FrameId,
        iteration: Iteration,
        count: usize,
        camera: Camera,
    ) -> Option<Self> {
        let layout = dimensions(project.frame(id)?.bounds);
        let mut size = layout;
        // Keep roughly two samples per screen point, in whole mip levels
        // so small zoom changes can reuse the same preview.
        let mut scale = camera.scale();
        while scale <= 1. / 3. && size != (1, 1) {
            size = (size.0.div_ceil(2), size.1.div_ceil(2));
            scale *= 2.;
        }
        Some(Self {
            id,
            iteration,
            layout,
            target: raster_size(size, byte_budget(count)),
        })
    }
}

/// Warm in the same order used for interactive navigation. The raster
/// budget includes overscan to match the first real view, but only frames
/// touching the screen get speculative work. No allocation for large scenes.
pub fn visible_previews(
    project: &Project,
    camera: Camera,
    (w, h): (f32, f32),
) -> impl Iterator<Item = (FrameId, usize)> {
    let focus = Focus::new(camera, camera, (w, h));
    let mut best = [None; 4];
    let mut count = 0;
    let padded = camera.pan(PAD.into(), PAD.into());
    if let Ok(viewport) = padded.viewport((w + 2. * PAD).into(), (h + 2. * PAD).into()) {
        for (id, rect) in project.scene().visible(viewport) {
            count += 1;
            let priority = focus.priority(id, rect, project.selected());
            if priority.on_screen {
                let mut next = Some(priority);
                for slot in &mut best {
                    if next > *slot {
                        core::mem::swap(slot, &mut next);
                    }
                }
            }
        }
    }
    best.into_iter().flatten().map(move |p| (p.id, count))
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

fn byte_budget(count: usize) -> u64 {
    BYTE_LIMIT / count.clamp(1, Previews::MAX_ENTRIES) as u64
}

// The visible list stays in draw order and in padded base-camera coordinates.
// Express the actual window in those same coordinates during live transforms.
struct Focus {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Priority {
    on_screen: bool,
    selected: bool,
    distance: Reverse<u64>,
    coverage: u64,
    id: FrameId,
}

impl Focus {
    fn new(base: Camera, camera: Camera, (w, h): (f32, f32)) -> Self {
        let origin = base.to_screen(camera.origin());
        let scale = base.scale() / camera.scale();
        Self {
            x: origin.x + f64::from(PAD),
            y: origin.y + f64::from(PAD),
            w: f64::from(w) * scale,
            h: f64::from(h) * scale,
        }
    }

    fn priority(&self, id: FrameId, rect: ScreenRect, selected: Option<FrameId>) -> Priority {
        let x = rect.origin.x - self.x;
        let y = rect.origin.y - self.y;
        let w = (x + rect.width).min(self.w) - x.max(0.);
        let h = (y + rect.height).min(self.h) - y.max(0.);
        // Distance to the nearest point of the artwork, so a large frame
        // covering the center still wins even when its midpoint is offscreen.
        let dx = (self.w * 0.5 - x).clamp(0., rect.width) + x - self.w * 0.5;
        let dy = (self.h * 0.5 - y).clamp(0., rect.height) + y - self.h * 0.5;
        // Non-negative IEEE floats retain their order as unsigned integers.
        Priority {
            on_screen: w > 0. && h > 0.,
            selected: selected == Some(id),
            distance: Reverse((dx * dx + dy * dy).to_bits()),
            coverage: (w.max(0.) * h.max(0.)).to_bits(),
            id,
        }
    }
}

#[derive(Default)]
pub(super) struct Demand {
    pub(super) visible: Vec<(FrameId, ScreenRect)>,
    ranked: Vec<Priority>,
    requests: Vec<PreviewRequest>,
}

impl Demand {
    // When the entire retained surface is cached, a pan needs only Rune's
    // transform. A zoom can still change the required preview dimensions.
    pub(super) fn needs_reorder(&self) -> bool {
        !self.requests.is_empty() || self.visible.len() > Previews::MAX_ENTRIES
    }

    pub(super) fn submit(&mut self, desktop: &Desktop, entry: &Entry, size: (f32, f32)) {
        let camera = desktop.library.camera(entry);
        let focus = Focus::new(desktop.base, camera, desktop.available(size));
        let selected = entry.project.selected();
        let count = self.visible.len();
        self.ranked.clear();
        self.requests.clear();
        // Bound the working set before excluding cache hits. Otherwise
        // each hit would admit a new eviction candidate on dense canvases.
        self.ranked.extend(
            self.visible
                .iter()
                .map(|&(id, rect)| focus.priority(id, rect, selected)),
        );
        self.rank();
        self.requests.extend(
            self.ranked
                .iter()
                .filter_map(|p| desktop.missing_preview(entry, p.id, count, camera)),
        );
        desktop.host.request_visible(entry, &self.requests);
    }

    fn rank(&mut self) {
        if self.ranked.len() > Previews::MAX_ENTRIES {
            self.ranked
                .select_nth_unstable_by_key(Previews::MAX_ENTRIES, |&p| Reverse(p));
            self.ranked.truncate(Previews::MAX_ENTRIES);
        }
        self.ranked.sort_unstable_by_key(|&p| Reverse(p));
    }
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
            let layout = dimensions(row.snapshot.as_ref()?.bounds);
            Some(PreviewRequest {
                id: row.frame,
                iteration: row.iteration,
                layout,
                target: raster_size(layout, HISTORY_IMAGE_LIMIT),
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

    /// Display a disk hit while its dependencies are being validated.
    /// Keep it in the foreground demand until validation completes.
    pub fn preview_provisional(&mut self, request: PreviewRequest, preview: Preview) -> bool {
        let id = request.id;
        let Some(entry) = self.library.entry(id.project) else {
            return false;
        };
        let Some(meta) = entry.meta(id) else {
            return false;
        };
        if self.library.tabs.active().project != Some(id.project)
            || !request.fits(entry)
            || request.iteration != meta.iteration
        {
            return false;
        }
        if let Some((previous, Status::Ready)) = self.versions.get(&id)
            && previous.covers(request)
            && self.previews.get(id).is_some()
        {
            return false;
        }
        if !self.previews.insert(id, preview, BYTE_LIMIT) {
            return false;
        }
        self.versions.insert(id, (request, Status::Provisional));
        true
    }

    /// Confirm the exact texture installed by the cache reader. An evicted
    /// or rejected hit must still take the normal delivery path.
    pub fn confirm_preview(&mut self, request: PreviewRequest, image: &Preview) -> bool {
        let Some((previous, status)) = self.versions.get_mut(&request.id) else {
            return false;
        };
        if *previous != request
            || *status != Status::Provisional
            || !self
                .previews
                .get(request.id)
                .is_some_and(|p| p.same_image(image))
        {
            return false;
        }
        *status = Status::Ready;
        true
    }

    pub fn preview_ready(&mut self, request: PreviewRequest, preview: Option<Preview>) -> bool {
        let id = request.id;
        let Some(entry) = self.library.entry(id.project) else {
            return false;
        };
        let Some(meta) = entry.meta(id) else {
            return false;
        };
        if meta.iteration == request.iteration {
            if !request.fits(entry) {
                return false;
            }
            // Keep a displayed disk hit if validation failed. A fallback is
            // neither a successful render nor a reason to retry every frame.
            if preview.is_none()
                && let Some((previous, status)) = self.versions.get_mut(&id)
                && *previous == request
                && *status == Status::Provisional
                && self.previews.get(id).is_some()
            {
                *status = Status::Fallback;
                return false;
            }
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
                return false;
            }
            let loaded = preview.is_some_and(|p| self.previews.insert(id, p, BYTE_LIMIT));
            let status = if loaded {
                Status::Ready
            } else {
                Status::Failed
            };
            self.versions.insert(id, (request, status));
            return loaded;
        } else if self.route == Route::Canvas(id.project) && self.panel() == Some(Panel::History) {
            self.sidebar.history.ready(request, preview);
        }
        false
    }

    pub(super) fn preview(&self, entry: &Entry, id: FrameId) -> Option<&Preview> {
        // Keep the last paint during an upgrade, even if its resolution differs.
        self.history_preview(entry, id).or_else(|| {
            let (request, status) = self.versions.get(&id)?;
            if *status == Status::Failed || !request.fits(entry) {
                return None;
            }
            self.previews.get(id)
        })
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

    pub(super) fn missing_preview(
        &self,
        entry: &Entry,
        id: FrameId,
        count: usize,
        camera: Camera,
    ) -> Option<PreviewRequest> {
        if self.playing() == Some(id) && self.playback.image.is_some() {
            return None;
        }
        let request = PreviewRequest::for_camera(
            &entry.project,
            id,
            entry.meta(id)?.iteration,
            count,
            camera,
        )?;
        if let Some(&(previous, status)) = self.versions.get(&id) {
            if previous == request
                && (status == Status::Failed
                    || (status == Status::Fallback && self.previews.get(id).is_some()))
            {
                return None;
            }
            if status == Status::Ready
                && previous.covers(request)
                && self
                    .previews
                    .get(id)
                    .is_some_and(|p| p.byte_len() <= byte_budget(count))
            {
                return None;
            }
        }
        Some(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoop_core::{ProjectId, ScreenPoint};

    #[test]
    fn overview_warms_the_middle_of_a_512_frame_grid_first() -> Result<(), &'static str> {
        use hoop_core::{Bounds, CanvasPoint, Command};
        let mut project = Project::new(ProjectId(1));
        for n in 0..512 {
            let origin = CanvasPoint {
                x: f64::from(n % 32) * 100.,
                y: f64::from(n / 32) * 100.,
            };
            let bounds = Bounds::new(origin, 80., 80.).map_err(|_| "bounds")?;
            project
                .execute(Command::Create { bounds, name: None })
                .map_err(|_| "frame")?;
        }
        let camera = Camera::new(CanvasPoint { x: 0., y: 0. }, 0.25).map_err(|_| "camera")?;
        let (first, count) = visible_previews(&project, camera, (820., 420.))
            .next()
            .ok_or("preview")?;
        assert_eq!(count, 512);
        assert_eq!(first.number, 8 * 32 + 16);
        Ok(())
    }

    #[test]
    fn restore_prioritizes_coverage_at_saved_pan_and_zoom() -> Result<(), &'static str> {
        use hoop_core::{Bounds, CanvasPoint, Command};
        let mut project = Project::new(ProjectId(1));
        let camera = Camera::new(CanvasPoint { x: 1000., y: 100. }, 2.).map_err(|_| "camera")?;
        for x in [0., 960., 1030., 1090., 1110.] {
            let bounds = Bounds::new(CanvasPoint { x, y: 100. }, 50., 50.).map_err(|_| "bounds")?;
            project
                .execute(Command::Create { bounds, name: None })
                .map_err(|_| "frame")?;
        }
        // Only ten units of frames 1 and 3 are visible. Frame 4 counts
        // towards the pixel budget but lies entirely in the overscan.
        let visible: alloc::vec::Vec<_> = visible_previews(&project, camera, (200., 100.))
            .map(|(id, n)| (id.number, n))
            .collect();
        assert_eq!(visible, [(2, 4), (3, 4), (1, 4)]);
        assert_eq!(visible_previews(&project, camera, (0., 0.)).count(), 0);
        Ok(())
    }

    #[test]
    fn dense_overview_prioritizes_selected_and_on_screen_frames() {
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
        let choose = |visible: &[(FrameId, ScreenRect)]| {
            let focus = Focus::new(Camera::default(), Camera::default(), (800., 600.));
            let mut demand = Demand::default();
            demand.ranked.extend(
                visible
                    .iter()
                    .map(|&(i, r)| focus.priority(i, r, Some(id(0)))),
            );
            demand.rank();
            demand.ranked.into_iter().map(|p| p.id).collect::<Vec<_>>()
        };
        let chosen = choose(&visible);
        assert_eq!(chosen.len(), Previews::MAX_ENTRIES);
        assert_eq!(&chosen[..2], &[id(1), id(0)]);
        assert!(!chosen.contains(&id(2)));

        for (_, rect) in &mut visible {
            rect.origin.x = PAD.into();
        }
        visible[1].1.width = 400.;
        let chosen = choose(&visible);
        assert!(chosen.contains(&id(0)) && chosen.contains(&id(1)));
        assert!(!chosen.contains(&id(2)));
    }
}
