//! Commands applied to the live library. Workspace edits cannot enter this path.
mod canvas;
mod query;
mod tabs;

use crate::{
    Output,
    arguments::{coordinates, flag, frame, int, parse_thread, point, string},
    workspace::Phase,
};
use hoop_core::{
    Camera, CommentId, FramePoint, Iteration, ProjectId,
    library::{Appearance, Change, Destination, Details, LOCAL_USER, Library, ReviewPanel},
    tabs::Command as TabCommand,
};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

use query::thread_json;
use tabs::open_target;
pub(crate) use {canvas::Canvas, query::Query, tabs::Tab};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    RegisterUser,
    CreateProject,
    SetThread,
    OpenProject,
    SetAppearance,
    SetCamera,
    FocusFrame,
    SelectFrame,
    SetReviewPanel,
    ClearSelection,
    AddComment,
    SolveComment,
    DeleteComment,
    MoveFrame,
    SetFavorite,
    Query(Query),
    Tab(Tab),
    Canvas(Canvas),
}

pub(super) fn recover(phase: &Phase, lib: &Library) -> Result<Output, String> {
    let mut out = match phase {
        Phase::Discover(scope) => crate::workspace::snapshot(*scope, lib)?,
        Phase::Normal(Action::Query(query), v) => query::run(*query, v, lib)?,
        Phase::Normal(..) | Phase::Read(_) | Phase::Publish(_) => {
            return Err("Saving stopped. Copy recent changes before restarting Hoop.".into());
        }
    };
    out.data["saving_failed"] = json!(true);
    Ok(out)
}

pub(super) fn run(
    tool: Action,
    v: &Value,
    lib: &mut Library,
    mut save: impl FnMut(Change),
    details: impl FnOnce(String) -> Details,
) -> Result<Output, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let project = || int(v, "project").map(ProjectId);
    let ok = json!({"ok":true});
    let explicit = v.get("open_in_new_tab").is_some() || v.get("replace_tab").is_some();
    let mut created_target = None;
    let change = match tool {
        Action::Query(query) => {
            if query == Query::ListTabs && !lib.users.contains_key(&LOCAL_USER) {
                return Err("Register a local user first".into());
            }
            return query::run(query, v, lib);
        }
        Action::Canvas(canvas) => return canvas::run(canvas, v, lib, &mut save, now),
        Action::Tab(tab) => return tabs::run(tab, v, lib),
        Action::OpenProject | Action::FocusFrame | Action::SetReviewPanel
            if !lib.users.contains_key(&LOCAL_USER) =>
        {
            return Err("Register a local user before opening a project".into());
        }
        Action::OpenProject => {
            let p = project()?;
            let name = &lib.entry(p).ok_or("Unknown project")?.details.name;
            if explicit {
                let target = open_target(lib, v)?;
                let name = name.clone();
                let tab = hoop_mcp::tab(lib, TabCommand::open(p, target))?;
                return Ok(json!({"project":p.0,"name":name,"tab":tab.id.0,"opened":true}).into());
            }
            return Ok(Output {
                focus: Some(Destination::Project(p)),
                ..json!({"project":p.0,"name":name,"opened":true}).into()
            });
        }
        Action::FocusFrame => {
            let id = frame(v)?;
            let e = lib.entry(id.project).ok_or("Unknown project")?;
            let f = e.project.frame(id).ok_or("Unknown frame")?;
            return Ok(Output {
                focus: Some(Destination::Frame(id)),
                ..query::describe(e, f).into()
            });
        }
        Action::SetReviewPanel => {
            let p = project()?;
            lib.entry(p).ok_or("Unknown project")?;
            let panel = if v["panel"].is_null() {
                None
            } else {
                let key = string(v, "panel")?;
                Some(
                    ReviewPanel::ALL
                        .into_iter()
                        .find(|panel| panel.key() == key)
                        .ok_or("Unknown panel")?,
                )
            };
            return Ok(Output {
                focus: Some(Destination::Review(p, panel)),
                ..json!({"project":p.0,"panel":v["panel"]}).into()
            });
        }
        Action::SelectFrame => {
            let id = frame(v)?;
            let entry = lib.entry_mut(id.project).ok_or("Unknown project")?;
            hoop_mcp::dispatch(&mut entry.project, hoop_mcp::Tool::SelectFrame { id })
                .map_err(|_| "Unknown frame")?;
            return Ok(json!({"selected_frame":id.number}).into());
        }
        Action::ClearSelection => {
            let entry = lib.entry_mut(project()?).ok_or("Unknown project")?;
            hoop_mcp::clear_selection(&mut entry.project);
            return Ok(ok.into());
        }
        Action::RegisterUser => hoop_mcp::register_user(lib, string(v, "name")?),
        Action::CreateProject => {
            let name = string(v, "name")?.trim();
            if name.is_empty() {
                return Err("Enter a name".into());
            }
            let thread = parse_thread(&v["thread"])?;
            // Validate before allocating an ID or writing anything.
            if explicit {
                created_target = Some(open_target(lib, v)?);
            }
            let mut project = details(name.into());
            project.thread = thread;
            Some(hoop_mcp::create_project(lib, project))
        }
        Action::SetThread => {
            let thread = parse_thread(v.get("thread").ok_or("Missing thread")?)?;
            let id = project()?;
            if lib.entry(id).ok_or("Unknown project")?.details.thread == thread {
                return Ok(json!({"project":id.0,"thread":thread_json(thread.as_ref())}).into());
            }
            lib.link(id, thread)
        }
        Action::SetAppearance => {
            let appearance =
                Appearance::from_key(string(v, "appearance")?).ok_or("Invalid appearance")?;
            Some(lib.set_appearance(appearance))
        }
        Action::SetCamera => {
            let zoom = v["zoom"]
                .as_f64()
                .filter(|z| (Camera::MIN_ZOOM..=Camera::MAX_ZOOM).contains(z))
                .ok_or("Invalid zoom")?;
            hoop_mcp::set_camera(
                lib,
                project()?,
                Camera::new(point(v)?, zoom).map_err(|_| "Invalid camera")?,
            )
        }
        Action::SolveComment => lib.solve(CommentId(int(v, "comment")?), flag(v, "solved")?),
        Action::DeleteComment => lib.delete_comment(CommentId(int(v, "comment")?)),
        Action::MoveFrame => lib.move_frame(frame(v)?, point(v)?),
        Action::SetFavorite => lib.favorite(frame(v)?, flag(v, "favorite")?),
        Action::AddComment => {
            let area = if v.get("width").is_some() || v.get("height").is_some() {
                Some((
                    v["width"].as_f64().ok_or("Missing width")?,
                    v["height"].as_f64().ok_or("Missing height")?,
                ))
            } else {
                None
            };
            let id = frame(v)?;
            let (x, y) = coordinates(v)?;
            let point = FramePoint { x, y };
            let text = string(v, "text")?;
            if v.get("iteration").is_some() {
                lib.comment_on_version(id, Iteration(int(v, "iteration")?), point, area, text, now)
            } else {
                lib.comment(id, point, area, text, now)
            }
        }
    };
    let change = change.ok_or("Rejected change: check IDs, geometry, edits and local profile")?;
    let result = match &change {
        Change::Link(id, thread) => json!({"project":id.0,"thread":thread_json(thread.as_ref())}),
        Change::Create(id, d) => {
            let thread = thread_json(d.thread.as_ref());
            if let Some(target) = created_target {
                let tab = hoop_mcp::tab(lib, TabCommand::open(*id, target))?;
                json!({"project":id.0,"thread":thread,"opened":true,"tab":tab.id.0})
            } else {
                json!({"project":id.0,"thread":thread})
            }
        }
        Change::Comment(c) => json!({"comment":c.id.0}),
        Change::Commit(rows) | Change::Workspace(_, _, rows) => {
            let revisions = rows
                .iter()
                .map(|r| {
                    json!({
                        "commit":r.log.commit.0, "frame":r.frame.id.number,
                        "iteration":r.meta.iteration.0, "name":r.name
                    })
                })
                .collect::<Vec<_>>();
            json!({"revisions":revisions})
        }
        Change::DeleteFrame(_)
        | Change::Layout(..)
        | Change::Solve(..)
        | Change::DeleteComment(_)
        | Change::Favorite(..)
        | Change::Move(..)
        | Change::Register(_)
        | Change::FrameCreated(..)
        | Change::Appearance(_)
        | Change::Tabs(_)
        | Change::Camera(..) => ok,
    };
    save(change);
    Ok(result.into())
}
