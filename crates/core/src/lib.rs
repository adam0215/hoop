//! One mutation boundary for an open project. Creation order is paint order.
#![no_std]
extern crate alloc;
pub mod tabs;
pub mod workspace;
use alloc::{format, string::String, vec::Vec};
pub use hoop_canvas::{
    Bounds, Camera, CanvasPoint, FramePoint, InvalidGeometry, ScreenPoint, ScreenRect, Viewport,
};
pub use hoop_domain::{CommentId, CommitId, Frame, FrameId, Iteration, ProjectId, TabId};

#[derive(Debug, Clone, Copy)]
pub enum Command<'a> {
    Create {
        bounds: Bounds,
        name: Option<&'a str>,
    },
    Move(FrameId, CanvasPoint),
    Select(FrameId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    UnknownFrame,
    InvalidGeometry,
}
impl From<InvalidGeometry> for Error {
    fn from(_: InvalidGeometry) -> Self {
        Self::InvalidGeometry
    }
}

#[derive(Clone)]
pub struct Project {
    id: ProjectId,
    frames: Vec<Frame>,
    next: u64,
    // Keep labels outside the densely scanned geometry buffer.
    labels: Vec<String>,
    selected: Option<FrameId>,
}

// Both live and staged edits reserve append-only slots. IDs are never recycled.
fn allocate_frame(
    project: ProjectId,
    next: &mut u64,
    name: Option<&str>,
) -> Option<(FrameId, String)> {
    let id = FrameId {
        project,
        number: *next,
    };
    *next = next.checked_add(1)?;
    let label = match name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => String::from(name),
        None => format!("Variant {next}"),
    };
    Some((id, label))
}

impl Project {
    #[must_use]
    pub fn new(id: ProjectId) -> Self {
        Self {
            id,
            frames: Vec::new(),
            next: 0,
            labels: Vec::new(),
            selected: None,
        }
    }

    pub fn id(&self) -> ProjectId {
        self.id
    }
    pub fn clear_selection(&mut self) {
        self.selected = None;
    }

    pub fn selected(&self) -> Option<FrameId> {
        self.selected
    }

    pub fn next_number(&self) -> u64 {
        self.next
    }

    pub fn reserve_numbers(&mut self, next: u64) {
        self.next = self.next.max(next);
    }

    fn index(&self, id: FrameId) -> Option<usize> {
        if id.project != self.id {
            return None;
        }
        if let Ok(i) = usize::try_from(id.number)
            && self.frames.get(i).is_some_and(|f| f.id == id)
        {
            return Some(i);
        }
        self.frames.binary_search_by_key(&id, |f| f.id).ok()
    }
    pub fn frame(&self, id: FrameId) -> Option<&Frame> {
        self.frames.get(self.index(id)?)
    }
    pub fn frame_name(&self, id: FrameId) -> Option<&str> {
        self.labels.get(self.index(id)?).map(String::as_str)
    }

    pub fn execute(&mut self, command: Command<'_>) -> Result<FrameId, Error> {
        match command {
            Command::Create { bounds, name } => {
                let (id, label) =
                    allocate_frame(self.id, &mut self.next, name).ok_or(Error::InvalidGeometry)?;
                self.labels.push(label);
                self.frames.push(Frame { id, bounds });
                Ok(id)
            }
            Command::Move(id, origin) => {
                let slot = self.index(id).ok_or(Error::UnknownFrame)?;
                let frame = &mut self.frames[slot];
                frame.bounds = frame.bounds.moved(origin)?;
                Ok(id)
            }
            Command::Select(id) => {
                self.frame(id).ok_or(Error::UnknownFrame)?;
                self.selected = Some(id);
                Ok(id)
            }
        }
    }

    pub fn scene(&self) -> hoop_domain::Scene<'_> {
        hoop_domain::Scene(&self.frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_is_atomic_and_hits_follow_paint_order() -> Result<(), Error> {
        let mut project = Project::new(ProjectId(1));
        let p = CanvasPoint { x: 1., y: 2. };
        let create = Command::Create {
            bounds: Bounds::new(p, 30., 30.)?,
            name: None,
        };
        let first = project.execute(create)?;
        let second = project.execute(create)?;
        let foreign = FrameId {
            project: ProjectId(2),
            ..second
        };
        assert_eq!(
            project.execute(Command::Select(foreign)),
            Err(Error::UnknownFrame)
        );
        assert_eq!(
            project.execute(Command::Move(second, CanvasPoint { x: f64::NAN, ..p })),
            Err(Error::InvalidGeometry)
        );
        assert_eq!(project.scene().hit_test(p), Some(second));
        project.execute(Command::Move(second, CanvasPoint { x: 60., ..p }))?;
        assert_eq!(project.scene().hit_test(p), Some(first));
        Ok(())
    }
}

pub mod library;
