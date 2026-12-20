use super::{Desktop, Route};
use hoop_core::{
    Camera, ProjectId,
    library::{Change, Library},
    tabs::Command,
};
use hoop_design::tabs::{Action, Controls};

impl Desktop {
    pub(super) fn active_view(library: &Library) -> (Route, Camera) {
        let tab = library.tabs.active();
        (tab.project.map_or(Route::Home, Route::Canvas), tab.camera)
    }

    pub(super) fn request_tab(&mut self, command: Command<'_>) -> Result<(), &'static str> {
        self.library.tabs.draft = self.has_draft();
        let result = self.library.apply_tab(command);
        self.library.tabs.draft = false;
        if result.is_err() && self.route == Route::New {
            self.name_rejections += 1;
        }
        result?;
        self.sync_tabs();
        Ok(())
    }

    pub(super) fn has_draft(&self) -> bool {
        self.composing()
            || ((self.route == Route::New
                || (self.route == Route::Settings && self.return_to == Route::New))
                && !self.name.text.trim().is_empty())
    }

    /// One commit path for local controls, agent commands and frame navigation.
    pub(super) fn sync_tabs(&mut self) {
        let Some((session, activate)) = self.library.tabs.take_update() else {
            return;
        };
        self.host.save(Change::Tabs(session));
        if activate {
            self.host.clear_visible();
            // Revisit transient failures on the next activation, not on
            // every repaint while the browser is unavailable.
            self.versions.retain(|_, (_, status)| {
                use super::previews::Status;
                if *status == Status::Fallback {
                    *status = Status::Provisional;
                }
                *status != Status::Failed
            });
            self.demand.get_mut().visible.clear();
            self.arriving = None;
            self.stop_playback();
            self.clear_history_hover();
            self.tips.clear();
            self.feedback.hovered = None;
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

    fn preload_tab(&mut self, project: ProjectId, camera: Camera) {
        if self.library.tabs.warm(project) {
            return;
        }
        self.library.tabs.touch(project);
        self.trim_tabs();
        let Some(entry) = self.library.entry(project) else {
            return;
        };
        for (id, count) in super::visible_previews(&entry.project, camera, self.size.get()) {
            if let Some(request) = self.missing_preview(entry, id, count, camera) {
                self.host.request(entry, request);
            }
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
                if let Some(tab) = self
                    .library
                    .tabs
                    .slots()
                    .iter()
                    .find(|t| t.id == id)
                    .copied()
                    && let Some(p) = tab.project
                {
                    self.preload_tab(p, tab.camera)
                }
                return;
            }
            Action::Add => Command::New(None),
            Action::Home => Command::Select(hoop_core::tabs::HOME_ID),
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
                    let _ = self.request_tab(Command::Move(id, to));
                }
                return;
            }
        };
        self.overflow = false;
        let _ = self.request_tab(command);
    }
}
