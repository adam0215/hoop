use super::{Desktop, Route};
use hoop_core::{
    Camera, ProjectId,
    library::{Change, Library},
    tabs::Command,
};
use hoop_design::{
    board::PAD,
    tabs::{Action, Controls},
};

impl Desktop {
    pub(super) fn active_view(library: &Library) -> (Route, Camera) {
        library
            .tabs
            .active()
            .project
            .and_then(|id| library.entry(id))
            .map_or((Route::Home, Camera::default()), |entry| {
                (Route::Canvas(entry.project.id()), entry.camera)
            })
    }

    pub(super) fn request_tab(&mut self, command: Command<'_>) -> Result<(), &'static str> {
        self.library.tabs.draft = self.has_draft();
        let result = self.apply_tab(command);
        self.library.tabs.draft = false;
        result
    }

    fn apply_tab(&mut self, command: Command<'_>) -> Result<(), &'static str> {
        self.library.tabs.apply(command)?;
        self.sync_tabs();
        Ok(())
    }

    pub(super) fn has_draft(&self) -> bool {
        self.composing()
            || ((self.route == Route::New
                || (self.route == Route::Settings && self.return_to == Route::New))
                && !self.name.text.is_empty())
    }

    /// One commit path for local controls, agent commands and frame navigation.
    pub(super) fn sync_tabs(&mut self) {
        let Some((session, activate)) = self.library.tabs.take_update() else {
            return;
        };
        self.host.save(Change::Tabs(session));
        if activate {
            self.overflow = false;
            self.menu = false;
            self.gestures = Default::default();
            self.cancel_draft();
            self.motion.reset();
            (self.route, self.base) = Self::active_view(&self.library);
            self.watch_thread();
        }
        self.trim_tabs();
    }

    pub(super) fn replace_active(&mut self, project: Option<ProjectId>) {
        let active = self.library.tabs.active().id;
        let _ = self.apply_tab(Command::Replace(active, project));
    }

    fn trim_tabs(&mut self) {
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
            if super::previews::on_screen(&rect, (w, h)) {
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
        let _ = self.request_tab(command);
    }
}
