use super::{Desktop, Route, previews::History};
use alloc::collections::{BTreeMap, BTreeSet};
use hoop_core::{
    Command, CommentId, FrameId, Iteration, ProjectId,
    library::{Change, Entry},
};
use hoop_design::board::{Panel, ReviewKind, ReviewRow, Reviews, SidebarControls};

#[derive(Default)]
pub(super) struct Sidebar {
    panels: BTreeMap<ProjectId, Panel>,
    expanded: BTreeSet<CommentId>,
    pub(super) history: History,
}

impl Sidebar {
    pub(super) fn close_panel(&mut self, project: ProjectId) {
        self.panels.remove(&project);
    }
}

impl Desktop {
    pub(super) fn panel(&self) -> Option<Panel> {
        let Route::Canvas(id) = self.route else {
            return None;
        };
        self.sidebar.panels.get(&id).copied()
    }

    pub(super) fn toggle_panel(&mut self, panel: Panel) {
        self.set_panel((self.panel() != Some(panel)).then_some(panel));
    }

    pub(super) fn set_panel(&mut self, panel: Option<Panel>) {
        let Route::Canvas(id) = self.route else {
            return;
        };
        self.clear_history_hover();
        if let Some(panel) = panel {
            if panel == Panel::History
                && self
                    .library
                    .entry(id)
                    .is_some_and(|e| e.project.selected().is_some())
            {
                self.stop_playback();
            }
            self.sidebar.panels.insert(id, panel);
        } else {
            self.sidebar.close_panel(id);
        }
    }

    pub(super) fn frame_history(&mut self, id: FrameId) {
        if self.route == Route::Canvas(id.project)
            && let Some(entry) = self.library.entry_mut(id.project)
            && entry.project.execute(Command::Select(id)).is_ok()
        {
            self.set_panel(Some(Panel::History));
        }
    }

    pub(super) fn clear_history_hover(&mut self) {
        self.sidebar.history.hovered = None;
    }

    pub(super) fn reviews<'a>(&'a self, entry: &'a Entry) -> Reviews<'a> {
        let mut reviews = Reviews::default();
        if self.panel() == Some(Panel::Comments) {
            reviews.comments = entry
                .comments
                .iter()
                .rev()
                .map(|comment| ReviewRow {
                    frame: comment.frame,
                    frame_name: entry.project.frame_name(comment.frame).unwrap_or_default(),
                    body: &comment.text,
                    day: self.host.date(comment.created),
                    time: self.host.time(comment.created),
                    kind: ReviewKind::Comment {
                        id: comment.id,
                        iteration: comment.iteration,
                        solved: comment.solved,
                        expanded: self.sidebar.expanded.contains(&comment.id),
                        author: comment.author.and_then(|id| {
                            self.library
                                .users
                                .get(&id)
                                .map(|user| (id, user.name.as_str(), user.initials.as_str()))
                        }),
                    },
                })
                .collect();
        }
        if self.panel() == Some(Panel::History) {
            let selected = entry.project.selected();
            self.preload_history(entry);
            reviews.log = entry
                .log
                .iter()
                .rev()
                .filter(|change| selected.is_none_or(|id| id == change.frame))
                .map(|change| ReviewRow {
                    frame: change.frame,
                    frame_name: entry.project.frame_name(change.frame).unwrap_or_default(),
                    body: &change.message,
                    day: self.host.date(change.created),
                    time: self.host.time(change.created),
                    kind: ReviewKind::Revision {
                        commit: change.commit,
                        iteration: change.iteration,
                        available: change.snapshot.is_some(),
                        current: entry
                            .meta(change.frame)
                            .is_some_and(|m| m.iteration == change.iteration),
                    },
                })
                .collect();
        }
        reviews
    }
}

impl SidebarControls for Desktop {
    fn toggle_history(&mut self) {
        self.toggle_panel(Panel::History);
    }

    fn hover_version(&mut self, frame: FrameId, iteration: Iteration, inside: bool) {
        let version = Some((frame, iteration));
        if inside
            && self.route == Route::Canvas(frame.project)
            && self.panel() == Some(Panel::History)
        {
            self.sidebar.history.hovered = version;
        } else if self.sidebar.history.hovered == version {
            self.clear_history_hover();
        }
    }

    fn use_version(&mut self, frame: FrameId, iteration: Iteration, duplicate: bool) {
        if self.route != Route::Canvas(frame.project) || self.panel() != Some(Panel::History) {
            return;
        }
        self.clear_history_hover();
        if let Ok(change) = self
            .library
            .use_version(frame, iteration, duplicate, self.host.now())
        {
            if duplicate
                && let Change::Commit(revisions) = &change
                && let Some(copy) = revisions.first()
            {
                self.arriving = Some((copy.frame.id, self.host.now()));
                self.focus_frame(copy.frame.id, self.available(self.size.get()));
            }
            self.host.save(change);
        }
    }

    fn review_frame(&mut self, frame: FrameId, size: (f32, f32)) {
        self.focus_frame(frame, self.available(size));
    }

    fn expand_comment(&mut self, id: CommentId) {
        if !self.sidebar.expanded.remove(&id) {
            self.sidebar.expanded.insert(id);
        }
    }

    fn solve_comment(&mut self, id: CommentId, solved: bool) {
        if let Some(change) = self.library.solve(id, solved) {
            self.host.save(change);
        }
    }

    fn remove_comment(&mut self, id: CommentId) {
        if let Some(change) = self.library.delete_comment(id) {
            self.sidebar.expanded.remove(&id);
            self.host.save(change);
        }
    }
}
