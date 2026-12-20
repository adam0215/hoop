//! Shared project navigation and review state. Dates are formatted by the host.
use crate::workspace::{Activity, Files, Snapshot};
use crate::{
    Bounds, Camera, CanvasPoint, Command, CommentId, CommitId, Frame, FrameId, FramePoint,
    Iteration, Project, ProjectId,
};
use alloc::{collections::BTreeMap, string::String, sync::Arc, vec::Vec};

pub use hoop_domain::{Appearance, Provider, Sort, UserId};

/// The harness owns the identifier. A project without a link has no provider either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRef {
    provider: Provider,
    id: String,
}

impl ThreadRef {
    pub const MAX_LEN: usize = 256;

    pub fn new(provider: Provider, id: &str) -> Option<Self> {
        if id.is_empty()
            || id.len() > Self::MAX_LEN
            || id.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        Some(Self {
            provider,
            id: id.into(),
        })
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Clone, Debug)]
pub struct Details {
    pub name: String,
    pub thread: Option<ThreadRef>,
    pub created: i64,
    pub date: String,
}

/// Each OS account has its own database. Reserve its first user for the owner.
pub const LOCAL_USER: UserId = UserId(1);

#[derive(Clone, Debug)]
pub struct User {
    pub name: String,
    pub initials: String,
}

impl User {
    pub fn new(name: &str) -> Option<Self> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let initials = name
            .split_whitespace()
            .take(2)
            .filter_map(|word| word.chars().next()?.to_uppercase().next())
            .collect();
        Some(Self {
            name: name.into(),
            initials,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    pub iteration: Iteration,
    pub id: CommentId,
    pub created: i64,
    pub solved: bool,
    /// Optional rectangle extent. Both point (top-left) and extent are frame-local pixels.
    pub area: Option<(f64, f64)>,
    pub author: Option<UserId>,
    pub frame: FrameId,
    pub point: FramePoint,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub dependencies: Files,
    pub breakpoints: Vec<u32>,
    pub pinned: bool,
    pub favorite: bool,
    pub created: i64,
    pub updated: i64,
    pub iteration: Iteration,
    pub content: Arc<str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Log {
    pub snapshot: Option<Arc<Snapshot>>,
    pub frame: FrameId,
    pub created: i64,
    pub iteration: Iteration,
    pub message: String,
    /// Commit numbers are local to the project.
    pub commit: CommitId,
}

#[derive(Debug, Clone)]
pub enum Edit {
    Create {
        name: String,
        bounds: Bounds,
        content: String,
    },
    Update {
        id: FrameId,
        name: Option<String>,
        bounds: Option<Bounds>,
        content: Option<String>,
    },
}

#[derive(Debug)]
pub struct Revision {
    pub frame: Frame,
    pub name: String,
    pub meta: Metadata,
    pub log: Log,
    pub anchor_scale: Option<(f64, f64)>,
}

pub struct Entry {
    pub files: Files,
    pub generation: u64,
    pub activity: Activity,
    pub metadata: BTreeMap<FrameId, Metadata>,
    /// Highest published batch in this project, including deleted frames.
    pub last_commit: CommitId,
    pub log: Vec<Log>,
    pub project: Project,
    pub details: Details,
    /// Seed for future tabs. Use Library::camera for the currently displayed view.
    pub camera: Camera,
    pub comments: Vec<Comment>,
}

impl Entry {
    pub fn meta(&self, id: FrameId) -> Option<&Metadata> {
        self.metadata.get(&id)
    }
}

#[derive(Default)]
pub struct Library {
    /// Navigation for the local workspace.
    pub tabs: crate::tabs::Tabs,
    /// Retain the high-water mark after deletion. Stale tool calls must never
    /// be able to delete a new comment by reusing an old ID.
    pub last_comment: CommentId,
    pub users: BTreeMap<UserId, User>,
    /// Append-only, in ascending ID order. Sort the view via search_indices.
    pub projects: Vec<Entry>,
    appearance: Appearance,
}

/// Navigation request. The desktop persists any resulting tab or camera change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Project(ProjectId),
    Frame(FrameId),
}

#[derive(Debug)]
pub enum Change {
    Tabs(crate::tabs::Session),
    Comment(Comment),
    Solve(CommentId, bool),
    DeleteComment(CommentId),
    Favorite(FrameId, bool),
    Move(FrameId, CanvasPoint),
    Commit(Vec<Revision>),
    Workspace(ProjectId, Files, Vec<Revision>),
    Layout(FrameId, Vec<u32>, Vec<Frame>),
    DeleteFrame(FrameId),
    Register(String),
    FrameCreated(crate::Frame, String),
    Appearance(Appearance),
    Camera(ProjectId, Camera),
    Create(ProjectId, Details),
    Link(ProjectId, Option<ThreadRef>),
}

impl Library {
    /// Restore the project index before loading canvases. No changes need saving.
    pub fn restore(
        tabs: crate::tabs::Tabs,
        last_comment: CommentId,
        users: BTreeMap<UserId, User>,
        projects: Vec<Entry>,
        appearance: Appearance,
    ) -> Self {
        Self {
            tabs,
            last_comment,
            users,
            projects,
            appearance,
        }
    }

    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    #[must_use = "save the returned preference change"]
    pub fn set_appearance(&mut self, appearance: Appearance) -> Change {
        self.appearance = appearance;
        Change::Appearance(appearance)
    }

    pub fn register(&mut self, name: &str) -> Option<Change> {
        if name.contains('\0') || self.users.contains_key(&LOCAL_USER) {
            return None;
        }
        let user = User::new(name)?;
        let change = Change::Register(user.name.clone());
        self.users.insert(LOCAL_USER, user);
        Some(change)
    }

    pub fn search(&self, query: &str, sort: Sort) -> Vec<&Entry> {
        self.search_indices(query, sort)
            .into_iter()
            .map(|i| &self.projects[i])
            .collect()
    }

    /// Indices stay valid while the desktop appends projects. Virtual rows can
    /// borrow just the visible names and thread labels during layout.
    pub fn search_indices(&self, query: &str, sort: Sort) -> Vec<usize> {
        let q = query.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                q.is_empty()
                    || e.details.name.to_lowercase().contains(&q)
                    || e.details
                        .thread
                        .as_ref()
                        .is_some_and(|t| t.id().to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect();
        let order = |&i: &usize| {
            let e = &self.projects[i];
            (e.details.created, e.project.id())
        };
        match sort {
            Sort::Newest => rows.sort_unstable_by_key(|i| core::cmp::Reverse(order(i))),
            Sort::Oldest => rows.sort_unstable_by_key(order),
            Sort::Name => {
                rows.sort_by_cached_key(|&i| self.projects[i].details.name.to_lowercase())
            }
        }
        rows
    }

    pub fn add(&mut self, details: Details) -> Change {
        let id = ProjectId(
            self.projects
                .iter()
                .map(|e| e.project.id().0)
                .max()
                .unwrap_or(0)
                + 1,
        );
        self.projects.push(Entry {
            files: Files::new(),
            generation: 0,
            activity: Activity::default(),
            metadata: BTreeMap::new(),
            last_commit: CommitId::default(),
            log: Vec::new(),
            project: Project::new(id),
            details: details.clone(),
            camera: Camera::default(),
            comments: Vec::new(),
        });
        Change::Create(id, details)
    }

    pub fn link(&mut self, id: ProjectId, thread: Option<ThreadRef>) -> Option<Change> {
        self.entry_mut(id)?.details.thread.clone_from(&thread);
        Some(Change::Link(id, thread))
    }

    // Resolve tab titles and the active canvas without scanning the full index.
    fn project_index(&self, id: ProjectId) -> Option<usize> {
        self.projects
            .binary_search_by_key(&id, |e| e.project.id())
            .ok()
    }
    pub fn entry(&self, id: ProjectId) -> Option<&Entry> {
        self.projects.get(self.project_index(id)?)
    }
    pub fn entry_mut(&mut self, id: ProjectId) -> Option<&mut Entry> {
        let index = self.project_index(id)?;
        self.projects.get_mut(index)
    }
    pub fn apply_tab(
        &mut self,
        command: crate::tabs::Command<'_>,
    ) -> Result<crate::tabs::Tab, &'static str> {
        use crate::tabs::Command::{New, Replace};
        let camera = if let New(Some(id)) | Replace(_, Some(id)) = command {
            self.entry(id).ok_or("Unknown project")?.camera
        } else {
            Camera::default()
        };
        self.tabs.apply(command, camera)
    }

    /// The project remembers the last movement, even when another view is selected.
    pub fn camera(&self, entry: &Entry) -> Camera {
        let tab = self.tabs.active();
        if tab.project == Some(entry.project.id()) {
            tab.camera
        } else {
            entry.camera
        }
    }

    pub fn move_camera(&mut self, id: ProjectId, camera: Camera) -> Option<Change> {
        let e = self.entry_mut(id)?;
        e.camera = camera;
        self.tabs.set_camera(id, camera);
        Some(Change::Camera(id, camera))
    }
}

impl Library {
    pub fn move_frame(&mut self, id: FrameId, origin: CanvasPoint) -> Option<Change> {
        self.entry_mut(id.project)?
            .project
            .execute(Command::Move(id, origin))
            .ok()?;
        self.entry_mut(id.project)?.generation += 1;
        Some(Change::Move(id, origin))
    }

    pub fn favorite(&mut self, id: FrameId, favorite: bool) -> Option<Change> {
        let entry = self.entry_mut(id.project)?;
        entry.project.frame(id)?;
        entry.metadata.entry(id).or_default().favorite = favorite;
        entry.generation += 1;
        Some(Change::Favorite(id, favorite))
    }

    /// ```compile_fail
    /// use hoop_core::{CanvasPoint, FrameId, library::Library};
    /// fn wrong(lib: &mut Library, frame: FrameId, point: CanvasPoint) {
    ///     lib.comment(frame, point, None, "Note", 1);
    /// }
    /// ```
    pub fn comment(
        &mut self,
        id: FrameId,
        point: FramePoint,
        area: Option<(f64, f64)>,
        text: &str,
        created: i64,
    ) -> Option<Change> {
        let iteration = self.entry(id.project)?.meta(id)?.iteration;
        self.comment_at(id, iteration, point, area, text, created)
    }

    pub fn comment_at(
        &mut self,
        id: FrameId,
        iteration: Iteration,
        point: FramePoint,
        area: Option<(f64, f64)>,
        text: &str,
        created: i64,
    ) -> Option<Change> {
        let entry = self.entry(id.project)?;
        if entry.meta(id)?.iteration != iteration
            && !entry
                .log
                .iter()
                .any(|row| row.frame == id && row.iteration == iteration)
        {
            return None;
        }
        self.users.get(&LOCAL_USER)?;
        let text = text.trim();
        let number = self.last_comment.checked_next()?;
        let entry = self.entry_mut(id.project)?;
        let (_, width, height) = entry.project.frame(id)?.bounds.geometry();
        if text.is_empty()
            || !(point.x >= 0. && point.y >= 0. && point.x <= width && point.y <= height)
        {
            return None;
        }
        if let Some((w, h)) = area
            && !(w > 0. && h > 0. && point.x + w <= width && point.y + h <= height)
        {
            return None;
        }
        let comment = Comment {
            iteration,
            id: number,
            author: Some(LOCAL_USER),
            frame: id,
            point,
            area,
            text: text.into(),
            created,
            solved: false,
        };
        let index = entry
            .comments
            .partition_point(|other| other.created <= created);
        entry.comments.insert(index, comment.clone());
        self.last_comment = number;
        Some(Change::Comment(comment))
    }

    pub fn solve(&mut self, id: CommentId, solved: bool) -> Option<Change> {
        let comment = self
            .projects
            .iter_mut()
            .flat_map(|e| &mut e.comments)
            .find(|c| c.id == id)?;
        comment.solved = solved;
        Some(Change::Solve(id, solved))
    }

    /// ```compile_fail
    /// use hoop_core::{TabId, library::Library};
    /// Library::default().delete_comment(TabId(1));
    /// ```
    pub fn delete_comment(&mut self, id: CommentId) -> Option<Change> {
        for entry in &mut self.projects {
            if let Some(index) = entry.comments.iter().position(|c| c.id == id) {
                entry.comments.remove(index);
                return Some(Change::DeleteComment(id));
            }
        }
        None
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
                    let id = FrameId {
                        project,
                        number: next,
                    };
                    next += 1;
                    let name = match name.trim() {
                        "" => alloc::format!("Variant {}", next),
                        other => other.into(),
                    };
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
        let next_commit = entry.last_commit.checked_next();
        for rev in &revisions {
            if rev.frame.id.project != project || Some(rev.log.commit) != next_commit {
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
