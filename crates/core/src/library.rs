//! Shared project navigation and review state. Dates are formatted by the host.
use crate::{Camera, CanvasPoint, FrameId, Project, ProjectId, ThreadId};
use alloc::{string::String, vec::Vec};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}
impl Appearance {
    pub fn dark(self, system: bool) -> bool {
        match self {
            Self::System => system,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Codex,
    Claude,
    Local,
}

#[derive(Clone, Debug)]
pub struct Details {
    pub name: String,
    pub provider: Provider,
    pub external_thread: String,
    pub created: i64,
    pub date: String,
}

pub struct Comment {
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
    pub projects: Vec<Entry>,
    pub appearance: Appearance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    Name,
}

#[derive(Debug)]
pub enum Change {
    Appearance(Appearance),
    Camera(ProjectId, Camera),
    Create(ProjectId, ThreadId, Details),
}

impl Library {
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
