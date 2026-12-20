//! Validate a whole batch before publishing its revisions to the live project.
use super::{Change, Edit, Library, Log, Metadata, Revision};
use crate::{
    Frame, Iteration, ProjectId, allocate_frame,
    workspace::{Files, Snapshot},
};
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};

impl Revision {
    /// Stage returns one row per frame in ascending ID order. Validate the
    /// whole batch before changing either the live project or the saved one.
    pub fn valid_batch(project: ProjectId, rows: &[Self]) -> bool {
        let Some(first) = rows.first() else {
            return true; // A file-only change consumes no commit ID.
        };
        rows.is_sorted_by(|a, b| a.frame.id < b.frame.id)
            && rows.iter().all(|row| {
                row.frame.id.project == project
                    && row.log.commit == first.log.commit
                    && row.log.frame == row.frame.id
                    && row.log.iteration == row.meta.iteration
            })
    }
}

impl Library {
    /// Stage only affected frames. Repeated edits to the same frame are folded
    /// into a single revision. No edit reaches the live scene until the whole
    /// batch has passed validation.
    pub fn stage(
        &self,
        project: ProjectId,
        edits: Vec<Edit>,
        message: &str,
        created: i64,
    ) -> Option<Vec<Revision>> {
        if edits.is_empty() {
            return None;
        }
        let entry = self.entry(project)?;
        let commit = entry.last_commit.checked_next()?;
        let mut next = entry.project.next_number();
        let mut staged = BTreeMap::new();
        let log = |frame, iteration| Log {
            snapshot: None,
            frame,
            iteration,
            message: message.into(),
            created,
            commit,
        };
        for edit in edits {
            match edit {
                Edit::Create {
                    name,
                    bounds,
                    content,
                } => {
                    let (id, name) = allocate_frame(project, &mut next, Some(&name))?;
                    staged.insert(
                        id,
                        Revision {
                            frame: Frame { id, bounds },
                            name,
                            meta: Metadata {
                                created,
                                updated: created,
                                content: content.into(),
                                iteration: Iteration(1),
                                ..Metadata::default()
                            },
                            log: log(id, Iteration(1)),
                            anchor_scale: None,
                        },
                    );
                }
                Edit::Update {
                    id,
                    name,
                    bounds,
                    content,
                } => {
                    if name.is_none() && bounds.is_none() && content.is_none() {
                        return None;
                    }
                    if let alloc::collections::btree_map::Entry::Vacant(slot) = staged.entry(id) {
                        let frame = *entry.project.frame(id)?;
                        let mut meta = entry.meta(id).cloned().unwrap_or_else(|| Metadata {
                            created: entry.details.created,
                            ..Metadata::default()
                        });
                        meta.updated = created;
                        meta.iteration = meta.iteration.checked_next()?;
                        slot.insert(Revision {
                            frame,
                            name: entry.project.frame_name(id)?.into(),
                            log: log(id, meta.iteration),
                            meta,
                            anchor_scale: None,
                        });
                    }
                    let rev = staged.get_mut(&id)?;
                    if let Some(name) = name {
                        if name.trim().is_empty() {
                            return None;
                        }
                        rev.name = name.trim().into();
                    }
                    if let Some(content) = content {
                        rev.meta.content = content.into();
                    }
                    if let Some(bounds) = bounds {
                        rev.frame.bounds = bounds;
                        if let Some(frame) = entry.project.frame(id) {
                            let (_, w, h) = bounds.geometry();
                            let (_, old_w, old_h) = frame.bounds.geometry();
                            let scale = (w / old_w, h / old_h);
                            if !(scale.0.is_finite() && scale.1.is_finite()) {
                                return None;
                            }
                            rev.anchor_scale = (scale != (1., 1.)).then_some(scale);
                        }
                    }
                }
            }
        }
        // Sorted IDs ensure new frames are appended in allocation order.
        Some(staged.into_values().collect())
    }

    pub fn commit(
        &mut self,
        project: ProjectId,
        edits: Vec<Edit>,
        message: &str,
        created: i64,
    ) -> Option<Change> {
        let revisions = self.stage(project, edits, message, created)?;
        self.publish(project, revisions, None)
    }

    pub fn publish(
        &mut self,
        project: ProjectId,
        mut revisions: Vec<Revision>,
        files: Option<Files>,
    ) -> Option<Change> {
        let entry = self.entry_mut(project)?;
        let mut next = entry.project.next_number();
        if !Revision::valid_batch(project, &revisions)
            || revisions
                .first()
                .is_some_and(|first| Some(first.log.commit) != entry.last_commit.checked_next())
        {
            return None;
        }
        for rev in &revisions {
            let previous = entry
                .meta(rev.frame.id)
                .map_or(Iteration::default(), |m| m.iteration);
            if previous.checked_next()? != rev.meta.iteration {
                return None;
            }
            if entry.project.frame(rev.frame.id).is_none() {
                if rev.frame.id.number != next {
                    return None;
                }
                next = next.checked_add(1)?;
            }
        }
        // Previewing, rejecting a staged batch, or saving only files consumes no ID.
        if let Some(first) = revisions.first() {
            entry.last_commit = first.log.commit;
        }
        entry.project.reserve_numbers(next);
        entry.generation += 1;
        for rev in &mut revisions {
            let id = rev.frame.id;
            if let Some(index) = entry.project.index(id) {
                entry.project.frames[index] = rev.frame;
                entry.project.labels[index].clone_from(&rev.name);
            } else {
                entry.project.frames.push(rev.frame);
                entry.project.labels.push(rev.name.clone());
            }
            rev.log.snapshot = Some(Arc::new(Snapshot {
                meta: rev.meta.clone(),
                name: rev.name.clone(),
                bounds: rev.frame.bounds,
            }));
            entry.activity.latest = Some(id);
            if entry.activity.follow && entry.activity.working.is_none() {
                entry.activity.focus = Some(id);
            }
            if let Some((sx, sy)) = rev.anchor_scale {
                for comment in entry.comments.iter_mut().filter(|c| c.frame == id) {
                    comment.point.x *= sx;
                    comment.point.y *= sy;
                    comment.area = comment.area.map(|(w, h)| (w * sx, h * sy));
                }
            }
            entry.log.push(rev.log.clone());
            entry.metadata.insert(id, rev.meta.clone());
        }
        if let Some(files) = files {
            entry.files = files.clone();
            Some(Change::Workspace(project, files, revisions))
        } else {
            Some(Change::Commit(revisions))
        }
    }
}
