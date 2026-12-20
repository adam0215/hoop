use super::MAX_FILES;
use crate::arguments::{MAX_SOURCE_BYTES, edits as parse_edits, frame, points, string};
use hoop_core::{
    FrameId,
    library::{Edit, Entry, Library, Revision},
    workspace::{EMPTY, Files, MAX_ASSET_BYTES, path, valid_points},
};
use hoop_runtime::Renderer;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn edit_instance(v: &Value, e: &Entry, renderer: &Renderer) -> Result<Value, String> {
    let id = frame(v)?;
    let m = e.meta(id).ok_or("Unknown frame")?;
    let mut req = hoop_runtime::document(id.number, &m.content, &m.dependencies);
    req["op"] = json!("edit");
    req["action"] = json!(string(v, "action")?);
    req["id"] = json!(string(v, "instance")?);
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

pub(super) fn check_detach(output: &Value, existing: &Files) -> Result<(), String> {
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

// Stage explicit edits first so the graph sees the final source, even if a
// frame was edited multiple times or created and then updated in one batch.
pub(super) fn stage(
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
        for (i, mut edit) in parse_edits(v, project)?.into_iter().enumerate() {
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
            || (p.ends_with(".tsx") && source.as_str().is_some_and(|s| s.len() > MAX_SOURCE_BYTES))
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
            if edits.len() >= crate::arguments::MAX_EDITS {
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
