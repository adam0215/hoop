//! Prioritize visible frames for startup and live navigation.
use super::{Desktop, PreviewRequest, Previews};
use alloc::vec::Vec;
use core::cmp::Reverse;
use hoop_core::{Camera, FrameId, Project, ScreenRect, library::Entry};
use hoop_design::board::PAD;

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
pub(in crate::desktop) struct Demand {
    pub(in crate::desktop) visible: Vec<(FrameId, ScreenRect)>,
    ranked: Vec<Priority>,
    requests: Vec<PreviewRequest>,
}

impl Demand {
    // When the entire retained surface is cached, a pan needs only Rune's
    // transform. A zoom can still change the required preview dimensions.
    pub(in crate::desktop) fn needs_reorder(&self) -> bool {
        !self.requests.is_empty() || self.visible.len() > Previews::MAX_ENTRIES
    }

    pub(in crate::desktop) fn submit(
        &mut self,
        desktop: &Desktop,
        entry: &Entry,
        size: (f32, f32),
    ) {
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

#[cfg(test)]
mod tests;
