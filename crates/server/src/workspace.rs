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
use serde_json::{Map, Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[cfg(test)]
mod tests;

const MAX_FILES: usize = 256;
const MAX_PROJECT_FILES: usize = 1024;
const MIB: usize = 1 << 20;
const MAX_PROJECT_BYTES: usize = 16 * MIB;
const MAX_ASSET_BYTES: usize = MIB;
const MAX_ASSETS_BYTES: usize = 8 * MIB;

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
    v.as_array()
        .filter(|a| a.len() <= 3)
        .ok_or("Expected up to three pixel widths")?
        .iter()
        .map(|w| {
            w.as_u64()
                .and_then(|n| n.try_into().ok())
                .ok_or_else(|| "Expected pixel width".into())
        })
        .collect()
}

pub fn register(add: &mut impl FnMut(&str, &str, Value, &[&str])) {
    let id = json!({"type":"integer","minimum":0});
    let px = json!({"type":"integer","minimum":1,"maximum":8192});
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
                "Atomically publish TSX edits and files. files maps virtual paths to text, data URLs or null to remove. Frames use edits. Existing frames may also be updated by path. Changing restored frame source reconnects it to live files. Limits: 1024 shared files, 16 MiB including current frame source, 1 MiB per asset data URL and 8 MiB of assets total."
            } else {
                "Validate the same batch and return impact and up to four rendered images without saving."
            },
            json!({"project":id,"message":string,"files":{"type":"object","maxProperties":MAX_FILES,"additionalProperties":{"type":["string","null"]}},
              "edits":{"type":"array","maxItems":64,"items":{"type":"object","additionalProperties":false,"properties":{"frame":id,"x":{"type":"number"},"y":{"type":"number"},"width":px,"height":px,"name":string,"content":string,"breakpoints":widths}}}}),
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
    add(
        "set_playing_frame",
        "Play a live React frame in the active project, or pass frame:null to stop.",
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
        json!({"project":id,"frame":id,"breakpoints":widths,"width":px}),
        &["project", "frame", "breakpoints"],
    );
    add(
        "select_breakpoint",
        "Switch to a declared width, maintaining surrounding frame gaps.",
        json!({"project":id,"frame":id,"width":px}),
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

pub(super) fn discovery(tool: &str) -> bool {
    matches!(
        tool,
        "get_project_context"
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
}

pub fn handles(params: &Value) -> bool {
    params["name"].as_str().is_some_and(|tool| {
        discovery(tool)
            || matches!(
                tool,
                "commit_frames"
                    | "commit_changes"
                    | "preview_changes"
                    | "edit_instance"
                    | "preview_version"
            )
    })
}
pub fn snapshot(v: &Value, lib: &Library) -> Result<Output, String> {
    let e = lib
        .entry(ProjectId(number(v, "project")?))
        .ok_or("Unknown project")?;
    let draft = Library {
        projects: vec![Entry {
            files: e.files.clone(),
            generation: e.generation,
            last_commit: e.last_commit,
            activity: Default::default(),
            project: e.project.clone(),
            metadata: e.metadata.clone(),
            details: e.details.clone(),
            camera: e.camera,
            comments: Vec::new(),
            log: if v.get("iteration").is_some() {
                let id = frame(v)?;
                let iteration = number(v, "iteration")?;
                e.log
                    .iter()
                    .rev()
                    .find(|row| row.frame == id && row.iteration == iteration)
            } else {
                e.log.last()
            }
            .cloned()
            .into_iter()
            .collect(),
        }],
        ..Default::default()
    };
    Ok(Output {
        draft: Some(Box::new(draft)),
        ..Value::Null.into()
    })
}
fn inspect(renderer: &Renderer, files: &Files, validate: bool) -> Result<Value, String> {
    let sources: BTreeMap<_, _> = files
        .iter()
        .filter(|(k, _)| !k.starts_with("legacy/"))
        .map(|(k, s)| (k, s.as_ref()))
        .collect();
    if sources.is_empty() {
        return Ok(json!({}));
    }
    let mut request = json!({"op":"inspect","files":sources});
    if validate {
        request["validate"] = true.into();
    }
    renderer.request(&request)
}

// The serial MCP worker keeps only its last discovery graph. Key it by the
// immutable inputs, not a generation that can be reused after reopening.
#[derive(PartialEq)]
struct Sources {
    live: Files,
    pinned: BTreeMap<String, Files>,
}

impl Sources {
    fn new(e: &Entry) -> Self {
        let mut live = e.files.clone();
        let mut pinned = BTreeMap::new();
        for (id, m) in &e.metadata {
            let file = path(*id);
            let files = if m.pinned {
                pinned
                    .entry(file.clone())
                    .or_insert_with(|| m.dependencies.clone())
            } else {
                &mut live
            };
            files.insert(
                file,
                if m.content.is_empty() {
                    EMPTY.into()
                } else {
                    m.content.clone()
                },
            );
        }
        Self { live, pinned }
    }

    fn graph(self, renderer: &Renderer) -> Result<Rc<Value>, String> {
        thread_local! {
            static LAST: RefCell<Option<(Sources, Rc<Value>)>> = const { RefCell::new(None) };
        }
        if let Some(graph) = LAST.with_borrow(|last| {
            last.as_ref()
                .filter(|(sources, _)| *sources == self)
                .map(|(_, g)| g.clone())
        }) {
            return Ok(graph);
        }
        let mut graph = inspect(renderer, &self.live, false)?;
        // A restored frame can use a deleted module or a different version
        // of the same path. Its edges must not count as live module usages.
        for (file, snapshot) in &self.pinned {
            let mut isolated = inspect(renderer, snapshot, false)?;
            let node = isolated.get_mut(file).ok_or("Missing pinned frame")?;
            node["pinned_dependencies"] = true.into();
            graph[file] = node.take();
        }
        let graph = Rc::new(graph);
        LAST.set(Some((self, graph.clone())));
        Ok(graph)
    }
}

pub(super) fn discover(
    tool: &str,
    v: &Value,
    e: &Entry,
    renderer: &Renderer,
) -> Result<Value, String> {
    let sources = Sources::new(e);
    if matches!(
        tool,
        "get_module" | "get_component" | "get_dependencies" | "get_usages"
    ) {
        let p = text(v, "path")?;
        let source = sources
            .live
            .get(p)
            .or_else(|| sources.pinned.get(p)?.get(p))
            .ok_or("Unknown file")?
            .clone();
        if p.starts_with("legacy/") {
            return Ok(match tool {
                "get_usages" => json!({"usages":[]}),
                "get_dependencies" => json!({"imports":[],"dependencies":[]}),
                "get_module" => json!({"path":p,"content":source.as_ref(),"metadata":null}),
                _ => return Err("Archived source is only available via get_module".into()),
            });
        }
        let g = sources.graph(renderer)?;
        let node = g.get(p).ok_or("Missing module")?;
        return Ok(match tool {
            "get_usages" => json!({"usages":node["usages"]}),
            "get_dependencies" => {
                json!({"imports":node["imports"],"dependencies":node["dependencies"]})
            }
            _ => json!({"path":p,"content":source.as_ref(),"metadata":node}),
        });
    }
    let g = sources.graph(renderer)?;
    let mut list = Vec::new();
    for (p, node) in g.as_object().ok_or("Invalid graph")? {
        match tool {
            "list_assets" => {
                if p.starts_with("assets/") {
                    list.push(json!({"path":p,"usages":node["usages"]}));
                }
            }
            "list_instances" => {
                for instance in node["instances"].as_array().into_iter().flatten() {
                    list.push(json!({"path":p,"instance":instance}));
                }
            }
            "list_tokens" | "list_components" => {
                for decl in node["declarations"].as_array().into_iter().flatten() {
                    if matches!((tool, decl["kind"].as_str()),
                        ("list_tokens", Some("tokens" | "modes")) | ("list_components", Some("component"))) {
                        list.push(json!({"path":p,"declaration":decl,"usages":node["usages"]}));
                    }
                }
            }
            _ => list.push(json!({"path":p,"imports":node["imports"],"exports":node["declarations"],
                "instances":node["instances"].as_array().map(Vec::len),"uses":node["usages"].as_array().map(Vec::len)})),
        }
    }
    let mut result =
        json!({"project":e.project.id().0,"name":e.details.name,"items":list,"instructions":null});
    if tool == "get_project_context" {
        result["instructions"] = json!(e.files.get("DESIGN.md").map(|s| s.as_ref()));
        result["archives"] = json!(
            e.files
                .keys()
                .filter(|p| p.starts_with("legacy/"))
                .collect::<Vec<_>>()
        );
        result["frames"] = Value::Array(e.project.scene().0.iter().map(|f| {
            let m = e.meta(f.id);
            json!({"frame":f.id.number,"path":path(f.id),"name":e.project.frame_name(f.id),
                "iteration":m.map_or(0, |m| m.iteration),"pinned_dependencies":m.is_some_and(|m| m.pinned),
                "breakpoints":m.map(|m| &m.breakpoints)})
        }).collect());
    }
    Ok(result)
}
fn image(preview: &hoop_runtime::Preview) -> Value {
    json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(&preview.png)})
}
fn dependencies(graph: &Value, id: FrameId, files: &Files) -> Result<Files, String> {
    graph[path(id)]["dependencies"]
        .as_array()
        .ok_or("Missing dependency graph")?
        .iter()
        .map(|p| {
            let p = p.as_str().ok_or("Invalid dependency")?;
            Ok((
                p.to_owned(),
                files.get(p).ok_or("Unknown dependency")?.clone(),
            ))
        })
        .collect()
}

fn edit_instance(v: &Value, e: &Entry, renderer: &Renderer) -> Result<Value, String> {
    let id = frame(v)?;
    let m = e.meta(id).ok_or("Unknown frame")?;
    let mut req = hoop_runtime::document(id.number, &m.content, &m.dependencies);
    req["op"] = json!("edit");
    req["action"] = json!(text(v, "action")?);
    req["id"] = json!(text(v, "instance")?);
    req["values"] = v["values"].clone();
    let output = renderer.request(&req)?;
    // The editor only sees this frame's closure. Check all generated paths
    // against the complete directory, including other detached instances.
    if v["action"] == "detach" {
        check_detach(&output, &e.files)?;
        if m.pinned {
            check_detach(&output, &m.dependencies)?;
        }
    }
    Ok(output)
}

fn check_detach(output: &Value, existing: &Files) -> Result<(), String> {
    for (p, value) in output.as_object().ok_or("Expected detached files")? {
        if let Some(old) = existing.get(p)
            && value.as_str() != Some(old.as_ref())
        {
            return Err(format!(
                "Detach would overwrite an existing file with different contents: {p}"
            ));
        }
    }
    Ok(())
}

#[derive(Default)]
struct Usage {
    files: usize,
    bytes: usize,
    assets: usize,
}

impl Usage {
    fn shared(files: &Files) -> Self {
        let mut usage = Self::default();
        for (path, source) in files {
            if path.starts_with("legacy/") {
                continue;
            }
            usage.files += 1;
            usage.bytes += source.len();
            if path.starts_with("assets/") {
                usage.assets += source.len();
            }
        }
        usage
    }
}

// Count live source once. Archived files and historical dependency snapshots
// are immutable. Never truncate them or block cleanup of an oversized project.
fn check_limits(
    e: &Entry,
    files: &Files,
    frames: impl Iterator<Item = (FrameId, usize)>,
) -> Result<(), String> {
    let old = Usage::shared(&e.files);
    let new = Usage::shared(files);
    if new.files > MAX_PROJECT_FILES && new.files > old.files {
        return Err(format!(
            "Project has {} shared files. Limit is {MAX_PROJECT_FILES}. Remove unused files.",
            new.files
        ));
    }
    if new.assets > MAX_ASSETS_BYTES && new.assets > old.assets {
        return Err(format!(
            "Asset data URLs total {} bytes. Limit is 8 MiB. Remove or compress assets.",
            new.assets
        ));
    }
    let current: usize = e.metadata.values().map(|m| m.content.len()).sum();
    let mut total = new.bytes + current;
    for (id, len) in frames {
        total = total - e.meta(id).map_or(0, |m| m.content.len()) + len;
    }
    if total > MAX_PROJECT_BYTES && total > old.bytes + current {
        return Err(format!(
            "Project source and assets total {total} bytes. Limit is 16 MiB. Remove unused files or reduce frame source."
        ));
    }
    Ok(())
}

// Stage explicit edits first so the graph sees the final source, even if a
// frame was edited multiple times or created and then updated in one batch.
fn stage(
    lib: &Library,
    v: &Value,
    changes: &Map<String, Value>,
    message: &str,
    now: i64,
    files: &mut Files,
) -> Result<Vec<Revision>, String> {
    let e = &lib.projects[0];
    let project = e.project.id();
    let mut edits = Vec::new();
    let mut widths = BTreeMap::new();
    let mut next = e.project.next_number();
    let mut staged = BTreeSet::new();
    if v.get("edits").is_some() {
        for (i, mut edit) in tools::edits(v, project)?.into_iter().enumerate() {
            let n = match &edit {
                Edit::Create { .. } => {
                    let n = next;
                    next = next.checked_add(1).ok_or("Too many frames")?;
                    n
                }
                Edit::Update { id, .. } => id.number,
            };
            if let Some(bp) = v["edits"][i].get("breakpoints") {
                widths.insert(n, points(bp)?);
                // Core needs a nonempty edit for a breakpoint-only revision.
                if let Edit::Update {
                    id,
                    name,
                    content: None,
                    bounds: None,
                } = &mut edit
                    && name.is_none()
                {
                    if staged.contains(&n) {
                        continue;
                    }
                    *name = Some(e.project.frame_name(*id).ok_or("Unknown frame")?.into());
                }
            }
            staged.insert(n);
            edits.push(edit);
        }
    }
    if changes.len() > MAX_FILES {
        return Err(format!("Expected at most {MAX_FILES} files per batch"));
    }
    for (p, source) in changes {
        if p.starts_with("legacy/") {
            return Err("Legacy archives are read-only".into());
        }
        if p.contains(['\\', ':', '\0']) || p.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err("Invalid virtual file path".into());
        }
        if p.starts_with("assets/")
            && let Some(data) = source.as_str()
            && data.len() > MAX_ASSET_BYTES
            && data.len() > e.files.get(p).map_or(0, |old| old.len())
        {
            return Err(format!(
                "{p} has a {} byte data URL. Limit is 1 MiB. Compress the asset.",
                data.len()
            ));
        }
        if p.len() > 200
            || (p.ends_with(".tsx") && source.as_str().is_some_and(|s| s.len() > 65536))
        {
            return Err("Expected paths up to 200 bytes and TSX up to 64 KiB".into());
        }
        if let Some(file) = p.strip_prefix("frames/") {
            let id = file
                .strip_suffix(".tsx")
                .and_then(|n| n.parse().ok())
                .map(|number| FrameId { project, number })
                .filter(|id| path(*id) == *p && e.project.frame(*id).is_some())
                .ok_or("Use edits to create a frame or delete_frame to remove it")?;
            if edits.len() >= 64 {
                return Err("Expected at most 64 frame edits".into());
            }
            edits.push(Edit::Update {
                id,
                name: None,
                bounds: None,
                content: Some(source.as_str().ok_or("Expected TSX")?.into()),
            });
        } else if source.is_null() {
            files.remove(p).ok_or("Unknown file")?;
        } else {
            files.insert(
                p.clone(),
                source.as_str().ok_or("Expected file text")?.into(),
            );
        }
    }
    if edits.is_empty() {
        return Ok(Vec::new());
    }
    let mut rows = lib
        .stage(project, edits, message, now)
        .ok_or("Invalid edits")?;
    for row in &mut rows {
        if row.meta.content.trim().is_empty() {
            row.meta.content = EMPTY.into();
        }
        if let Some(mut bp) = widths.remove(&row.frame.id.number) {
            bp.sort_unstable();
            row.meta.breakpoints = bp;
        }
        if !valid_points(&row.meta.breakpoints, row.frame.bounds.geometry().2) {
            return Err("Invalid breakpoints".into());
        }
    }
    Ok(rows)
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
    let instance = tool == "edit_instance";
    let message = if instance && v.get("message").is_none() {
        "Edit instance"
    } else {
        text(v, "message")?
    };
    if message.len() > 4096 {
        return Err("Commit message exceeds 4096 bytes".into());
    }
    let generated = if instance {
        edit_instance(v, e, r)?
    } else {
        json!({})
    };
    let changes = v
        .get("files")
        .unwrap_or(&generated)
        .as_object()
        .ok_or("Expected files object")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut files = e.files.clone();
    let mut rows = stage(&lib, v, changes, message, now, &mut files)?;
    check_limits(
        e,
        &files,
        rows.iter()
            .map(|row| (row.frame.id, row.meta.content.len())),
    )?;
    let changed: BTreeSet<_> = changes
        .keys()
        .filter(|p| files.get(*p) != e.files.get(*p))
        .collect();
    if rows.is_empty() && changed.is_empty() {
        return Err("No changes".into());
    }

    let mut live = files.clone();
    let mut direct = BTreeSet::new();
    for row in &mut rows {
        let id = row.frame.id;
        direct.insert(id);
        let meta = &mut row.meta;
        if meta.pinned && e.meta(id).is_some_and(|m| m.content == meta.content) {
            // A rename, resize or breakpoint edit keeps the exact saved closure.
            continue;
        }
        if meta.pinned && instance {
            // Local overrides stay pinned. A detach can also introduce
            // freshly frozen modules in this batch.
            let mut snapshot = meta.dependencies.clone();
            for p in changes.keys() {
                if let Some(source) = files.get(p) {
                    snapshot.insert(p.clone(), source.clone());
                }
            }
            snapshot.insert(path(id), meta.content.clone());
            meta.dependencies = dependencies(&inspect(r, &snapshot, true)?, id, &snapshot)?;
        } else {
            meta.pinned = false;
            live.insert(path(id), meta.content.clone());
        }
    }

    // Existing closures identify consumers of modified/deleted files. A new
    // file can also redirect an import (e.g. Button.tsx shadows Button/index.tsx).
    let added = changed
        .iter()
        .any(|p| !e.files.contains_key(*p) && *p != "DESIGN.md");
    let mut candidates = Vec::new();
    for (id, m) in &e.metadata {
        if !m.pinned
            && !direct.contains(id)
            && !m.dependencies.is_empty()
            && (added || m.dependencies.keys().any(|k| changed.contains(k)))
        {
            live.insert(path(*id), m.content.clone());
            candidates.push((*id, m));
        }
    }
    let graph = if changed.is_empty() && live.len() == files.len() {
        // Only pinned frames were edited.
        Value::Null
    } else {
        inspect(r, &live, true)?
    };
    let mut impacted = Vec::new();
    for (id, m) in candidates {
        if dependencies(&graph, id, &files)? != m.dependencies {
            impacted.push(Edit::Update {
                id,
                content: Some(m.content.to_string()),
                bounds: None,
                name: None,
            });
        }
    }
    if !impacted.is_empty() {
        rows.extend(
            lib.stage(project, impacted, message, now)
                .ok_or("Invalid impacted frames")?,
        );
        rows.sort_by_key(|row| row.frame.id);
    }
    let mut summary = Vec::new();
    for row in &mut rows {
        let id = row.frame.id;
        let (_, w, h) = row.frame.bounds.geometry();
        let meta = &mut row.meta;
        if !meta.pinned {
            meta.dependencies = dependencies(&graph, id, &files)?;
        }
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
        "set_playing_frame" => {
            let id = project()?;
            if lib.tabs.active().project != Some(id) || lib.tabs.draft {
                return Err("Open the project and finish any draft before playing".into());
            }
            let requested = if v.get("frame") == Some(&Value::Null) {
                None
            } else {
                Some(frame(v)?)
            };
            lib.entry_mut(id)
                .ok_or("Unknown project")?
                .play(requested)
                .ok_or("Unknown frame")?;
            json!({"playing":v["frame"]})
        }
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
            let enabled = enabled()?;
            if tool == "set_canvas_ui" && !enabled && lib.tabs.draft {
                return Err("Finish the current comment draft before hiding the canvas UI".into());
            }
            let e = lib.entry_mut(project()?).ok_or("Unknown project")?;
            if tool == "follow_agent" {
                e.follow(enabled)
            } else {
                e.activity.hidden = !enabled
            }
            json!({"enabled":enabled})
        }
        "get_activity" => {
            let e = lib.entry(project()?).ok_or("Unknown project")?;
            json!({"playing":e.activity.playing.map(|id|id.number),"working":e.activity.working.filter(|_|now<e.activity.expires).map(|id|id.number),"latest":e.latest().map(|id|id.number),"follow":e.activity.follow,"canvas_ui":!e.activity.hidden})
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
                "restore_version" | "duplicate_version" => {
                    let iteration = number(v, "iteration")?;
                    let duplicate = tool == "duplicate_version";
                    let e = lib.entry(id.project).ok_or("Unknown project")?;
                    let version = e
                        .version(id, iteration)
                        .ok_or("No saved source for this version")?;
                    let target = if duplicate {
                        FrameId {
                            number: e.project.next_number(),
                            ..id
                        }
                    } else {
                        id
                    };
                    check_limits(
                        e,
                        &e.files,
                        std::iter::once((target, version.meta.content.len())),
                    )?;
                    lib.use_version(id, iteration, duplicate, now)
                }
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
            let result = if let Change::Commit(rows) = &change {
                let row = rows.first().ok_or("Missing version")?;
                json!({"frame":row.frame.id.number,"iteration":row.meta.iteration})
            } else {
                json!({"ok":true})
            };
            save(change);
            result
        }
        _ => return Ok(None),
    };
    Ok(Some(result.into()))
}
