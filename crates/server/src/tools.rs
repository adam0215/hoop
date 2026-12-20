use super::{Output, annotate::FrameImage};
use hoop_core::{
    Bounds, Camera, CanvasPoint, Frame, FrameId, ProjectId, ThreadId,
    library::{Appearance, Change, Destination, Details, Edit, Entry, LOCAL_USER, Library},
};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

pub(super) fn list() -> Vec<Value> {
    let id = json!({"type":"integer","minimum":0});
    let px = json!({"type":"integer","minimum":1,"maximum":8192});
    let num = json!({"type":"number"});
    let flag = json!({"type":"boolean"});
    let text = json!({"type":"string"});
    let edit = object(
        json!({"frame":id,"name":text,"x":num,"y":num,"width":px,"height":px,"content":text}),
        &[],
    );
    let mut tools = Vec::new();
    let mut add = |name: &str, description: &str, properties: Value, required: &[&str]| {
        tools.push(json!({"name":name,"description":description,"inputSchema":object(properties,required)}));
    };
    let project = json!({"project":id});
    let frame = json!({"project":id,"frame":id});
    let pair = &["project", "frame"];
    add(
        "list_projects",
        "List projects, thread IDs, registered user and appearance. All timestamps are Unix seconds.",
        json!({}),
        &[],
    );
    add(
        "register_user",
        "Set the local profile once on first launch.",
        json!({"name":text}),
        &["name"],
    );
    add(
        "create_project",
        "Create a project in a new local thread or supply an existing thread ID.",
        json!({"name":text,"thread":id}),
        &["name"],
    );
    add(
        "open_project",
        "Open a project in the running Hoop window, including an empty project. Preserve its camera. Returns the project ID and name after navigation succeeds.",
        project.clone(),
        &["project"],
    );
    add(
        "set_appearance",
        "Update Hoop appearance.",
        json!({"appearance":{"type":"string","enum":["system","dark","light"]}}),
        &["appearance"],
    );
    add(
        "set_camera",
        "Set the canvas top-left origin and zoom (0.0625 to 16).",
        json!({"project":id,"x":num,"y":num,"zoom":num}),
        &["project", "x", "y", "zoom"],
    );
    add(
        "list_frames",
        "Get every frame's position, size, metadata and current project camera.",
        project.clone(),
        &["project"],
    );
    add(
        "get_frame",
        "Read a frame's source, bounds and metadata.",
        frame.clone(),
        pair,
    );
    add(
        "focus_frame",
        "Open and center a frame on the desktop.",
        frame.clone(),
        pair,
    );
    add(
        "get_annotated_frame",
        "Return an inline PNG marked with numbered dots and area outlines, plus a matching numbered comments array. Coordinates are local pixels.",
        frame,
        pair,
    );
    add(
        "list_comments",
        "Read comments, optionally filtering by frame and solved status.",
        json!({"project":id,"frame":id,"solved":flag}),
        &["project"],
    );
    add(
        "add_comment",
        "Add a comment as the local user at a frame-local point. Pass both width and height for an area with top-left at x,y.",
        json!({"project":id,"frame":id,"x":num,"y":num,"width":num,"height":num,"text":text}),
        &["project", "frame", "x", "y", "text"],
    );
    add(
        "solve_comment",
        "Set solved to true to resolve or false to reopen. Use the comment ID, never its displayed number.",
        json!({"comment":id,"solved":flag}),
        &["comment", "solved"],
    );
    add(
        "delete_comment",
        "Permanently delete a comment by ID.",
        json!({"comment":id}),
        &["comment"],
    );
    add(
        "move_frame",
        "Move a frame's top-left corner without increasing its iteration.",
        json!({"project":id,"frame":id,"x":num,"y":num}),
        &["project", "frame", "x", "y"],
    );
    add(
        "set_favorite",
        "Set or clear a frame's favorite flag.",
        json!({"project":id,"frame":id,"favorite":flag}),
        &["project", "frame", "favorite"],
    );
    add(
        "list_changes",
        "List project commits with messages, frame IDs and iterations.",
        project,
        &["project"],
    );
    add(
        "commit_frames",
        "Submit one atomic batch. Omit frame to create (requires x,y,width,height), supply frame to update. Geometry uses all four fields together. Optional name and content. Content is a JS/TS function body (64 KiB max) given width,height returning a standalone SVG string. No DOM, imports or external resources. Once per affected frame, increase iteration and log message.",
        json!({"project":id,"message":text,"edits":{"type":"array","items":edit,"minItems":1,"maxItems":64}}),
        &["project", "message", "edits"],
    );
    tools
}

// Fail closed on misspelled arguments, particularly a mistyped frame ID
// which would otherwise turn an update into creation.
pub(super) fn check_arguments(params: &Value) -> Result<(), String> {
    static TOOLS: std::sync::LazyLock<Vec<Value>> = std::sync::LazyLock::new(list);
    let schema = &TOOLS
        .iter()
        .find(|t| t["name"] == params["name"])
        .ok_or("Unknown tool")?["inputSchema"];
    let args = &params["arguments"];
    check_object(args, schema)?;
    if let Some(edits) = args["edits"].as_array() {
        for edit in edits {
            check_object(edit, &schema["properties"]["edits"]["items"])?;
        }
    }
    Ok(())
}

fn check_object(v: &Value, schema: &Value) -> Result<(), String> {
    let obj = v.as_object().ok_or("Expected an object")?;
    for key in obj.keys() {
        if schema["properties"].get(key).is_none() {
            return Err(format!("Unknown argument {key}"));
        }
    }
    Ok(())
}

fn int(v: &Value, key: &str) -> Result<u64, String> {
    v[key]
        .as_u64()
        .ok_or_else(|| format!("Expected nonnegative integer {key}"))
}
fn point(v: &Value) -> Result<CanvasPoint, String> {
    Ok(CanvasPoint {
        x: v["x"].as_f64().ok_or("Missing x")?,
        y: v["y"].as_f64().ok_or("Missing y")?,
    })
}
fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .ok_or_else(|| format!("Expected string {key}"))
}
fn flag(v: &Value, key: &str) -> Result<bool, String> {
    v[key]
        .as_bool()
        .ok_or_else(|| format!("Expected boolean {key}"))
}

fn parse_edit(p: ProjectId, v: &Value) -> Result<Edit, String> {
    let bounds = if ["x", "y", "width", "height"]
        .iter()
        .any(|k| v.get(k).is_some())
    {
        // JSON Schema integers include values like 100.0 returned by get_frame.
        let dimension = |key: &str| {
            v[key]
                .as_f64()
                .filter(|n| (1.0..=8192.0).contains(n) && n.fract() == 0.)
                .ok_or_else(|| format!("Expected integer {key} from 1 to 8192"))
        };
        let w = dimension("width")?;
        let h = dimension("height")?;
        if w * h > 16_777_216. {
            return Err("Size exceeds 16 megapixels".into());
        }
        Some(Bounds::new(point(v)?, w, h).map_err(|_| "Invalid bounds")?)
    } else {
        None
    };
    let optional = |key| {
        v.get(key)
            .map(|_| string(v, key).map(str::to_owned))
            .transpose()
    };
    let name = optional("name")?;
    let content = optional("content")?;
    if content.as_ref().is_some_and(|s| s.len() > 65536) {
        return Err("Source exceeds 64 KiB".into());
    }
    if v.get("frame").is_some() {
        Ok(Edit::Update {
            id: FrameId {
                project: p,
                number: int(v, "frame")?,
            },
            name,
            content,
            bounds,
        })
    } else {
        Ok(Edit::Create {
            name: name.unwrap_or_default(),
            content: content.unwrap_or_default(),
            bounds: bounds.ok_or("Specify bounds for new frames")?,
        })
    }
}

fn describe(e: &Entry, f: &Frame) -> Value {
    let (p, w, h) = f.bounds.geometry();
    let m = e.meta(f.id);
    json!({
        "project": f.id.project.0, "frame": f.id.number, "name": e.project.frame_name(f.id),
        "x": p.x, "y": p.y, "width": w, "height": h,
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
            "number": i+1, "comment": c.id, "project": c.frame.project.0,
            "frame": c.frame.number, "name": e.project.frame_name(c.frame),
            "created": c.created, "author": c.author.and_then(|id|lib.users.get(&id)).map(|u|&u.name),
            "author_id": c.author.map(|id|id.0), "solved": c.solved, "text": c.text,
            "x": c.point.x, "y": c.point.y, "width": c.area.map(|a| a.0), "height": c.area.map(|a| a.1)
        }))
        .collect()
}

fn projects(lib: &Library) -> Value {
    let rows = lib
        .projects
        .iter()
        .map(|e| {
            json!({
                "project": e.project.id().0, "thread": e.project.thread().0, "name": e.details.name,
                "provider": format!("{:?}", e.details.provider).to_lowercase(), "created": e.details.created, "external_thread": e.details.external_thread
            })
        })
        .collect::<Vec<_>>();
    json!({
        "appearance": format!("{:?}",lib.appearance).to_lowercase(),
        "user": lib.users.get(&LOCAL_USER).map(|u| &u.name),
        "projects": rows
    })
}

pub(super) fn recover(params: &Value, lib: &Library) -> Result<Output, String> {
    let v = &params["arguments"];
    let mut out = match string(params, "name")? {
        "list_projects" => Output::from(projects(lib)),
        tool @ ("list_frames"
        | "list_changes"
        | "list_comments"
        | "get_frame"
        | "get_annotated_frame") => query(tool, v, lib, ProjectId(int(v, "project")?))?,
        _ => return Err("Saving stopped. Copy recent changes before restarting Hoop.".into()),
    };
    out.data["saving_failed"] = json!(true);
    Ok(out)
}

fn query(tool: &str, v: &Value, lib: &Library, p: ProjectId) -> Result<Output, String> {
    let e = lib.entry(p).ok_or("Unknown project")?;
    if matches!(tool, "open_project" | "focus_frame") && !lib.users.contains_key(&LOCAL_USER) {
        return Err("Register a local user before opening a project".into());
    }
    match tool {
        "open_project" => Ok(Output {
            focus: Some(Destination::Project(p)),
            ..json!({"project":p.0,"name":e.details.name,"opened":true}).into()
        }),
        "list_frames" => {
            let camera = e.camera;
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
        "list_changes" => {
            let rows=e.log.iter().map(|r|json!({
                "commit": r.commit, "iteration": r.iteration, "frame": r.frame.number,
                "name": e.project.frame_name(r.frame), "message": r.message, "created": r.created
            })).collect::<Vec<_>>();
            Ok(json!({"changes": rows}).into())
        }
        "list_comments" => {
            let frame = v.get("frame").map(|_| int(v, "frame")).transpose()?;
            let solved = v.get("solved").map(|_| flag(v, "solved")).transpose()?;
            Ok(json!({"comments": comments(lib,e,frame,solved)}).into())
        }
        "focus_frame" | "get_frame" | "get_annotated_frame" => {
            let id = FrameId {
                project: p,
                number: int(v, "frame")?,
            };
            let f = e.project.frame(id).ok_or("Unknown frame")?;
            let mut out = Output::from(describe(e, f));
            let source = e.meta(id).map(|m| m.content.as_str()).unwrap_or_default();
            if tool == "focus_frame" {
                out.focus = Some(Destination::Frame(id));
            } else if tool == "get_frame" {
                out.data["content"] = json!(source);
            } else {
                out.data["comments"] = Value::Array(comments(lib, e, Some(id.number), None));
                out.image = Some(FrameImage::new(f, source, &e.comments));
            }
            Ok(out)
        }
        _ => Err("Unknown tool".into()),
    }
}

fn edits(v: &Value, p: ProjectId) -> Result<Vec<Edit>, String> {
    let edits = v["edits"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 64)
        .ok_or("Expected 1 to 64 edits")?;
    edits.iter().map(|e| parse_edit(p, e)).collect()
}

pub(super) fn stage(v: &Value, lib: &Library) -> Result<Vec<hoop_core::library::Revision>, String> {
    let p = ProjectId(int(v, "project")?);
    let message = string(v, "message")?;
    if message.len() > 4096 {
        return Err("Commit message exceeds 4096 bytes".into());
    }
    lib.stage(p, edits(v, p)?, message, 0)
        .ok_or_else(|| "Invalid frame batch or project".into())
}

pub(super) fn run(
    params: Value,
    lib: &mut Library,
    mut save: impl FnMut(Change),
    details: impl FnOnce(String) -> Details,
) -> Result<Output, String> {
    let tool = string(&params, "name")?;
    let v = &params["arguments"];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let project = || int(v, "project").map(ProjectId);
    let frame = || {
        Ok::<_, String>(FrameId {
            project: project()?,
            number: int(v, "frame")?,
        })
    };
    let ok = json!({"ok":true});
    let change = match tool {
        "list_projects" => return Ok(projects(lib).into()),
        "register_user" => hoop_mcp::register_user(lib, string(v, "name")?),
        "create_project" => {
            let name = string(v, "name")?.trim();
            if name.is_empty() {
                return Err("Enter a name".into());
            }
            let thread = if v.get("thread").is_some() {
                lib.projects
                    .iter()
                    .filter(|e| e.details.provider == hoop_core::library::Provider::Local)
                    .map(|e| e.project.thread())
                    .find(|t| Some(t.0) == v["thread"].as_u64())
                    .ok_or("Unknown thread")?
            } else {
                ThreadId(
                    lib.projects
                        .iter()
                        .map(|e| e.project.thread().0)
                        .max()
                        .unwrap_or(0)
                        .checked_add(1)
                        .ok_or("Thread overflow")?,
                )
            };
            Some(hoop_mcp::create_project(lib, details(name.into()), thread))
        }
        "set_appearance" => {
            lib.appearance = match string(v, "appearance")? {
                "system" => Appearance::System,
                "dark" => Appearance::Dark,
                "light" => Appearance::Light,
                _ => return Err("Invalid appearance".into()),
            };
            Some(Change::Appearance(lib.appearance))
        }
        "set_camera" => {
            let zoom = v["zoom"]
                .as_f64()
                .filter(|z| (0.0625..=16.).contains(z))
                .ok_or("Invalid zoom")?;
            hoop_mcp::set_camera(
                lib,
                project()?,
                Camera::new(point(v)?, zoom).map_err(|_| "Invalid camera")?,
            )
        }
        "solve_comment" => lib.solve(int(v, "comment")?, flag(v, "solved")?),
        "delete_comment" => lib.delete_comment(int(v, "comment")?),
        "move_frame" => lib.move_frame(frame()?, point(v)?),
        "set_favorite" => lib.favorite(frame()?, flag(v, "favorite")?),
        "add_comment" => {
            let area = if v.get("width").is_some() || v.get("height").is_some() {
                Some((
                    v["width"].as_f64().ok_or("Missing width")?,
                    v["height"].as_f64().ok_or("Missing height")?,
                ))
            } else {
                None
            };
            lib.comment(frame()?, point(v)?, area, string(v, "text")?, now)
        }
        "commit_frames" => {
            let p = project()?;
            let edits = edits(v, p)?;
            let message = string(v, "message")?;
            if message.len() > 4096 {
                return Err("Commit message exceeds 4096 bytes".into());
            }
            lib.commit(p, edits, message, now)
        }
        _ => return query(tool, v, lib, project()?),
    };
    let change = change.ok_or("Rejected change: check IDs, geometry, edits and local profile")?;
    let result = match &change {
        Change::Create(id, t, _) | Change::Link(id, t, _, _) => {
            json!({"project":id.0,"thread":t.0})
        }
        Change::Comment(c) => json!({"comment":c.id}),
        Change::Commit(rows) => {
            let revisions = rows
                .iter()
                .map(|r| {
                    json!({
                        "commit":r.log.commit, "frame":r.frame.id.number,
                        "iteration":r.meta.iteration, "name":r.name
                    })
                })
                .collect::<Vec<_>>();
            json!({"revisions":revisions})
        }
        Change::Solve(..)
        | Change::DeleteComment(_)
        | Change::Favorite(..)
        | Change::Move(..)
        | Change::Register(_)
        | Change::FrameCreated(..)
        | Change::Appearance(_)
        | Change::Camera(..) => ok,
    };
    save(change);
    Ok(result.into())
}
