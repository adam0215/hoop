//! Keep the requested working set within the cache's byte and count limits.
//! Otherwise a miss can evict another visible image on every redraw.
use super::Desktop;
use crate::Previews;
use alloc::collections::BTreeSet;
use core::cmp::Reverse;
use hoop_core::{Camera, FrameId, Project, ScreenRect, library::Entry};
use hoop_design::{Preview, board::PAD};

const BYTE_LIMIT: u64 = 128 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewRequest {
    pub id: FrameId,
    pub iteration: u64,
    pub target: (u32, u32),
}

impl PreviewRequest {
    pub fn new(entry: &Entry, id: FrameId, count: usize) -> Option<Self> {
        Self::for_frame(&entry.project, id, entry.meta(id)?.iteration, count)
    }

    pub fn for_frame(project: &Project, id: FrameId, iteration: u64, count: usize) -> Option<Self> {
        let (_, width, height) = project.frame(id)?.bounds.geometry();
        let size = ((width + 0.5) as u32, (height + 0.5) as u32);
        Some(Self {
            id,
            iteration,
            target: raster_size(size, count),
        })
    }
}

/// Rank by visible area, preferring the frontmost frame on ties. The raster
/// budget includes overscan to match the first real view, but only frames
/// touching the screen get speculative work. No allocation for large scenes.
pub fn visible_previews(
    project: &Project,
    camera: Camera,
    (w, h): (f32, f32),
) -> impl Iterator<Item = (FrameId, usize)> {
    let mut best = [None; 4];
    let mut count = 0;
    let padded = camera.pan(PAD.into(), PAD.into());
    if let Ok(viewport) = padded.viewport((w + 2. * PAD).into(), (h + 2. * PAD).into()) {
        for (id, rect) in project.scene().visible(viewport) {
            count += 1;
            let area = visible_area(&rect, (w, h));
            if area > 0. {
                let mut next = Some((area, id));
                for slot in &mut best {
                    if next > *slot {
                        core::mem::swap(slot, &mut next);
                    }
                }
            }
        }
    }
    best.into_iter().flatten().map(move |(_, id)| (id, count))
}

// Quantize to powers of two to reuse thumbnails as the visible set changes.
fn raster_size((mut w, mut h): (u32, u32), count: usize) -> (u32, u32) {
    let pixels = BYTE_LIMIT / 4 / count.clamp(1, Previews::MAX_ENTRIES) as u64;
    while u64::from(w) * u64::from(h) > pixels {
        w = w.div_ceil(2);
        h = h.div_ceil(2);
    }
    (w, h)
}

fn visible_area(rect: &ScreenRect, (width, height): (f32, f32)) -> f64 {
    let x = rect.origin.x - f64::from(PAD);
    let y = rect.origin.y - f64::from(PAD);
    let w = (x + rect.width).min(width.into()) - x.max(0.);
    let h = (y + rect.height).min(height.into()) - y.max(0.);
    w.max(0.) * h.max(0.)
}

// Prefer selection, then visible area as in visible_previews. Positive f64
// bit patterns preserve their order. Favor frontmost ties without repainting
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
        Reverse((
            Some(*id) == selected,
            visible_area(rect, (width, height)).to_bits(),
            *id,
        ))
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
    pub fn preview_ready(&mut self, request: PreviewRequest, preview: Option<Preview>) -> bool {
        let id = request.id;
        if self
            .library
            .entry(id.project)
            .and_then(|e| e.meta(id))
            .is_some_and(|m| m.iteration == request.iteration)
        {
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
            self.versions.insert(id, (request, loaded));
            return loaded;
        }
        false
    }

    pub(super) fn preview(&self, entry: &Entry, id: FrameId, count: usize) -> Option<&Preview> {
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

        for (_, rect) in &mut visible {
            rect.origin.x = PAD.into();
        }
        visible[1].1.width = 400.;
        let chosen = candidates(&visible, Some(id(0)), (800., 600.)).ok_or("expected overflow")?;
        assert!(chosen.contains(&id(0)) && chosen.contains(&id(1)));
        assert!(!chosen.contains(&id(2)));
        Ok(())
    }
}
