use super::{Desktop, Route};
use hoop_core::{
    ProjectId,
    tabs::{Command, Tab},
};
use hoop_design::{
    board::PAD,
    tabs::{Action, Controls},
};

impl Desktop {
    pub(super) fn save_tabs(&mut self) {
        if let Some(session) = self.library.tabs.take_session() {
            self.host.save(hoop_core::library::Change::Tabs(session));
        }
    }

    pub(super) fn apply_tab(&mut self, command: Command<'_>) -> Result<(), &'static str> {
        self.library.tabs.apply(command)?;
        self.save_tabs();
        Ok(())
    }

    pub(super) fn has_draft(&self) -> bool {
        self.composing()
            || ((self.route == Route::New
                || (self.route == Route::Settings && self.return_to == Route::New))
                && !self.name.text.is_empty())
    }

    pub(super) fn sync_tabs(&mut self, before: Tab) {
        if self.library.tabs.active() != before {
            self.activate_tab();
        }
        self.trim_tabs();
    }

    pub(super) fn replace_active(&mut self, project: Option<ProjectId>) {
        let active = self.library.tabs.active().id;
        if self.apply_tab(Command::Replace(active, project)).is_ok() {
            self.activate_tab();
            self.trim_tabs();
        }
    }

    pub(super) fn activate_tab(&mut self) {
        self.overflow = false;
        self.menu = false;
        self.gestures = Default::default();
        self.cancel_draft();
        self.motion.reset();
        self.route = match self.library.tabs.active().project {
            Some(id) => {
                if let Some(e) = self.library.entry(id) {
                    self.base = e.camera;
                }
                Route::Canvas(id)
            }
            None => Route::Home,
        };
        self.watch_thread();
    }

    pub(super) fn trim_tabs(&mut self) {
        let tabs = &self.library.tabs;
        self.versions.retain(|id, _| tabs.warm(id.project));
        self.previews.order.retain(|id| tabs.warm(id.project));
        self.previews.entries.retain(|id, p| {
            if tabs.warm(id.project) {
                true
            } else {
                self.previews.bytes -= p.byte_len();
                false
            }
        });
    }

    fn preload_tab(&mut self, project: ProjectId) {
        if self.library.tabs.warm(project) {
            return;
        }
        self.library.tabs.touch(project);
        self.trim_tabs();
        let Some(entry) = self.library.entry(project) else {
            return;
        };
        let (w, h) = self.size.get();
        let camera = entry.camera.pan(PAD.into(), PAD.into());
        let Ok(viewport) = camera.viewport((w + 2. * PAD).into(), (h + 2. * PAD).into()) else {
            return;
        };
        // Match foreground raster sizing by counting the overscan too.
        // Keep only the frontmost on-screen frames, without allocating or
        // sorting a dense project's entire scene on a pointer event.
        let mut sample = [None; 4];
        let mut count = 0;
        let mut next = 0;
        for (id, rect) in entry.project.scene().visible(viewport) {
            count += 1;
            let x = rect.origin.x - f64::from(PAD);
            let y = rect.origin.y - f64::from(PAD);
            if x < w.into() && y < h.into() && x + rect.width > 0. && y + rect.height > 0. {
                sample[next] = Some(id);
                next = (next + 1) % sample.len();
            }
        }
        for id in sample.into_iter().flatten() {
            self.preview(entry, id, count);
        }
    }
}

impl Controls for Desktop {
    fn tab_action(&mut self, action: Action) {
        let before = self.library.tabs.active();
        let command = match action {
            Action::Overflow => {
                self.overflow = !self.overflow;
                return;
            }
            Action::Hover(id, false) => {
                if self.hovered_tab == Some(id) {
                    self.hovered_tab = None;
                }
                return;
            }
            Action::Hover(id, true) => {
                self.hovered_tab = Some(id);
                if let Some(p) = self
                    .library
                    .tabs
                    .slots()
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.project)
                {
                    self.preload_tab(p)
                }
                return;
            }
            Action::Add => Command::New(None),
            Action::Close(id) => Command::Close(id),
            Action::Select(id) => Command::Select(id),
            Action::Move(id, to) => {
                if self
                    .library
                    .tabs
                    .slots()
                    .get(to)
                    .is_some_and(|t| t.id != id)
                {
                    let _ = self.apply_tab(Command::Move(id, to));
                }
                return;
            }
        };
        self.overflow = false;
        self.library.tabs.draft = self.has_draft();
        let result = self.apply_tab(command);
        self.library.tabs.draft = false;
        if result.is_ok() {
            self.sync_tabs(before)
        }
    }
}
