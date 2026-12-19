//! Shared project navigation and review state. Dates are formatted by the host.
use crate::{Camera, CanvasPoint, FrameId, Project, ProjectId, ThreadId};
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

pub struct Comment {
    pub author: Option<UserId>,
    pub frame: FrameId,
    pub point: CanvasPoint,
    pub text: String,
}

pub struct Entry {
    pub project: Project,
    pub details: Details,
    pub camera: Camera,
    pub comments: Vec<Comment>,
}

#[derive(Default)]
pub struct Library {
    pub users: BTreeMap<UserId, User>,
    pub projects: Vec<Entry>,
    pub appearance: Appearance,
}

#[derive(Debug)]
pub enum Change {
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
    pub fn move_camera(&mut self, id: ProjectId, camera: Camera) -> Option<Change> {
        let e = self.projects.iter_mut().find(|e| e.project.id() == id)?;
        e.camera = camera;
        Some(Change::Camera(id, camera))
    }
}
