use super::{
    Batch, Phase,
    discovery::inspect,
    stage::{edit_instance, stage},
};
use crate::{
    Output, Request,
    arguments::{frame, int, string},
    dispatch,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hoop_core::{
    FrameId, Iteration,
    library::{Edit, Library},
    workspace::{Files, check_limits, path},
};
use hoop_runtime::Renderer;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preparation {
    CommitFrames,
    CommitChanges,
    PreviewChanges,
    EditInstance,
    PreviewVersion,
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

pub(crate) fn process(
    tool: Preparation,
    v: &Value,
    lib: Library,
    r: &Renderer,
    send: &impl Fn(Request),
    images: &mut Vec<Value>,
) -> Result<Output, String> {
    let e = &lib.projects[0];
    let project = e.project.id();
    let (preview, instance) = match tool {
        Preparation::CommitFrames | Preparation::CommitChanges => (false, false),
        Preparation::PreviewChanges => (true, false),
        Preparation::EditInstance => (false, true),
        Preparation::PreviewVersion => {
            let id = frame(v)?;
            let version = e
                .version(id, Iteration(int(v, "iteration")?))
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
            return Ok(json!({"iteration":m.iteration.0,"name":version.name}).into());
        }
    };
    let message = if instance && v.get("message").is_none() {
        "Edit instance"
    } else {
        string(v, "message")?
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
        let rendered = r.web(doc, w as u32, h as u32, (w as u32, h as u32))?;
        if preview && images.len() < 4 {
            images.push(image(&rendered));
        }
        summary.push(json!({"frame":id.number,"iteration":meta.iteration.0,"commit":row.log.commit.0,"name":row.name,"path":path(id)}));
    }
    let result = json!({"revisions":summary,"changed_files":changed,"preview":preview});
    if preview {
        return Ok(result.into());
    }
    let batch = Batch {
        project,
        generation: e.generation,
        files,
        revisions: rows,
        result,
    };
    dispatch(Phase::Publish(Box::new(batch)), send)
}
