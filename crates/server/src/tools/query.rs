use crate::{
    Output,
    annotate::FrameImage,
    arguments::{flag, frame, int},
};
use hoop_core::{
    Frame, ProjectId,
    library::{Entry, LOCAL_USER, Library, ThreadRef},
};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Query {
    ListProjects,
    ListTabs,
    ListFrames,
    ListChanges,
    ListComments,
    GetFrame,
    GetAnnotatedFrame,
}

pub(super) fn describe(e: &Entry, f: &Frame) -> Value {
    let (p, w, h) = f.bounds.geometry();
    let m = e.meta(f.id);
    json!({
        "project": f.id.project.0, "frame": f.id.number, "name": e.project.frame_name(f.id),
        "x": p.x, "y": p.y, "width": w, "height": h,
        "path":hoop_core::workspace::path(f.id),"breakpoints":m.map(|m|&m.breakpoints),
        "pinned_dependencies":m.is_some_and(|m|m.pinned),
        "favorite": m.is_some_and(|m| m.favorite),
        "created": m.map(|m| m.created), "updated": m.map(|m| m.updated),
        "iteration": m.map_or(0, |m| m.iteration)
    })
}

fn comments(lib: &Library, e: &Entry, frame: Option<u64>, solved: Option<bool>) -> Vec<Value> {
    e.comments.iter()
        .filter(|c| frame.is_none_or(|f| f==c.frame.number) && solved.is_none_or(|s|s==c.solved))
        .enumerate()
        .map(|(i,c)| json!({
            "iteration":c.iteration,"number": i+1, "comment": c.id, "project": c.frame.project.0,
            "frame": c.frame.number, "name": e.project.frame_name(c.frame),
            "created": c.created, "author": c.author.and_then(|id|lib.users.get(&id)).map(|u|&u.name),
            "author_id": c.author.map(|id|id.0), "solved": c.solved, "text": c.text,
            "x": c.point.x, "y": c.point.y, "width": c.area.map(|a| a.0), "height": c.area.map(|a| a.1)
        }))
        .collect()
}

pub(super) fn thread_json(thread: Option<&ThreadRef>) -> Value {
    match thread {
        Some(t) => json!({"provider":t.provider().key(),"threadId":t.id()}),
        None => Value::Null,
    }
}

fn projects(lib: &Library) -> Value {
    let rows = lib
        .projects
        .iter()
        .map(|e| {
            json!({
                "project": e.project.id().0, "thread": thread_json(e.details.thread.as_ref()),
                "name": e.details.name, "created": e.details.created
            })
        })
        .collect::<Vec<_>>();
    json!({
        "appearance": format!("{:?}",lib.appearance).to_lowercase(),
        "user": lib.users.get(&LOCAL_USER).map(|u| &u.name),
        "projects": rows
    })
}

pub(super) fn run(tool: Query, v: &Value, lib: &Library) -> Result<Output, String> {
    let project = || {
        let p = ProjectId(int(v, "project")?);
        lib.entry(p).ok_or_else(|| String::from("Unknown project"))
    };
    match tool {
        Query::ListProjects => Ok(projects(lib).into()),
        Query::ListTabs => Ok(super::tabs::tabs(lib).into()),
        Query::ListFrames => {
            let e = project()?;
            let camera = lib.camera(e);
            let frames = e
                .project
                .scene()
                .0
                .iter()
                .map(|f| describe(e, f))
                .collect::<Vec<_>>();
            Ok(json!({
                "camera": {"x":camera.origin().x, "y":camera.origin().y, "zoom":camera.scale()},
                "frames": frames
            })
            .into())
        }
        Query::ListChanges => {
            let e = project()?;
            let rows=e.log.iter().map(|r| {
                json!({
                "commit": r.commit, "iteration": r.iteration, "frame": r.frame.number,
                "name": e.project.frame_name(r.frame), "message": r.message, "created": r.created
            })
            }).collect::<Vec<_>>();
            Ok(json!({"changes": rows}).into())
        }
        Query::ListComments => {
            let e = project()?;
            let frame = v.get("frame").map(|_| int(v, "frame")).transpose()?;
            let solved = v.get("solved").map(|_| flag(v, "solved")).transpose()?;
            Ok(json!({"comments": comments(lib,e,frame,solved)}).into())
        }
        Query::GetFrame | Query::GetAnnotatedFrame => {
            let e = project()?;
            let id = frame(v)?;
            let f = e.project.frame(id).ok_or("Unknown frame")?;
            let mut out = Output::from(describe(e, f));
            let source = e.meta(id).map(|m| m.content.as_ref()).unwrap_or_default();
            if tool == Query::GetFrame {
                out.data["content"] = json!(source);
            } else {
                out.data["comments"] = Value::Array(comments(lib, e, Some(id.number), None));
                out.image = Some(FrameImage::new(
                    f,
                    e.meta(id).ok_or("Missing source")?,
                    &e.comments,
                ));
            }
            Ok(out)
        }
    }
}
