//! Transport-independent tool handlers. The host resolves the open project.
#![no_std]
use hoop_core::{Bounds, CanvasPoint, Command, Error, FrameId, Project};

#[derive(Clone, Copy, Debug)]
pub enum Tool {
    CreateFrame {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    MoveFrame {
        id: FrameId,
        x: f64,
        y: f64,
    },
    SelectFrame {
        id: FrameId,
    },
}

pub fn dispatch(project: &mut Project, tool: Tool) -> Result<FrameId, Error> {
    let command = match tool {
        Tool::CreateFrame {
            x,
            y,
            width,
            height,
        } => Command::Create(Bounds::new(CanvasPoint { x, y }, width, height)?),
        Tool::MoveFrame { id, x, y } => Command::Move(id, CanvasPoint { x, y }),
        Tool::SelectFrame { id } => Command::Select(id),
    };
    project.execute(command)
}

pub use hoop_core::library::{Appearance, Change, Details, Library, Sort};
use hoop_core::{Camera, ProjectId, ThreadId};

pub fn create_project(library: &mut Library, details: Details, thread: ThreadId) -> Change {
    library.add(details, thread)
}
pub fn set_camera(library: &mut Library, id: ProjectId, camera: Camera) -> Option<Change> {
    library.move_camera(id, camera)
}

pub fn register_user(library: &mut Library, name: &str) -> Option<Change> {
    library.register(name)
}
