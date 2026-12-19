mod placement;

use super::{Desktop, Route};
use alloc::format;
use hoop_core::{Camera, Command, FrameId, ScreenPoint, library::Entry};
use hoop_design::{
    Surface,
    board::{Gesture, Navigation, PAD},
    chrome::Chrome,
    gestures::{Details, Drag, Interaction, Phase},
};
use placement::{Flight, Placement};

#[derive(Default)]
pub(super) struct Gestures {
    pub space: bool,
    hand: bool,
    placement: Option<Placement>,
    info: Option<FrameId>,
    flight: Option<Flight>,
}

impl Gestures {
    pub fn interrupt(&mut self) {
        self.flight = None;
    }
}

impl Desktop {
    pub fn space(&mut self, held: bool) {
        self.gestures.space = held;
    }

    pub fn focus_frame(&mut self, id: FrameId, available: (f32, f32)) {
        if self.route == Route::Canvas(id.project)
            && let Some(entry) = self.library.entry_mut(id.project)
            && let Some(frame) = entry.project.frame(id)
        {
            self.gestures.flight = Some(Flight::new(entry.camera, frame.bounds, available));
            self.gestures.info = None;
            let _ = entry.project.execute(Command::Select(id));
        }
    }

    pub fn tick_gestures(&mut self, now: f64) -> bool {
        let (Route::Canvas(id), Some(flight)) = (self.route, self.gestures.flight.as_mut()) else {
            return false;
        };
        let (camera, done) = flight.at(now);
        // Keep the live transform relative to the geometry last culled.
        self.base = camera;
        self.motion.reset();
        if let Some(change) = self.library.move_camera(id, camera)
            && done
        {
            self.host.save(change);
            self.gestures.interrupt();
        }
        true
    }

    pub(super) fn decorate<'a>(
        &self,
        surface: Surface<'a>,
        entry: &Entry,
        c: Chrome,
        padded: Camera,
        size: (f32, f32),
    ) -> Surface<'a> {
        if let Some(placement) = &self.gestures.placement {
            return surface.guides(c, placement.guides(padded), size);
        }
        if let Some(id) = self.gestures.info
            && let Some(frame) = entry.project.frame(id)
            && let Ok(v) = padded.viewport((size.0 + 2. * PAD).into(), (size.1 + 2. * PAD).into())
            && let Some(r) = v.project(frame.bounds)
        {
            let (_, w, h) = frame.bounds.geometry();
            let stamp = |t| {
                if t == 0 {
                    "—".into()
                } else {
                    format!("{}  {}", self.host.date(t), self.host.time(t))
                }
            };
            let m = entry.meta(id);
            let data = Details {
                name: entry.project.frame_name(id).unwrap_or_default(),
                resolution: format!("{w} × {h}"),
                iteration: m.map_or(0, |m| m.iteration),
                created: stamp(m.map_or(0, |m| m.created)),
                updated: stamp(m.map_or(0, |m| m.updated)),
            };
            return surface.details::<Self>(id, c, r, size, data);
        }
        surface
    }

    fn reposition(&mut self, id: FrameId, d: &Drag) {
        let Some(entry) = self.library.entry_mut(id.project) else {
            return;
        };
        if matches!(d.phase, Phase::Down) {
            self.gestures.placement = entry
                .project
                .frame(id)
                .map(|f| Placement::new(id, f.bounds));
            return;
        }
        let Some(placement) = self.gestures.placement.as_mut().filter(|p| p.id == id) else {
            return;
        };
        let (dx, dy) = (f64::from(d.dx), f64::from(d.dy));
        // Clicks must never nudge a frame into alignment.
        let moved = !d.cancelled() && dx * dx + dy * dy >= 4.;
        let origin = if moved {
            placement.drag(entry.project.scene().0, entry.camera.scale(), dx, dy)
        } else {
            placement.start.geometry().0
        };
        let change = self.library.move_frame(id, origin);
        if matches!(d.phase, Phase::Up) {
            if moved && let Some(change) = change {
                self.host.save(change);
            }
            self.gestures.placement = None;
        }
    }
}

impl Interaction for Desktop {
    fn background(&mut self) {
        self.gestures.info = None;
        self.cancel_draft();
    }

    fn frame_drag(&mut self, id: FrameId, header: bool, d: &Drag, size: (f32, f32)) -> bool {
        if matches!(d.phase, Phase::Down) {
            self.gestures.interrupt();
            self.gestures.hand = self.gestures.space;
            if self.gestures.hand {
                return self.navigate(Gesture::Start, size);
            }
            self.background();
            if let Some(e) = self.library.entry_mut(id.project) {
                let _ = e.project.execute(Command::Select(id));
            }
        }
        if self.gestures.hand {
            return self.navigate(Gesture::Drag(d.dx.into(), d.dy.into()), size);
        }
        if header {
            self.reposition(id, d);
        } else if d.cancelled() {
            self.cancel_draft();
        } else {
            let [x, y] = d.window;
            let start = ScreenPoint {
                x: (x - d.dx).into(),
                y: (y - d.dy).into(),
            };
            let current = ScreenPoint {
                x: x.into(),
                y: y.into(),
            };
            self.annotate(id, start, current, matches!(d.phase, Phase::Up));
        }
        false
    }

    fn toggle_info(&mut self, id: FrameId) {
        self.gestures.info = (self.gestures.info != Some(id)).then_some(id);
    }

    fn toggle_favorite(&mut self, id: FrameId) {
        let favorite = self
            .library
            .entry(id.project)
            .and_then(|e| e.meta(id))
            .is_some_and(|m| m.favorite);
        if let Some(change) = self.library.favorite(id, !favorite) {
            self.host.save(change);
        }
    }
}
