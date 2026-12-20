use super::{Output, annotate::FrameImage};
use hoop_core::tabs::Command as TabCommand;
use hoop_core::{
    Bounds, Camera, CanvasPoint, CommentId, Frame, FrameId, FramePoint, ProjectId, TabId,
    library::{
        Appearance, Change, Destination, Details, Edit, Entry, LOCAL_USER, Library, Provider,
        ThreadRef,
    },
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
    let thread = json!({
        "description":"External conversation, or null for an unlinked project. Use the exact ID returned by the harness. A null threadId clears the link.",
        "anyOf":[
            {"type":"null"},
            object(json!({
                "provider":{"type":"string","enum":Provider::ALL.map(Provider::key)},
                "threadId":{"type":["string","null"],"minLength":1,"maxLength":ThreadRef::MAX_LEN}
            }), &["provider", "threadId"])
        ]
    });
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
        "List projects, external thread links, registered user and appearance. All timestamps are Unix seconds.",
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
        "Create a project, optionally linked to an external thread. Omit thread for manual projects. Omit tab options to leave the window unchanged. open_in_new_tab true opens a new tab, false replaces the active one. replace_tab targets a specific tab ID.",
        json!({"name":text,"thread":thread,"open_in_new_tab":flag,"replace_tab":id}),
        &["name"],
    );
    add(
        "set_thread",
        "Link a project to an external conversation or pass null to disconnect it. Sends no message.",
        json!({"project":id,"thread":thread}),
        &["project", "thread"],
    );
    add(
        "open_project",
        "Show a project, preferring an existing tab. open_in_new_tab true forces a new tab, false replaces the active one. replace_tab targets a tab ID.",
        json!({"project":id,"open_in_new_tab":flag,"replace_tab":id}),
        &["project"],
    );
    add(
        "list_tabs",
        "List tabs in order with stable IDs, active state and project names.",
        json!({}),
        &[],
    );
    add(
        "open_tab",
        "Open a blank tab or a project in a new tab.",
        project.clone(),
        &[],
    );
    add(
        "select_tab",
        "Activate an existing tab by ID or use 0 for Projects.",
        json!({"tab":id}),
        &["tab"],
    );
    add(
        "close_tab",
        "Close a tab without deleting its project.",
        json!({"tab":id}),
        &["tab"],
    );
    add(
        "move_tab",
        "Move a tab to a zero-based position.",
        json!({"tab":id,"position":id}),
        &["tab", "position"],
    );
    add(
        "reorder_tabs",
        "Set the order using all open tab IDs exactly once.",
        json!({"tabs":{"type":"array","items":id,"uniqueItems":true}}),
        &["tabs"],
    );
    add(
        "set_appearance",
        "Update Hoop appearance.",
        json!({"appearance":{"type":"string","enum":["system","dark","light"]}}),
        &["appearance"],
    );
    add(
        "set_camera",
        "Set the origin and zoom (0.0625 to 16) for future views and the active tab if it shows this project.",
        json!({"project":id,"x":num,"y":num,"zoom":num}),
        &["project", "x", "y", "zoom"],
    );
    add(
        "list_frames",
        "Get frame positions, sizes and metadata. The camera belongs to the active tab if it shows this project, otherwise it is the project's last saved view.",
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
        "clear_selection",
        "Deselect the project's selected frame without moving the camera.",
        project.clone(),
        &["project"],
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
        "Submit one atomic batch. Omit frame to create (requires x,y,width,height), supply frame to update. Geometry uses all four fields together. Optional name and content. Content is a TSX module (64 KiB max) with a default React component, Tailwind 4 and project imports. Once per affected frame, increase iteration and log message.",
        json!({"project":id,"message":text,"edits":{"type":"array","items":edit,"minItems":1,"maxItems":64}}),
        &["project", "message", "edits"],
    );
    super::workspace::register(&mut add);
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

fn coordinates(v: &Value) -> Result<(f64, f64), String> {
    Ok((
        v["x"].as_f64().ok_or("Missing x")?,
        v["y"].as_f64().ok_or("Missing y")?,
    ))
}

fn point(v: &Value) -> Result<CanvasPoint, String> {
    let (x, y) = coordinates(v)?;
    Ok(CanvasPoint { x, y })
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
        "path":hoop_core::workspace::path(f.id),"breakpoints":m.map(|m|&m.breakpoints),
        "pinned_dependencies":m.is_some_and(|m|m.pinned),
        "favorite": m.is_some_and(|m| m.favorite),
        "created": m.map(|m| m.created), "updated": m.map(|m| m.updated),
        "iteration": m.map_or(0, |m| m.iteration.0)
    })
}

fn comments(lib: &Library, e: &Entry, frame: Option<u64>, solved: Option<bool>) -> Vec<Value> {
    e.comments.iter()
        .filter(|c| frame.is_none_or(|f| f==c.frame.number) && solved.is_none_or(|s|s==c.solved))
        .enumerate()
        .map(|(i,c)| json!({
            "iteration":c.iteration.0,"number": i+1, "comment": c.id.0, "project": c.frame.project.0,
            "frame": c.frame.number, "name": e.project.frame_name(c.frame),
            "created": c.created, "author": c.author.and_then(|id|lib.users.get(&id)).map(|u|&u.name),
            "author_id": c.author.map(|id|id.0), "solved": c.solved, "text": c.text,
            "x": c.point.x, "y": c.point.y, "width": c.area.map(|a| a.0), "height": c.area.map(|a| a.1)
        }))
        .collect()
}

fn parse_thread(value: &Value) -> Result<Option<ThreadRef>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let provider =
        Provider::from_key(string(value, "provider")?).ok_or("Unknown thread provider")?;
    if value.as_object().is_none_or(|obj| obj.len() != 2) {
        return Err("Expected only provider and threadId".into());
    }
    match value.get("threadId") {
        Some(Value::Null) => Ok(None),
        Some(Value::String(id)) => ThreadRef::new(provider, id)
            .map(Some)
            .ok_or_else(|| "Invalid external thread ID".into()),
        _ => Err("Expected threadId to be a string or null".into()),
    }
}

fn thread_json(thread: Option<&ThreadRef>) -> Value {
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

pub(super) fn recover(
    params: &Value,
    phase: &super::workspace::Phase,
    lib: &Library,
) -> Result<Output, String> {
    use super::workspace::{self, Phase};
    let v = &params["arguments"];
    let mut out = match (phase, string(params, "name")?) {
        (Phase::Read, tool) if workspace::discovery(tool) => workspace::snapshot(v, lib)?,
        (Phase::Normal, "list_projects") => Output::from(projects(lib)),
        (Phase::Normal, "list_tabs") => Output::from(tabs(lib)),
        (
            Phase::Normal,
            tool @ ("list_frames"
            | "list_changes"
            | "list_comments"
            | "get_frame"
            | "get_annotated_frame"),
        ) => query(tool, v, lib, ProjectId(int(v, "project")?))?,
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
        "list_changes" => {
            let rows=e.log.iter().map(|r|json!({
                "commit": r.commit.0, "iteration": r.iteration.0, "frame": r.frame.number,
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
            let source = e.meta(id).map(|m| m.content.as_ref()).unwrap_or_default();
            if tool == "focus_frame" {
                out.focus = Some(Destination::Frame(id));
            } else if tool == "get_frame" {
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
        _ => Err("Unknown tool".into()),
    }
}

pub(super) fn edits(v: &Value, p: ProjectId) -> Result<Vec<Edit>, String> {
    let edits = v["edits"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 64)
        .ok_or("Expected 1 to 64 edits")?;
    edits.iter().map(|e| parse_edit(p, e)).collect()
}

fn open_target(lib: &Library, v: &Value) -> Result<Option<TabId>, String> {
    if !lib.users.contains_key(&LOCAL_USER) {
        return Err("Register a local user first".into());
    }
    let new = v
        .get("open_in_new_tab")
        .map(|_| flag(v, "open_in_new_tab"))
        .transpose()?;
    let replace = v
        .get("replace_tab")
        .map(|_| int(v, "replace_tab").map(TabId))
        .transpose()?;
    if new == Some(true) && replace.is_some() {
        return Err("Cannot both create and replace a tab".into());
    }
    let target = if new == Some(false) {
        replace.or(lib.tabs.active_slot())
    } else {
        replace
    };
    lib.tabs.check_open(target)?;
    Ok(target)
}

fn tabs(lib: &Library) -> Value {
    let active = lib.tabs.active().id;
    let tabs: Vec<_> = lib
        .tabs
        .slots()
        .iter()
        .map(|t| {
            let name = t
                .project
                .and_then(|p| lib.entry(p))
                .map_or("New Tab", |e| e.details.name.as_str());
            json!({"tab":t.id.0,"project":t.project.map(|p|p.0),"name":name,"active":t.id==active,
            "hibernated":t.project.is_some_and(|p|!lib.tabs.warm(p))})
        })
        .collect();
    json!({"active_tab":active.0,"tabs":tabs})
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
    let explicit = v.get("open_in_new_tab").is_some() || v.get("replace_tab").is_some();
    let mut created_target = None;
    if matches!(
        tool,
        "list_tabs" | "open_tab" | "select_tab" | "close_tab" | "move_tab" | "reorder_tabs"
    ) {
        if !lib.users.contains_key(&LOCAL_USER) {
            return Err("Register a local user first".into());
        }
        let tab = || int(v, "tab").map(TabId);
        let ids;
        let command = match tool {
            "open_tab" => {
                let p = v.get("project").map(|_| project()).transpose()?;
                TabCommand::New(p)
            }
            "select_tab" => TabCommand::Select(tab()?),
            "close_tab" => TabCommand::Close(tab()?),
            "move_tab" => TabCommand::Move(
                tab()?,
                usize::try_from(int(v, "position")?).map_err(|_| "Invalid position")?,
            ),
            "reorder_tabs" => {
                ids = v["tabs"]
                    .as_array()
                    .ok_or("Expected tabs")?
                    .iter()
                    .map(|i| i.as_u64().map(TabId).ok_or("Expected tab ID"))
                    .collect::<Result<Vec<_>, _>>()?;
                TabCommand::Order(&ids)
            }
            _ => return Ok(tabs(lib).into()),
        };
        hoop_mcp::tab(lib, command)?;
        return Ok(tabs(lib).into());
    }
    if tool == "open_project" && explicit {
        let p = project()?;
        let target = open_target(lib, v)?;
        let name = lib.entry(p).ok_or("Unknown project")?.details.name.clone();
        let tab = hoop_mcp::tab(lib, TabCommand::open(p, target))?;
        return Ok(json!({"project":p.0,"name":name,"tab":tab.id.0,"opened":true}).into());
    }
    if let Some(result) = super::workspace::command(tool, v, lib, &mut save, now)? {
        return Ok(result);
    }
    let change = match tool {
        "list_projects" => return Ok(projects(lib).into()),
        "clear_selection" => {
            let entry = lib.entry_mut(project()?).ok_or("Unknown project")?;
            hoop_mcp::clear_selection(&mut entry.project);
            return Ok(ok.into());
        }
        "register_user" => hoop_mcp::register_user(lib, string(v, "name")?),
        "create_project" => {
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
        "set_thread" => {
            let thread = parse_thread(v.get("thread").ok_or("Missing thread")?)?;
            let id = project()?;
            if lib.entry(id).ok_or("Unknown project")?.details.thread == thread {
                return Ok(json!({"project":id.0,"thread":thread_json(thread.as_ref())}).into());
            }
            lib.link(id, thread)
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
        "solve_comment" => lib.solve(CommentId(int(v, "comment")?), flag(v, "solved")?),
        "delete_comment" => lib.delete_comment(CommentId(int(v, "comment")?)),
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
            let frame = frame()?;
            let (x, y) = coordinates(v)?;
            lib.comment(frame, FramePoint { x, y }, area, string(v, "text")?, now)
        }
        _ => return query(tool, v, lib, project()?),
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
