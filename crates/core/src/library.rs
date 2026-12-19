//! Shared project navigation and review state. Dates are formatted by the host.
use crate::{Bounds, Camera, CanvasPoint, Command, Frame, FrameId, Project, ProjectId, ThreadId};
use alloc::{collections::BTreeMap, string::String, vec::Vec};

pub use hoop_domain::{Appearance, Provider, Sort, UserId};
#[derive(Clone, Debug)]
pub struct Details {
    pub name: String,
    pub provider: Provider,
    pub external_thread: String,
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
    pub id: u64,
    pub created: i64,
    pub solved: bool,
    /// Optional rectangle extent. Both point (top-left) and extent are frame-local pixels.
    pub area: Option<(f64, f64)>,
    pub author: Option<UserId>,
    pub frame: FrameId,
    pub point: CanvasPoint,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub favorite: bool,
    pub created: i64,
    pub updated: i64,
    pub iteration: u64,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Log {
    pub frame: FrameId,
    pub created: i64,
    pub iteration: u64,
    pub message: String,
    /// Commit numbers are local to the project.
    pub commit: u64,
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
}

pub struct Entry {
    pub metadata: BTreeMap<FrameId, Metadata>,
    pub log: Vec<Log>,
    pub project: Project,
    pub details: Details,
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
    /// Retain the high-water mark after deletion. Stale tool calls must never
    /// be able to delete a new comment by reusing an old ID.
    pub last_comment: u64,
    pub users: BTreeMap<UserId, User>,
    pub projects: Vec<Entry>,
    pub appearance: Appearance,
}

#[derive(Debug)]
pub enum Change {
    Comment(Comment),
    Solve(u64, bool),
    DeleteComment(u64),
    Favorite(FrameId, bool),
    Move(FrameId, CanvasPoint),
    Commit(Vec<Revision>),
    Register(String),
    FrameCreated(crate::Frame, String),
    Appearance(Appearance),
    Camera(ProjectId, Camera),
    Create(ProjectId, ThreadId, Details),
}

impl Library {
    pub fn register(&mut self, name: &str) -> Option<Change> {
        if self.users.contains_key(&LOCAL_USER) {
            return None;
        }
        let user = User::new(name)?;
        let change = Change::Register(user.name.clone());
        self.users.insert(LOCAL_USER, user);
        Some(change)
    }

    pub fn search(&self, query: &str, sort: Sort) -> Vec<&Entry> {
        let q = query.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .projects
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.details.name.to_lowercase().contains(&q)
                    || e.details.external_thread.to_lowercase().contains(&q)
            })
            .collect();
        match sort {
            Sort::Newest => {
                rows.sort_by_key(|e| core::cmp::Reverse((e.details.created, e.project.id())))
            }
            Sort::Oldest => rows.sort_by_key(|e| (e.details.created, e.project.id())),
            Sort::Name => rows.sort_by_cached_key(|e| e.details.name.to_lowercase()),
        }
        rows
    }

    pub fn add(&mut self, details: Details, thread: ThreadId) -> Change {
        let id = ProjectId(
            self.projects
                .iter()
                .map(|e| e.project.id().0)
                .max()
                .unwrap_or(0)
                + 1,
        );
        self.projects.push(Entry {
            metadata: BTreeMap::new(),
            log: Vec::new(),
            project: Project::new(id, thread),
            details: details.clone(),
            camera: Camera::default(),
            comments: Vec::new(),
        });
        Change::Create(id, thread, details)
    }

    pub fn entry(&self, id: ProjectId) -> Option<&Entry> {
        self.projects.iter().find(|e| e.project.id() == id)
    }
    pub fn entry_mut(&mut self, id: ProjectId) -> Option<&mut Entry> {
        self.projects.iter_mut().find(|e| e.project.id() == id)
    }
    pub fn move_camera(&mut self, id: ProjectId, camera: Camera) -> Option<Change> {
        let e = self.entry_mut(id)?;
        e.camera = camera;
        Some(Change::Camera(id, camera))
    }
}

impl Library {
    pub fn move_frame(&mut self, id: FrameId, origin: CanvasPoint) -> Option<Change> {
        self.entry_mut(id.project)?
            .project
            .execute(Command::Move(id, origin))
            .ok()?;
        Some(Change::Move(id, origin))
    }

    pub fn favorite(&mut self, id: FrameId, favorite: bool) -> Option<Change> {
        let entry = self.entry_mut(id.project)?;
        entry.project.frame(id)?;
        entry.metadata.entry(id).or_default().favorite = favorite;
        Some(Change::Favorite(id, favorite))
    }

    pub fn comment(
        &mut self,
        id: FrameId,
        point: CanvasPoint,
        area: Option<(f64, f64)>,
        text: &str,
        created: i64,
    ) -> Option<Change> {
        self.users.get(&LOCAL_USER)?;
        let text = text.trim();
        let number = self.last_comment.checked_add(1)?;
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

    pub fn solve(&mut self, id: u64, solved: bool) -> Option<Change> {
        let comment = self
            .projects
            .iter_mut()
            .flat_map(|e| &mut e.comments)
            .find(|c| c.id == id)?;
        comment.solved = solved;
        Some(Change::Solve(id, solved))
    }

    pub fn delete_comment(&mut self, id: u64) -> Option<Change> {
        for entry in &mut self.projects {
            if let Some(index) = entry.comments.iter().position(|c| c.id == id) {
                entry.comments.remove(index);
                return Some(Change::DeleteComment(id));
            }
        }
        None
    }
}
