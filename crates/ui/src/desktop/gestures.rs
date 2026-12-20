mod placement;

use super::{Desktop, Route};
use alloc::format;
use hoop_core::{
    Bounds, Camera, Command, FrameId, Iteration, ScreenPoint, ScreenRect, Viewport,
    library::{Entry, Library},
};
use hoop_design::{
    Surface,
    board::{Gesture, Navigation, PAD},
    chrome::Chrome,
    gestures::{Details, Drag, FrameAction, FrameControls, FrameMenu, Interaction, Phase},
};
use placement::{Flight, Placement};

#[derive(Clone, Copy)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy)]
enum DragTarget {
    Background,
    Hand,
    Title(FrameId),
    Artwork(FrameId),
}

#[derive(Default)]
pub(super) struct Gestures {
    pub space: bool,
    target: Option<DragTarget>,
    pub pan_start: Option<Camera>,
    placement: Option<Placement>,
    pub(super) info: Option<FrameId>,
    menu: Option<(FrameId, FrameMenu)>,
    flight: Option<Flight>,
    hint_until: Option<f64>,
}

impl Gestures {
    pub(super) fn controls<'a>(&self, entry: &'a Entry, id: FrameId) -> FrameControls<'a> {
        let meta = entry.meta(id);
        FrameControls {
            favorite: meta.is_some_and(|m| m.favorite),
            breakpoints: meta.map_or(&[], |m| m.breakpoints.as_slice()),
            width: entry
                .project
                .frame(id)
                .map_or(0., |f| f.bounds.geometry().1),
            hidden: entry.activity.hidden,
            working: entry.activity.working == Some(id),
            menu: self
                .menu
                .filter(|(frame, _)| *frame == id)
                .map(|(_, menu)| menu),
            ..Default::default()
        }
    }

    pub fn reconcile(&mut self, library: &Library) {
        if let Some((id, menu)) = self.menu
            && library.entry(id.project).is_none_or(|entry| {
                entry.activity.hidden
                    || entry.project.frame(id).is_none()
                    || (menu == FrameMenu::Breakpoints
                        && entry
                            .meta(id)
                            .is_none_or(|meta| meta.breakpoints.is_empty()))
            })
        {
            self.menu = None;
        }
        if let Some(p) = &self.placement
            && library
                .entry(p.id.project)
                .and_then(|e| e.project.frame(p.id))
                .map(|f| f.bounds)
                != Some(p.start)
        {
            // A concurrent agent edit owns the new geometry, even if the
            // pointer is still held. Ignore subsequent motion until mouse down.
            self.placement = None;
        }
    }

    pub fn bounds(&self, entry: &Entry, id: FrameId) -> Option<Bounds> {
        match &self.placement {
            Some(p) if p.id == id => Some(p.current),
            _ => Some(entry.project.frame(id)?.bounds),
        }
    }

    // Draw the in-flight frame and its annotations at the proposed position
    // without publishing uncommitted geometry to other library clients.
    pub fn visible<'a>(
        &'a self,
        entry: &'a Entry,
        viewport: Viewport,
    ) -> impl Iterator<Item = (FrameId, ScreenRect)> + 'a {
        let moving = self.placement.as_ref();
        entry
            .project
            .scene()
            .visible(viewport)
            .filter(move |(id, _)| moving.is_none_or(|p| p.id != *id))
            .chain(moving.and_then(|p| Some((p.id, viewport.project(p.current)?))))
    }
}

impl Desktop {
    pub(super) fn interrupt_gesture(&mut self) -> bool {
        let selecting = self.drafting() && !self.composing();
        if selecting {
            self.cancel_draft();
        }
        let gestures = &mut self.gestures;
        gestures.flight = None;
        gestures.pan_start = None;
        gestures.target = None;
        let hinted = gestures.hint_until.take().is_some();
        let menu = gestures.menu.take().is_some();
        gestures.placement.take().is_some() || hinted || selecting || menu
    }

    pub fn space(&mut self, held: bool) {
        self.gestures.space = held;
    }

    pub fn focus_frame(&mut self, id: FrameId, available: (f32, f32)) {
        let camera = self.library.tabs.active().camera;
        if self.route == Route::Canvas(id.project)
            && let Some(entry) = self.library.entry_mut(id.project)
            && let Some(frame) = entry.project.frame(id)
        {
            let flight = Flight::new(camera, frame.bounds, available);
            let _ = entry.project.execute(Command::Select(id));
            self.interrupt_gesture();
            self.gestures.flight = Some(flight);
            self.gestures.info = None;
        }
    }

    /// Arrow steps are measured in canvas units. Never quantize or snap a key press.
    /// The caller schedules a single wake at the returned deadline.
    pub fn nudge(&mut self, arrow: Arrow, shift: bool, now: f64) -> Option<f64> {
        let Route::Canvas(project) = self.route else {
            return None;
        };
        if self.drafting()
            || self.overflow
            || self.connections.menu.is_some()
            || self.gestures.menu.is_some()
            || self.gestures.space
            || self.gestures.placement.is_some()
        {
            return None;
        }
        let entry = self.library.entry(project)?;
        let id = entry.project.selected()?;
        let mut point = entry.project.frame(id)?.bounds.geometry().0;
        let step = if shift { 8. } else { 1. };
        match arrow {
            Arrow::Left => point.x -= step,
            Arrow::Right => point.x += step,
            Arrow::Up => point.y -= step,
            Arrow::Down => point.y += step,
        }
        let change = self.library.move_frame(id, point)?;
        self.host.save(change);
        self.gestures.info = None;
        let deadline = now + 0.55;
        self.gestures.hint_until = Some(deadline);
        Some(deadline)
    }

    pub fn expire_guides(&mut self, now: f64) -> bool {
        let expired = self.gestures.hint_until.is_some_and(|end| now >= end);
        if expired {
            self.gestures.hint_until = None;
        }
        expired
    }

    pub fn tick_gestures(&mut self, now: f64) -> bool {
        let (Route::Canvas(id), Some(flight)) = (self.route, self.gestures.flight.as_mut()) else {
            return false;
        };
        let (camera, done) = flight.at(now);
        self.move_camera(id, camera);
        self.reset_motion();
        if done {
            self.gestures.flight = None;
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
        if self.gestures.hint_until.is_some()
            && let Some(id) = entry.project.selected()
            && let Some(frame) = entry.project.frame(id)
        {
            let hint = Placement::at_rest(frame, entry.project.scene().0);
            return surface.guides(c, hint.guides(padded), size);
        }
        if !entry.activity.hidden
            && let Some(id) = self.gestures.info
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
                iteration: m.map_or(Iteration::default(), |m| m.iteration),
                created: stamp(m.map_or(0, |m| m.created)),
                updated: stamp(m.map_or(0, |m| m.updated)),
            };
            return surface.details::<Self>(id, c, r, size, data);
        }
        surface
    }

    fn reposition(&mut self, id: FrameId, d: &Drag) {
        let Some(entry) = self.library.entry(id.project) else {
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
        if moved {
            let origin = placement.drag(
                entry.project.scene().0,
                self.library.camera(entry).scale(),
                dx,
                dy,
            );
            placement.current = placement.start.moved(origin).unwrap_or(placement.start);
        } else {
            *placement = Placement::new(id, placement.start);
        }
        if matches!(d.phase, Phase::Up) {
            if placement.current != placement.start
                && entry
                    .project
                    .frame(id)
                    .is_some_and(|f| f.bounds == placement.start)
                && let Some(change) = self.library.move_frame(id, placement.current.geometry().0)
            {
                self.host.save(change);
            }
            self.gestures.placement = None;
        }
    }

    pub(super) fn background(&mut self) {
        self.blur_web();
        if let Route::Canvas(id) = self.route
            && let Some(entry) = self.library.entry_mut(id)
        {
            entry.project.clear_selection();
        }
        self.gestures.info = None;
        self.cancel_draft();
    }

    fn pan_drag(&mut self, d: &Drag, size: (f32, f32)) -> bool {
        if matches!(d.phase, Phase::Down) {
            let live = self.navigate(Gesture::Start, size);
            self.gestures.target = Some(if !self.gestures.space {
                DragTarget::Background
            } else {
                DragTarget::Hand
            });
            return live;
        }
        if self.gestures.pan_start.is_none() {
            return false;
        }
        let released = matches!(d.phase, Phase::Up);
        if matches!(self.gestures.target, Some(DragTarget::Background)) {
            if d.dx * d.dx + d.dy * d.dy < 4. {
                if released {
                    self.interrupt_gesture();
                    if !d.cancelled() {
                        self.background();
                    }
                }
                return false;
            }
            self.gestures.target = Some(DragTarget::Hand);
        }
        let live = self.navigate(Gesture::Drag(d.dx.into(), d.dy.into()), size);
        if released {
            self.interrupt_gesture();
        }
        live
    }
}

impl Interaction for Desktop {
    fn canvas_drag(&mut self, d: &Drag, size: (f32, f32)) -> bool {
        self.pan_drag(d, size)
    }

    fn frame_drag(&mut self, id: FrameId, header: bool, d: &Drag, size: (f32, f32)) -> bool {
        if self.route != Route::Canvas(id.project) {
            return false;
        }
        if matches!(d.phase, Phase::Down) {
            if self.gestures.space {
                return self.pan_drag(d, size);
            }
            self.stop_playback();
            self.interrupt_gesture();
            self.background();
            self.gestures.target = Some(if header {
                DragTarget::Title(id)
            } else {
                DragTarget::Artwork(id)
            });
            if let Some(e) = self.library.entry_mut(id.project) {
                let _ = e.project.execute(Command::Select(id));
            }
        }
        // Rune can retain capture across two tabs showing the same frame.
        // Only finish gestures started in the current view.
        let target = self.gestures.target;
        if matches!(target, Some(DragTarget::Hand)) {
            return self.pan_drag(d, size);
        }
        if matches!(d.phase, Phase::Up) {
            self.gestures.target = None;
        }
        match target {
            Some(DragTarget::Title(frame)) if frame == id => {
                self.reposition(id, d);
                return false;
            }
            Some(DragTarget::Artwork(frame)) if frame == id => {}
            _ => return false,
        }
        if d.cancelled() {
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

    fn frame_action(&mut self, id: FrameId, action: FrameAction) {
        if self.route != Route::Canvas(id.project) {
            return;
        }
        self.blur_web();
        let previous = self.gestures.menu.take();
        self.tips.clear();
        let Some(entry) = self.library.entry(id.project) else {
            return;
        };
        let Some(frame) = entry.project.frame(id) else {
            return;
        };
        match action {
            FrameAction::Menu(None) => {}
            FrameAction::Menu(Some(menu)) => {
                self.interrupt_gesture();
                self.reset_motion();
                self.gestures.info = None;
                self.gestures.menu = Some((id, menu));
            }
            FrameAction::Width(width) => {
                if frame.bounds.geometry().1 != f64::from(width)
                    && let Some(change) = self.library.breakpoint(id, None, Some(width))
                {
                    self.interrupt_gesture();
                    self.reset_motion();
                    self.gestures.info = None;
                    self.host.save(change);
                }
            }
            FrameAction::Info => {
                self.reset_motion();
                self.gestures.hint_until = None;
                self.gestures.info = (self.gestures.info != Some(id)).then_some(id);
            }
            FrameAction::Favorite => {
                let favorite = entry.meta(id).is_some_and(|m| m.favorite);
                if let Some(change) = self.library.favorite(id, !favorite) {
                    self.host.save(change);
                }
            }
            FrameAction::History => self.frame_history(id),
            FrameAction::TogglePlay => self.toggle_play(id),
            FrameAction::Delete => {
                if previous == Some((id, FrameMenu::ConfirmDelete))
                    && let Some(change) = self.library.delete_frame(id)
                {
                    self.host.save(change);
                }
            }
        }
    }
}
