use super::{Desktop, Route};
use alloc::vec::Vec;
use hoop_core::{FrameId, Iteration, library::Metadata};
use hoop_design::{
    Preview,
    live::{Input, LiveControls},
};

pub struct WebRequest {
    pub session: u64,
    pub size: (u32, u32),
    pub source: Option<(FrameId, Metadata)>,
    pub events: Vec<Input>,
    pub close: bool,
}
#[derive(Default)]
pub(super) struct Playback {
    pub id: Option<FrameId>,
    pub image: Option<Preview>,
    pub size: (u32, u32),
    session: u64,
    iteration: Iteration,
    events: Vec<Input>,
    opening: bool,
    focused: bool,
    pending: bool,
    next: f64,
    last_change: f64,
}

impl Desktop {
    pub fn playing(&self) -> Option<FrameId> {
        self.playback.id
    }
    pub fn web_focused(&self) -> bool {
        self.playback.focused
            && !self.drafting()
            && self.playing().is_some()
            && self.connections.menu.is_none()
    }
    pub fn blur_web(&mut self) {
        self.playback.focused = false;
    }
    pub fn toggle_play(&mut self, id: FrameId) {
        let already = self.playing() == Some(id);
        self.stop_playback();
        if already || self.route != Route::Canvas(id.project) || self.composing() {
            return;
        }
        let Some(entry) = self.library.entry_mut(id.project) else {
            return;
        };
        let Some(frame) = entry.project.frame(id) else {
            return;
        };
        let (_, w, h) = frame.bounds.geometry();
        entry.play(Some(id));
        self.playback.id = Some(id);
        self.playback.size = (w as u32, h as u32);
        self.playback.iteration = entry.meta(id).map_or(Iteration::default(), |m| m.iteration);
        self.playback.opening = true;
        self.playback.next = 0.;
        self.clear_history_hover();
        self.interrupt_gesture();
        self.gestures.info = None;
        self.tips.clear();
    }
    pub(super) fn stop_playback(&mut self) {
        let Some(id) = self.playing() else { return };
        if let Some(entry) = self.library.entry_mut(id.project) {
            entry.play(None);
        }
        let p = &mut self.playback;
        self.host.web(WebRequest {
            session: p.session,
            size: p.size,
            source: None,
            events: Vec::new(),
            close: true,
        });
        self.playback = Playback {
            session: p.session + 1,
            ..Default::default()
        };
    }
    pub fn web_ready(&mut self, session: u64, result: Result<Option<Preview>, ()>) -> bool {
        if self.playback.session != session {
            return false;
        }
        let p = &mut self.playback;
        p.pending = false;
        match result {
            Ok(Some(image)) => {
                p.image = Some(image);
                p.last_change = p.next;
                true
            }
            Ok(None) => false,
            Err(()) => {
                self.stop_playback();
                true
            }
        }
    }

    /// Keep a single browser capture in flight. Batch input during slow paints.
    /// The host schedules the next wake, idle previews drop to 4 Hz.
    pub fn tick_web(&mut self, now: f64) -> Option<f64> {
        let id = self.playing()?;
        let entry = self.library.entry(id.project)?;
        let Some(f) = entry.project.frame(id) else {
            self.stop_playback();
            return None;
        };
        let (_, w, h) = f.bounds.geometry();
        let m = entry.meta(id)?;
        let p = &mut self.playback;
        if p.iteration != m.iteration || p.size != (w as u32, h as u32) {
            self.stop_playback();
            self.toggle_play(id);
            return Some(now);
        }
        if p.pending {
            return None;
        }
        if p.next > now && p.events.is_empty() {
            return Some(p.next);
        }
        let active = !p.events.is_empty() || now - p.last_change < 1.;
        let request = WebRequest {
            session: p.session,
            size: p.size,
            source: p.opening.then(|| (id, m.clone())),
            events: core::mem::take(&mut p.events),
            close: false,
        };
        if !self.host.web(request) {
            return Some(now + 0.05);
        }
        p.opening = false;
        p.pending = true;
        p.next = now + if active { 1. / 60. } else { 0.25 };
        None
    }
    pub fn toggle_canvas_ui(&mut self) -> bool {
        if let Route::Canvas(id) = self.route
            && !self.drafting()
            && let Some(e) = self.library.entry_mut(id)
        {
            e.activity.hidden = !e.activity.hidden;
            self.interrupt_gesture();
            self.clear_history_hover();
            self.tips.clear();
            self.close_threads();
            self.overflow = false;
            return true;
        }
        false
    }
    pub(super) fn hidden(&self) -> bool {
        matches!(self.route, Route::Canvas(id) if self.library.entry(id).is_some_and(|e|e.activity.hidden))
    }
    pub fn tick_activity(&mut self) -> (bool, Option<u64>) {
        let Route::Canvas(id) = self.route else {
            return (false, None);
        };
        let requested = self.library.entry(id).and_then(|e| e.activity.playing);
        let mut changed = requested != self.playing() && !self.drafting();
        if changed {
            if let Some(frame) = requested {
                self.toggle_play(frame);
            } else {
                self.stop_playback();
            }
        }
        let can_focus =
            !self.drafting() && self.playing().is_none() && self.gestures.pan_start.is_none();
        let Some(e) = self.library.entry_mut(id) else {
            return (false, None);
        };
        let activity = &mut e.activity;
        let mut delay = None;
        if activity.working.is_some() {
            let remaining = activity.expires - self.host.now();
            if remaining <= 0 {
                activity.working = None;
                activity.focus = None;
                changed = true
            } else {
                delay = Some(remaining as u64)
            }
        }
        if can_focus && let Some(frame) = activity.focus.take() {
            self.focus_frame(frame, self.available(self.size.get()));
            changed = true
        }
        (changed, delay)
    }
}
impl LiveControls for Desktop {
    fn follow(&mut self) {
        self.tips.clear();
        if let Route::Canvas(id) = self.route
            && let Some(e) = self.library.entry_mut(id)
        {
            e.follow(!e.activity.follow);
        }
    }
    fn jump(&mut self) {
        if let Route::Canvas(id) = self.route
            && let Some(frame) = self.library.entry(id).and_then(|e| e.latest())
        {
            self.focus_frame(frame, self.available(self.size.get()));
        }
    }
    fn stop(&mut self) {
        self.stop_playback()
    }
    fn web_input(&mut self, input: Input) {
        let p = &mut self.playback;
        if p.id.is_none() {
            return;
        }
        if matches!(&input, Input::Pointer("down", ..)) {
            p.focused = true;
        }
        match (p.events.last_mut(), &input) {
            (Some(Input::Pointer("hover", _, _)), Input::Pointer("hover", _, _)) => {
                p.events.pop();
            }
            (Some(Input::Scroll(_, _, dx, dy)), Input::Scroll(_, _, x, y)) => {
                *dx += x;
                *dy += y;
                return;
            }
            _ => {}
        }
        if p.events.len() < 256 {
            p.events.push(input)
        }
    }
}
