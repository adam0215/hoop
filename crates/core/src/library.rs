//! Shared project navigation and review state. Dates are formatted by the host.
use crate::workspace::{Activity, Files, Snapshot};
use crate::{
    Bounds, Camera, CanvasPoint, CommentId, CommitId, Frame, FrameId, FramePoint, Iteration,
    Project, ProjectId,
};
use alloc::{collections::BTreeMap, string::String, sync::Arc, vec::Vec};

pub use hoop_domain::{Appearance, Provider, ReviewPanel, Sort, UserId};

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
    pub(crate) activity: Activity,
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
    pub fn new(id: ProjectId, details: Details) -> Self {
        Self {
            project: Project::new(id),
            details,
            generation: 0,
            camera: Camera::default(),
            activity: Activity::default(),
            files: Files::new(),
            metadata: BTreeMap::new(),
            last_commit: CommitId::default(),
            log: Vec::new(),
            comments: Vec::new(),
        }
    }

    /// The UI and MCP can inspect activity, but only commands change it.
    /// ```compile_fail
    /// use hoop_core::library::Entry;
    /// fn bypass(entry: &mut Entry) { entry.activity().follow = true; }
    /// ```
    pub fn activity(&self) -> &Activity {
        &self.activity
    }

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
    Review(ProjectId, Option<ReviewPanel>),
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
        self.projects.push(Entry::new(id, details.clone()));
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

mod review;
mod revisions;
