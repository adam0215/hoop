use super::Desktop;
use alloc::collections::BTreeSet;
use hoop_core::{FrameId, library::Entry};
use hoop_design::board::{ReviewKind, ReviewRow, Reviews, SidebarControls};

#[derive(Default)]
pub(super) struct Sidebar {
    pub(super) history: bool,
    expanded: BTreeSet<u64>,
}

impl Desktop {
    pub(super) fn reviews<'a>(&'a self, entry: &'a Entry) -> Reviews<'a> {
        let mut reviews = Reviews::default();
        if self.comments {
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
        if self.sidebar.history {
            reviews.log = entry
                .log
                .iter()
                .rev()
                .map(|change| ReviewRow {
                    frame: change.frame,
                    frame_name: entry.project.frame_name(change.frame).unwrap_or_default(),
                    body: &change.message,
                    day: self.host.date(change.created),
                    time: self.host.time(change.created),
                    kind: ReviewKind::Revision {
                        commit: change.commit,
                        iteration: change.iteration,
                    },
                })
                .collect();
        }
        reviews
    }
}

impl SidebarControls for Desktop {
    fn toggle_history(&mut self) {
        self.sidebar.history = !self.sidebar.history;
    }

    fn review_frame(&mut self, frame: FrameId, size: (f32, f32)) {
        self.focus_frame(frame, self.available(size));
    }

    fn expand_comment(&mut self, id: u64) {
        if !self.sidebar.expanded.remove(&id) {
            self.sidebar.expanded.insert(id);
        }
    }

    fn solve_comment(&mut self, id: u64, solved: bool) {
        if let Some(change) = self.library.solve(id, solved) {
            self.host.save(change);
        }
    }

    fn remove_comment(&mut self, id: u64) {
        if let Some(change) = self.library.delete_comment(id) {
            self.sidebar.expanded.remove(&id);
            self.host.save(change);
        }
    }
}
