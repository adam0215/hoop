//! Identifiers are local database keys. External harness references stay separate.
#![no_std]

use hoop_canvas::{Bounds, CanvasPoint, ScreenRect, Viewport};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectId(pub u64);

/// A window slot is independent of the project it displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabId(pub u64);

/// A comment ID is unique across the local library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommentId(pub u64);

/// One published batch in a project may affect many frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitId(pub u64);

/// A version number follows a single frame, independent of project commits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Iteration(pub u64);

macro_rules! counter {
    ($name:ident) => {
        impl $name {
            pub fn checked_next(self) -> Option<Self> {
                self.0.checked_add(1).map(Self)
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

counter!(TabId);
counter!(CommentId);
counter!(CommitId);
counter!(Iteration);

/// Frame numbers are scoped to a project.
/// ```compile_fail
/// use hoop_domain::{ProjectId, UserId, FrameId};
/// let _ = FrameId { project: UserId(1), number: 2 };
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
    pub const ALL: [Self; 3] = [Self::System, Self::Dark, Self::Light];

    pub fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }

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
    ClaudeCode,
    OpenCode,
    Pi,
    Amp,
    Antigravity,
}

impl Provider {
    pub const ALL: [Self; 6] = [
        Self::Codex,
        Self::ClaudeCode,
        Self::OpenCode,
        Self::Pi,
        Self::Amp,
        Self::Antigravity,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude_code",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Amp => "amp",
            Self::Antigravity => "antigravity",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::OpenCode => "OpenCode",
            Self::Pi => "Pi",
            Self::Amp => "Amp",
            Self::Antigravity => "Antigravity",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    Name,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Newest, Self::Oldest, Self::Name];

    pub fn key(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Oldest => "oldest",
            Self::Name => "name",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewPanel {
    Comments,
    History,
}

impl ReviewPanel {
    pub const ALL: [Self; 2] = [Self::Comments, Self::History];

    pub fn key(self) -> &'static str {
        match self {
            Self::Comments => "comments",
            Self::History => "history",
        }
    }
}
