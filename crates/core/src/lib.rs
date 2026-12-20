//! One mutation boundary for an open project. Creation order is paint order.
#![no_std]
extern crate alloc;
pub mod tabs;
use alloc::{format, string::String, vec::Vec};
pub use hoop_canvas::{
    Bounds, Camera, CanvasPoint, InvalidGeometry, ScreenPoint, ScreenRect, Viewport,
};
pub use hoop_domain::{Frame, FrameId, ProjectId, ThreadId};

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

pub struct Project {
    id: ProjectId,
    thread: ThreadId,
    frames: Vec<Frame>,
    // Keep labels outside the densely scanned geometry buffer.
    labels: Vec<String>,
    selected: Option<FrameId>,
}

impl Project {
    #[must_use]
    pub fn new(id: ProjectId, thread: ThreadId) -> Self {
        Self {
            id,
            thread,
            frames: Vec::new(),
            labels: Vec::new(),
            selected: None,
        }
    }

    pub fn id(&self) -> ProjectId {
        self.id
    }
    pub fn thread(&self) -> ThreadId {
        self.thread
    }
    pub fn selected(&self) -> Option<FrameId> {
        self.selected
    }

    pub fn frame(&self, id: FrameId) -> Option<&Frame> {
        self.frames
            .get(usize::try_from(id.number).ok()?)
            .filter(|f| f.id == id)
    }

    pub fn frame_name(&self, id: FrameId) -> Option<&str> {
        self.frame(id)?;
        self.labels
            .get(usize::try_from(id.number).ok()?)
            .map(String::as_str)
    }

    pub fn execute(&mut self, command: Command<'_>) -> Result<FrameId, Error> {
        match command {
            Command::Create { bounds, name } => {
                // Slots are append-only. Never recycle an ID when adding deletion.
                let id = FrameId {
                    project: self.id,
                    number: self.frames.len() as u64,
                };
                let label = match name.map(str::trim).filter(|s| !s.is_empty()) {
                    Some(name) => String::from(name),
                    None => format!("Variant {}", id.number + 1),
                };
                self.labels.push(label);
                self.frames.push(Frame { id, bounds });
                Ok(id)
            }
            Command::Move(id, origin) => {
                let slot = usize::try_from(id.number).map_err(|_| Error::UnknownFrame)?;
                let frame = self
                    .frames
                    .get_mut(slot)
                    .filter(|f| f.id == id)
                    .ok_or(Error::UnknownFrame)?;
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
        let mut project = Project::new(ProjectId(1), ThreadId(3));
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
