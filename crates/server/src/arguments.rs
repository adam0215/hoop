//! Decode wire arguments at the protocol boundary.
use hoop_core::{
    Bounds, CanvasPoint, FrameId, ProjectId,
    library::{Edit, Provider, ThreadRef},
    workspace::{MAX_BREAKPOINTS, MAX_DIMENSION, MAX_FRAME_PIXELS},
};
use serde_json::Value;

pub(crate) const MAX_EDITS: usize = 64;
pub(crate) const MAX_SOURCE_BYTES: usize = 64 * 1024;

pub(crate) fn int(v: &Value, key: &str) -> Result<u64, String> {
    v[key]
        .as_u64()
        .ok_or_else(|| format!("Expected nonnegative integer {key}"))
}

pub(crate) fn coordinates(v: &Value) -> Result<(f64, f64), String> {
    Ok((
        v["x"].as_f64().ok_or("Missing x")?,
        v["y"].as_f64().ok_or("Missing y")?,
    ))
}

pub(crate) fn point(v: &Value) -> Result<CanvasPoint, String> {
    let (x, y) = coordinates(v)?;
    Ok(CanvasPoint { x, y })
}

pub(crate) fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .ok_or_else(|| format!("Expected string {key}"))
}

pub(crate) fn flag(v: &Value, key: &str) -> Result<bool, String> {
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
                .filter(|n| (1.0..=f64::from(MAX_DIMENSION)).contains(n) && n.fract() == 0.)
                .ok_or_else(|| format!("Expected integer {key} from 1 to {MAX_DIMENSION}"))
        };
        let w = dimension("width")?;
        let h = dimension("height")?;
        if w * h > f64::from(MAX_FRAME_PIXELS) {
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
    if content.as_ref().is_some_and(|s| s.len() > MAX_SOURCE_BYTES) {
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

pub(crate) fn frame(v: &Value) -> Result<FrameId, String> {
    Ok(FrameId {
        project: ProjectId(int(v, "project")?),
        number: int(v, "frame")?,
    })
}

pub(crate) fn points(v: &Value) -> Result<Vec<u32>, String> {
    v.as_array()
        .filter(|a| a.len() <= MAX_BREAKPOINTS)
        .ok_or("Expected up to three pixel widths")?
        .iter()
        .map(|w| {
            w.as_u64()
                .and_then(|n| n.try_into().ok())
                .ok_or_else(|| "Expected pixel width".into())
        })
        .collect()
}

pub(crate) fn parse_thread(value: &Value) -> Result<Option<ThreadRef>, String> {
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

pub(super) fn edits(v: &Value, p: ProjectId) -> Result<Vec<Edit>, String> {
    let edits = v["edits"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= MAX_EDITS)
        .ok_or("Expected 1 to 64 edits")?;
    edits.iter().map(|e| parse_edit(p, e)).collect()
}
