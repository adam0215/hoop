//! Transport-independent tool handlers. The host resolves the open project.
#![no_std]
use hoop_core::{Bounds, CanvasPoint, Command, Error, FrameId, Project};

pub fn clear_selection(project: &mut Project) {
    project.clear_selection();
}

#[derive(Clone, Copy, Debug)]
pub enum Tool<'a> {
    CreateFrame {
        /// Prefer a short description of the design direction.
        name: Option<&'a str>,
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

/// Run against an in-memory project, for previews and tests.
pub fn dispatch(project: &mut Project, tool: Tool<'_>) -> Result<FrameId, Error> {
    dispatch_with_save(project, tool, |_| {})
}

/// Hosts pass the same change sink used by the desktop writer.
pub fn dispatch_with_save(
    project: &mut Project,
    tool: Tool<'_>,
    mut save: impl FnMut(Change),
) -> Result<FrameId, Error> {
    let command = match tool {
        Tool::CreateFrame {
            name,
            x,
            y,
            width,
            height,
        } => Command::Create {
            bounds: Bounds::new(CanvasPoint { x, y }, width, height)?,
            name,
        },
        Tool::MoveFrame { id, x, y } => Command::Move(id, CanvasPoint { x, y }),
        Tool::SelectFrame { id } => Command::Select(id),
    };
    let id = project.execute(command)?;
    if matches!(command, Command::Create { .. }) {
        let frame = *project.frame(id).ok_or(Error::UnknownFrame)?;
        let name = project.frame_name(id).ok_or(Error::UnknownFrame)?;
        save(Change::FrameCreated(frame, name.into()));
    } else if let Command::Move(id, origin) = command {
        save(Change::Move(id, origin));
    }
    Ok(id)
}

pub use hoop_core::library::{Appearance, Change, Details, Library, Sort};
use hoop_core::{Camera, ProjectId, TabId};

pub fn create_project(library: &mut Library, details: Details) -> Change {
    library.add(details)
}
pub fn set_camera(library: &mut Library, id: ProjectId, camera: Camera) -> Option<Change> {
    library.move_camera(id, camera)
}

pub fn register_user(library: &mut Library, name: &str) -> Option<Change> {
    library.register(name)
}

/// Validate navigation before allocating a project or saving any changes.
pub fn open_target(
    lib: &Library,
    new: Option<bool>,
    replace: Option<TabId>,
) -> Result<Option<TabId>, &'static str> {
    require_profile(lib)?;
    if new == Some(true) && replace.is_some() {
        return Err("Cannot both create and replace a tab");
    }
    let target = if new == Some(false) {
        replace.or(lib.tabs.active_slot())
    } else {
        replace
    };
    lib.tabs.check_open(target)?;
    Ok(target)
}

fn require_profile(library: &Library) -> Result<(), &'static str> {
    library
        .users
        .contains_key(&hoop_core::library::LOCAL_USER)
        .then_some(())
        .ok_or("Register a local user first")
}

/// Resolve external project IDs before sending a tab command to the window.
pub fn tab(
    library: &mut Library,
    command: hoop_core::tabs::Command<'_>,
) -> Result<hoop_core::tabs::Tab, &'static str> {
    require_profile(library)?;
    library.apply_tab(command)
}
