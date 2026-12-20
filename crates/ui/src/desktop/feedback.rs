//! Draft geometry is frozen in frame-local units; camera changes only affect projection.
use super::{Desktop, Route, gestures::Gestures};
use alloc::format;
use hoop_core::{
    Bounds, Camera, CanvasPoint, FrameId, ScreenPoint, ScreenRect,
    library::{Entry, LOCAL_USER},
};
use hoop_design::{
    Surface,
    board::PAD,
    chrome::{Chrome, Page, TextEdit},
    feedback::{Compose, Expanded, Pin},
};

#[derive(Clone, Copy)]
struct Anchor {
    frame: FrameId,
    point: CanvasPoint,
    area: Option<(f64, f64)>,
}

impl Anchor {
    fn project(self, entry: &Entry, camera: Camera, gestures: &Gestures) -> Option<ScreenRect> {
        let (origin, _, _) = gestures.bounds(entry, self.frame)?.geometry();
        let (w, h) = self.area.unwrap_or_default();
        Some(ScreenRect {
            origin: camera.to_screen(CanvasPoint {
                x: origin.x + self.point.x,
                y: origin.y + self.point.y,
            }),
            width: w * camera.scale(),
            height: h * camera.scale(),
        })
    }
}

/// A click tolerates a little motion, independent of the current magnification.
/// Reverse drags are normalized before saving, including at a clipped edge.
fn location(
    bounds: Bounds,
    camera: Camera,
    start: ScreenPoint,
    end: ScreenPoint,
) -> (CanvasPoint, Option<(f64, f64)>) {
    let (origin, w, h) = bounds.geometry();
    let local = |p| {
        let c = camera.to_canvas(p);
        CanvasPoint {
            x: (c.x - origin.x).clamp(0., w),
            y: (c.y - origin.y).clamp(0., h),
        }
    };
    let a = local(start);
    let b = local(end);
    let dx = (a.x - b.x).abs();
    let dy = (a.y - b.y).abs();
    if dx.min(dy) * camera.scale() < 2. || dx.max(dy) * camera.scale() < 4. {
        return (a, None);
    }
    (
        CanvasPoint {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
        },
        Some((dx, dy)),
    )
}

/// Retain the original geometry so successive agent resizes cannot accumulate
/// rounding errors while the user is still editing their comment.
struct Draft {
    iteration: u64,
    anchor: Anchor,
    bounds: Bounds,
}

impl Draft {
    fn current(&self, entry: &Entry) -> Option<Anchor> {
        let mut a = self.anchor;
        let (_, w, h) = entry.project.frame(a.frame)?.bounds.geometry();
        let (_, old_w, old_h) = self.bounds.geometry();
        let (sx, sy) = (w / old_w, h / old_h);
        a.point.x = (a.point.x * sx).min(w);
        a.point.y = (a.point.y * sy).min(h);
        a.area = a
            .area
            .map(|(dx, dy)| ((dx * sx).min(w - a.point.x), (dy * sy).min(h - a.point.y)));
        Some(a)
    }
}

pub(super) struct Feedback {
    pub(super) hidden: bool,
    draft: Option<Draft>,
    editing: bool,
    pub(super) hovered: Option<u64>,
    text: TextEdit,
}

impl Default for Feedback {
    fn default() -> Self {
        Self {
            hidden: false,
            draft: None,
            editing: false,
            hovered: None,
            text: TextEdit::new(""),
        }
    }
}

impl Desktop {
    pub(super) fn pins<'a>(
        &self,
        mut surface: Surface<'a>,
        chrome: Chrome,
        entry: &Entry,
        size: (f32, f32),
    ) -> Surface<'a> {
        if self.feedback.hidden {
            return surface;
        }
        let padded = self.base.pan(PAD.into(), PAD.into());
        let camera = self.library.camera(entry);
        let mut active = None;
        for c in entry
            .comments
            .iter()
            .filter(|c| !c.solved && Some(c.frame) != self.playing())
        {
            let anchor = Anchor {
                frame: c.frame,
                point: c.point,
                area: c.area,
            };
            let Some(stage) = anchor.project(entry, padded, &self.gestures) else {
                continue;
            };
            let x = stage.origin.x as f32;
            let y = stage.origin.y as f32;
            if x < -16. || x > size.0 + 2. * PAD + 16. || y < -16. || y > size.1 + 2. * PAD + 16. {
                continue;
            }
            let author = c.author.and_then(|id| {
                self.library
                    .users
                    .get(&id)
                    .map(|u| (id, u.name.as_str(), u.initials.as_str()))
            });
            let mut pin = Pin {
                id: c.id,
                author,
                text: &c.text,
                stage,
                expanded: None,
            };
            if self.feedback.hovered == Some(c.id)
                && let Some(screen) = anchor.project(entry, camera, &self.gestures)
            {
                let when = format!(
                    "{} · {}",
                    self.host.date(c.created),
                    self.host.time(c.created),
                );
                pin.expanded = Some(Expanded {
                    when,
                    screen,
                    size,
                    scale: (camera.scale() / self.base.scale()) as f32,
                });
                active = Some(pin);
            } else {
                surface = chrome.pin::<Self>(surface, pin);
            }
        }
        if let Some(pin) = active {
            surface = chrome.pin::<Self>(surface, pin);
        }
        surface
    }

    pub(super) fn drafting(&self) -> bool {
        self.feedback.draft.is_some()
    }

    pub(super) fn composing(&self) -> bool {
        self.feedback.editing
    }

    pub(super) fn cancel_draft(&mut self) {
        if let Some(draft) = self.feedback.draft.take()
            && let Some(entry) = self.library.entry_mut(draft.anchor.frame.project)
        {
            entry.activity.draft_frame = None;
        }
        self.feedback.editing = false;
        self.feedback.text = TextEdit::new("");
    }

    pub(super) fn annotate(
        &mut self,
        frame: FrameId,
        start: ScreenPoint,
        current: ScreenPoint,
        released: bool,
    ) {
        let Some(entry) = self.library.entry(frame.project) else {
            return;
        };
        let Some(f) = entry.project.frame(frame) else {
            return;
        };
        let (point, area) = location(f.bounds, self.library.camera(entry), start, current);
        let iteration = self.feedback.draft.as_ref().map_or_else(
            || entry.meta(frame).map_or(0, |m| m.iteration),
            |d| d.iteration,
        );
        self.feedback.draft = Some(Draft {
            iteration,
            anchor: Anchor { frame, point, area },
            bounds: f.bounds,
        });
        if let Some(entry) = self.library.entry_mut(frame.project) {
            entry.activity.draft_frame = Some(frame);
        }
        self.feedback.editing = released;
    }

    pub(super) fn composer(
        &self,
        page: Page,
        chrome: Chrome,
        entry: &Entry,
        size: (f32, f32),
    ) -> Page {
        let Some(rect) = self
            .feedback
            .draft
            .as_ref()
            .and_then(|d| d.current(entry))
            .and_then(|a| a.project(entry, self.library.camera(entry), &self.gestures))
        else {
            return page;
        };
        chrome.compose::<Self>(
            page,
            rect,
            size,
            self.composing().then_some(&self.feedback.text),
            LOCAL_USER,
        )
    }
}

impl Compose for Desktop {
    fn hover_pin(&mut self, id: u64, inside: bool) {
        if inside {
            self.reset_motion();
            self.feedback.hovered = Some(id);
        } else if self.feedback.hovered == Some(id) {
            self.feedback.hovered = None;
        }
    }
    fn draft(&mut self) -> &mut TextEdit {
        &mut self.feedback.text
    }
    fn cancel(&mut self) {
        self.background();
    }
    fn submit(&mut self) {
        let Route::Canvas(project) = self.route else {
            return;
        };
        let Some(a) = self
            .feedback
            .draft
            .as_ref()
            .and_then(|d| d.current(self.library.entry(project)?))
        else {
            return;
        };
        if !self.composing() {
            return;
        }
        if let Some(draft) = &self.feedback.draft
            && let Some(change) = self.library.comment_at(
                a.frame,
                draft.iteration,
                a.point,
                a.area,
                self.feedback.text.text.trim(),
                self.host.now(),
            )
        {
            self.host.save(change);
            self.cancel_draft();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_is_frame_local_even_when_zoomed_or_reversed() -> Result<(), hoop_core::InvalidGeometry>
    {
        let c = Camera::new(CanvasPoint { x: -40., y: 70. }, 2.)?;
        let f = Bounds::new(CanvasPoint { x: 20., y: 100. }, 100., 60.)?;
        let down = ScreenPoint { x: 200., y: 100. };
        assert_eq!(
            location(f, c, down, ScreenPoint { x: 202., y: 99. }),
            (CanvasPoint { x: 40., y: 20. }, None)
        );
        assert_eq!(
            location(f, c, down, ScreenPoint { x: 0., y: 300. }),
            (CanvasPoint { x: 0., y: 20. }, Some((40., 40.)))
        );
        Ok(())
    }
}
