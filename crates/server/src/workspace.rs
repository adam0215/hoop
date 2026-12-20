//! Take a short immutable snapshot on the UI thread, then validate the project,
//! calculate impact and render only affected frames on the serial MCP worker.
use super::{Output, Request, dispatch, tools};
use base64::{Engine, engine::general_purpose::STANDARD};
use hoop_core::{
    FrameId, ProjectId,
    library::{Change, Destination, Edit, Entry, Library, Revision},
    workspace::{EMPTY, Files, path, valid_points},
};
use hoop_runtime::Renderer;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub enum Phase {
    Normal,
    Read,
    Publish(Box<Batch>),
}
pub struct Batch {
    project: ProjectId,
    generation: u64,
    files: Files,
    revisions: Vec<Revision>,
    result: Value,
}
impl Batch {
    pub fn publish(
        self,
        lib: &mut Library,
        mut save: impl FnMut(Change),
    ) -> Result<Output, String> {
        let id = self.project;
        if lib
            .entry(id)
            .is_none_or(|e| e.generation != self.generation)
        {
            return Err(
                "Project changed during validation. Read the current project and retry.".into(),
            );
        }
        let change = lib
            .publish(id, self.revisions, Some(self.files))
            .ok_or("Project changed")?;
        save(change);
        Ok(self.result.into())
    }
}
fn number(v: &Value, key: &str) -> Result<u64, String> {
    v[key]
        .as_u64()
        .ok_or_else(|| format!("Expected integer {key}"))
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .ok_or_else(|| format!("Expected string {key}"))
}
fn frame(v: &Value) -> Result<FrameId, String> {
    Ok(FrameId {
        project: ProjectId(number(v, "project")?),
        number: number(v, "frame")?,
    })
}
fn points(v: &Value) -> Result<Vec<u32>, String> {
    serde_json::from_value(v.clone()).map_err(|_| "Expected up to three pixel widths".into())
}

pub fn register(add: &mut impl FnMut(&str, &str, Value, &[&str])) {
    let id = json!({"type":"integer","minimum":0});
    let string = json!({"type":"string"});
    let flag = json!({"type":"boolean"});
    let widths = json!({"type":"array","maxItems":3,"uniqueItems":true,"items":{"type":"integer","minimum":1,"maximum":8192}});
    let project = json!({"project":id});
    let target = json!({"project":id,"frame":id});
    for (name, description) in [
        (
            "get_project_context",
            "Discover TSX frame paths, components, modes, tokens, files, usage and project instructions.",
        ),
        (
            "list_modules",
            "List virtual paths, exports and direct imports.",
        ),
        (
            "list_components",
            "List main components, their default parameters and usages.",
        ),
        (
            "list_instances",
            "List component instance IDs and local overrides.",
        ),
        (
            "list_tokens",
            "List token collections and modes with definitions.",
        ),
        ("list_assets", "List local image and font assets."),
        (
            "get_activity",
            "Read current activity, follow and canvas UI state.",
        ),
        ("jump_to_latest", "Show the most recently changed frame."),
    ] {
        add(name, description, project.clone(), &["project"])
    }
    for (name, description) in [
        (
            "get_module",
            "Read one TSX module, asset data URL, DESIGN.md or archived source.",
        ),
        (
            "get_component",
            "Read a component module, its declarations and usages.",
        ),
        (
            "get_dependencies",
            "List direct imports and transitive dependencies for a virtual path.",
        ),
        (
            "get_usages",
            "List all transitive consumers of a virtual path.",
        ),
    ] {
        add(
            name,
            description,
            json!({"project":id,"path":string}),
            &["project", "path"],
        )
    }
    for name in ["commit_changes", "preview_changes"] {
        add(
            name,
            if name == "commit_changes" {
                "Atomically publish TSX edits and files. files maps virtual paths to text, data URLs or null to remove. Frames use edits. Existing frames may also be updated by path."
            } else {
                "Validate the same batch and return impact and up to four rendered images without saving."
            },
            json!({"project":id,"message":string,"files":{"type":"object","additionalProperties":{"type":["string","null"]}},
              "edits":{"type":"array","maxItems":64,"items":{"type":"object","additionalProperties":false,"properties":{"frame":id,"x":{"type":"number"},"y":{"type":"number"},"width":id,"height":id,"name":string,"content":string,"breakpoints":widths}}}}),
            &["project", "message"],
        )
    }
    add(
        "edit_instance",
        "Change one literal instanceId. override replaces local overrides, reset removes all, detach forks its module closure.",
        json!({"project":id,"frame":id,"instance":string,"action":{"enum":["override","reset","detach"]},"values":{"type":"object"},"message":string}),
        &["project", "frame", "instance", "action"],
    );
    add(
        "set_working_frame",
        "Signal work on a frame. Renew every 90 seconds and ALWAYS send frame:null when finished or cancelled. Expires after 120 seconds.",
        json!({"project":id,"frame":{"type":["integer","null"]}}),
        &["project", "frame"],
    );
    for name in ["follow_agent", "set_canvas_ui"] {
        add(
            name,
            "Set enabled for this project in the current window.",
            json!({"project":id,"enabled":flag}),
            &["project", "enabled"],
        )
    }
    add(
        "set_breakpoints",
        "Define zero to three CSS viewport widths. Optionally select width.",
        json!({"project":id,"frame":id,"breakpoints":widths,"width":id}),
        &["project", "frame", "breakpoints"],
    );
    add(
        "select_breakpoint",
        "Switch to a declared width, maintaining surrounding frame gaps.",
        json!({"project":id,"frame":id,"width":id}),
        &["project", "frame", "width"],
    );
    add(
        "delete_frame",
        "Delete the frame, its comments and history.",
        target.clone(),
        &["project", "frame"],
    );
    add(
        "list_versions",
        "List versions of a single frame.",
        target,
        &["project", "frame"],
    );
    for name in ["restore_version", "duplicate_version", "preview_version"] {
        add(
            name,
            "Use the saved design and dependency versions. Restore appends a version. Duplicate starts at v1.",
            json!({"project":id,"frame":id,"iteration":id}),
            &["project", "frame", "iteration"],
        )
    }
}

pub fn handles(params: &Value) -> bool {
    matches!(
        params["name"].as_str(),
        Some(
            "commit_frames"
                | "commit_changes"
                | "preview_changes"
                | "edit_instance"
                | "preview_version"
                | "get_project_context"
                | "list_modules"
                | "list_components"
                | "list_tokens"
                | "list_assets"
                | "list_instances"
                | "get_module"
                | "get_component"
                | "get_dependencies"
                | "get_usages"
        )
    )
}
pub fn snapshot(v: &Value, lib: &Library) -> Result<Output, String> {
    let e = lib
        .entry(ProjectId(number(v, "project")?))
        .ok_or("Unknown project")?;
    let draft = Library {
        projects: vec![Entry {
            files: e.files.clone(),
            generation: e.generation,
            activity: Default::default(),
            project: e.project.clone(),
            metadata: e.metadata.clone(),
            details: e.details.clone(),
            camera: e.camera,
            comments: Vec::new(),
            log: if v.get("iteration").is_some() {
                e.log.clone()
            } else {
                e.log.last().cloned().into_iter().collect()
            },
        }],
        ..Default::default()
    };
    Ok(Output {
        draft: Some(Box::new(draft)),
        ..Value::Null.into()
    })
}
fn graph(renderer: &Renderer, files: &Files) -> Result<Value, String> {
    let sources: BTreeMap<_, _> = files
        .iter()
        .filter(|(k, _)| !k.starts_with("legacy/"))
        .map(|(k, s)| (k, s.as_ref()))
        .collect();
    renderer.request(&json!({"op":"inspect","files":sources}))
}
fn discover(tool: &str, v: &Value, e: &Entry, files: &Files, g: &Value) -> Result<Value, String> {
    if matches!(
        tool,
        "get_module" | "get_component" | "get_dependencies" | "get_usages"
    ) {
        let p = text(v, "path")?;
        let source = files.get(p).ok_or("Unknown file")?;
        return Ok(match tool {
            "get_usages" => json!({"usages":g[p]["usages"]}),
            "get_dependencies" => {
                json!({"imports":g[p]["imports"],"dependencies":g[p]["dependencies"]})
            }
            _ => json!({"path":p,"content":source.as_ref(),"metadata":g[p]}),
        });
    }
    let mut list = Vec::new();
    for (p, node) in g.as_object().ok_or("Invalid graph")? {
        match tool{
            "list_assets"=>if p.starts_with("assets/"){list.push(json!({"path":p,"usages":node["usages"]}))},
            "list_instances"=>for instance in node["instances"].as_array().into_iter().flatten(){list.push(json!({"path":p,"instance":instance}))},
            "list_tokens"|"list_components"=>for decl in node["declarations"].as_array().into_iter().flatten(){
                let kind=decl["kind"].as_str().unwrap_or_default();
                if (tool=="list_tokens" && matches!(kind,"tokens"|"modes"))||(tool=="list_components"&&kind=="component"){
                    list.push(json!({"path":p,"declaration":decl,"usages":node["usages"]}))
                }
            },
            _=>list.push(json!({"path":p,"imports":node["imports"],"exports":node["declarations"],"instances":node["instances"].as_array().map(Vec::len),"uses":node["usages"].as_array().map(Vec::len)}))
        }
    }
    Ok(
        json!({"project":e.project.id().0,"name":e.details.name,"items":list,"instructions":if tool=="get_project_context"{files.get("DESIGN.md").map(|s|s.as_ref())}else{None}}),
    )
}
fn image(preview: &hoop_runtime::Preview) -> Value {
    json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(&preview.png)})
}
pub fn process(
    params: Value,
    lib: Library,
    r: &Renderer,
    send: &impl Fn(Request),
    images: &mut Vec<Value>,
) -> Result<Output, String> {
    let tool = text(&params, "name")?;
    let v = &params["arguments"];
    let e = &lib.projects[0];
    let project = e.project.id();
    if tool == "preview_version" {
        let id = frame(v)?;
        let version = e
            .version(id, number(v, "iteration")?)
            .ok_or("No saved source for this version")?;
        let (_, w, h) = version.bounds.geometry();
        let m = &version.meta;
        let doc = hoop_runtime::document(id.number, &m.content, &m.dependencies);
        images.push(image(&*r.web(
            doc,
            w as u32,
            h as u32,
            (w as u32, h as u32),
        )?));
        return Ok(json!({"iteration":m.iteration,"name":version.name}).into());
    }
    let mut files = e.files.clone();
    for (id, m) in &e.metadata {
        files.insert(
            path(*id),
            if m.content.is_empty() {
                EMPTY.into()
            } else {
                m.content.clone()
            },
        );
    }
    if !matches!(
        tool,
        "commit_changes" | "preview_changes" | "commit_frames" | "edit_instance"
    ) {
        return Ok(discover(tool, v, e, &files, &graph(r, &files)?)?.into());
    }
    let message = if tool == "edit_instance" {
        v["message"].as_str().unwrap_or("Edit instance")
    } else {
        text(v, "message")?
    };
    if message.len() > 4096 {
        return Err("Commit message exceeds 4096 bytes".into());
    }
    let mut edits = if v.get("edits").is_some() {
        tools::edits(v, project)?
    } else {
        Vec::new()
    };
    if tool == "commit_frames" && edits.is_empty() {
        return Err("Expected edits".into());
    }
    let changes = if tool == "edit_instance" {
        let id = frame(v)?;
        let m = e.meta(id).ok_or("Unknown frame")?;
        let mut req = hoop_runtime::document(id.number, &m.content, &m.dependencies);
        req["op"] = json!("edit");
        req["action"] = v["action"].clone();
        req["id"] = v["instance"].clone();
        req["values"] = v["values"].clone();
        r.request(&req)?
    } else {
        v.get("files").cloned().unwrap_or_else(|| json!({}))
    };
    let mut changed = BTreeSet::new();
    for (p, source) in changes.as_object().ok_or("Expected files object")? {
        if p.starts_with("legacy/") {
            return Err("Legacy archives are read-only".into());
        }
        if p.starts_with("frames/") {
            let id = e
                .metadata
                .keys()
                .find(|id| path(**id) == *p)
                .ok_or("Use edits to create a frame or delete_frame to remove it")?;
            edits.push(Edit::Update {
                id: *id,
                name: None,
                bounds: None,
                content: Some(source.as_str().ok_or("Expected TSX")?.into()),
            });
        } else {
            if source.is_null() {
                files.remove(p).ok_or("Unknown file")?;
            } else {
                files.insert(
                    p.clone(),
                    source.as_str().ok_or("Expected file text")?.into(),
                );
            }
            if files.get(p) != e.files.get(p) {
                changed.insert(p.as_str());
            }
        }
    }
    let mut widths = BTreeMap::new();
    let mut next = e.project.next_number();
    for edit in v["edits"].as_array().into_iter().flatten() {
        let n = edit["frame"].as_u64().unwrap_or_else(|| {
            next += 1;
            next - 1
        });
        if let Some(b) = edit.get("breakpoints") {
            widths.insert(n, points(b)?);
        }
    }
    let direct: BTreeSet<_> = edits
        .iter()
        .filter_map(|edit| {
            if let Edit::Update { id, .. } = edit {
                Some(*id)
            } else {
                None
            }
        })
        .collect();
    for (id, m) in &e.metadata {
        if !m.pinned
            && !direct.contains(id)
            && m.dependencies.keys().any(|k| changed.contains(k.as_str()))
        {
            edits.push(Edit::Update {
                id: *id,
                content: Some(m.content.to_string()),
                bounds: None,
                name: None,
            })
        }
    }
    if edits.is_empty() && changed.is_empty() {
        return Err("No changes".into());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut rows = if edits.is_empty() {
        Vec::new()
    } else {
        lib.stage(project, edits, message, now)
            .ok_or("Invalid edits")?
    };
    for row in &mut rows {
        if row.meta.content.trim().is_empty() {
            row.meta.content = EMPTY.into()
        }
        files.insert(path(row.frame.id), row.meta.content.clone());
    }
    let g = graph(r, &files)?;
    let mut summary = Vec::new();
    for row in &mut rows {
        let id = row.frame.id;
        let (_, w, h) = row.frame.bounds.geometry();
        let meta = &mut row.meta;
        if let Some(mut bp) = widths.remove(&id.number) {
            bp.sort_unstable();
            meta.breakpoints = bp
        }
        if !valid_points(&meta.breakpoints, h) {
            return Err("Invalid breakpoints".into());
        }
        meta.pinned = false;
        meta.dependencies = g[path(id)]["dependencies"]
            .as_array()
            .ok_or("Missing dependency graph")?
            .iter()
            .filter_map(|p| p.as_str())
            .map(|p| (p.into(), files[p].clone()))
            .collect();
        let doc = hoop_runtime::document(id.number, &meta.content, &meta.dependencies);
        let preview = r.web(doc, w as u32, h as u32, (w as u32, h as u32))?;
        if tool == "preview_changes" && images.len() < 4 {
            images.push(image(&preview));
        }
        summary.push(json!({"frame":id.number,"iteration":meta.iteration,"commit":row.log.commit,"name":row.name,"path":path(id)}));
    }
    let result =
        json!({"revisions":summary,"changed_files":changed,"preview":tool=="preview_changes"});
    if tool == "preview_changes" {
        return Ok(result.into());
    }
    files.retain(|p, _| !p.starts_with("frames/"));
    let batch = Batch {
        project,
        generation: e.generation,
        files,
        revisions: rows,
        result,
    };
    dispatch(params, Phase::Publish(Box::new(batch)), send)
}

pub fn command(
    tool: &str,
    v: &Value,
    lib: &mut Library,
    save: &mut impl FnMut(Change),
    now: i64,
) -> Result<Option<Output>, String> {
    let project = || number(v, "project").map(ProjectId);
    let enabled = || v["enabled"].as_bool().ok_or("Expected enabled");
    let result = match tool {
        "set_working_frame" => {
            let f = if v.get("frame") == Some(&Value::Null) {
                None
            } else {
                Some(frame(v)?)
            };
            lib.work(project()?, f, now).ok_or("Unknown frame")?;
            json!({"working":v["frame"],"reminder":"Send set_working_frame with frame:null in finally, including on failure."})
        }
        "follow_agent" | "set_canvas_ui" => {
            let e = lib.entry_mut(project()?).ok_or("Unknown project")?;
            if tool == "follow_agent" {
                e.follow(enabled()?)
            } else {
                e.activity.hidden = !enabled()?
            }
            json!({"enabled":enabled()?})
        }
        "get_activity" => {
            let e = lib.entry(project()?).ok_or("Unknown project")?;
            json!({"working":e.activity.working.filter(|_|now<e.activity.expires).map(|id|id.number),"latest":e.latest().map(|id|id.number),"follow":e.activity.follow,"canvas_ui":!e.activity.hidden})
        }
        "jump_to_latest" => {
            let id = lib
                .entry(project()?)
                .and_then(Entry::latest)
                .ok_or("No changes")?;
            return Ok(Some(Output {
                focus: Some(Destination::Frame(id)),
                ..json!({"frame":id.number}).into()
            }));
        }
        "list_versions" => {
            let id = frame(v)?;
            let e = lib.entry(id.project).ok_or("Unknown project")?;
            let versions=e.log.iter().rev().filter(|l|l.frame==id).map(|l|json!({"iteration":l.iteration,"message":l.message,"created":l.created,"available":l.snapshot.is_some()})).collect::<Vec<_>>();
            json!({"versions":versions})
        }
        "delete_frame" | "restore_version" | "duplicate_version" | "select_breakpoint"
        | "set_breakpoints" => {
            let id = frame(v)?;
            let change = match tool {
                "delete_frame" => lib.delete_frame(id),
                "restore_version" | "duplicate_version" => lib.use_version(
                    id,
                    number(v, "iteration")?,
                    tool == "duplicate_version",
                    now,
                ),
                _ => {
                    let width = v
                        .get("width")
                        .map(|_| {
                            number(v, "width")?
                                .try_into()
                                .map_err(|_| String::from("Bad width"))
                        })
                        .transpose()?;
                    if tool == "select_breakpoint" && width.is_none() {
                        return Err("Select a width".into());
                    }
                    let bp = if tool == "set_breakpoints" {
                        Some(points(&v["breakpoints"])?)
                    } else {
                        None
                    };
                    lib.breakpoint(id, bp, width)
                }
            }
            .ok_or("Unknown frame or invalid settings")?;
            let result = match &change {
                Change::Commit(rows) => {
                    json!({"frame":rows[0].frame.id.number,"iteration":rows[0].meta.iteration})
                }
                _ => json!({"ok":true}),
            };
            save(change);
            result
        }
        _ => return Ok(None),
    };
    Ok(Some(result.into()))
}
