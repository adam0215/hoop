//! Identifiers are local database keys. External harness references stay separate.
#![no_std]

use hoop_canvas::{Bounds, CanvasPoint, ScreenRect, Viewport};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectId(pub u64);

/// Frame numbers are scoped to a project.
/// ```compile_fail
/// use hoop_domain::{ProjectId, ThreadId, FrameId};
/// let _ = FrameId { project: ThreadId(1), number: 2 };
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FrameId {
    pub project: ProjectId,
    pub number: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub id: FrameId,
    pub bounds: Bounds,
}

/// Borrow the scene in paint order. No allocation, locks, or I/O.
pub struct Scene<'a>(pub &'a [Frame]);

impl<'a> Scene<'a> {
    pub fn visible(self, viewport: Viewport) -> impl Iterator<Item = (FrameId, ScreenRect)> + 'a {
        self.0
            .iter()
            .filter_map(move |f| Some((f.id, viewport.project(f.bounds)?)))
    }

    pub fn hit_test(self, point: CanvasPoint) -> Option<FrameId> {
        self.0
            .iter()
            .rev()
            .find(|f| f.bounds.contains(point))
            .map(|f| f.id)
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    Name,
}
