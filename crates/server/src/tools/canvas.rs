use crate::{
    Output,
    arguments::{flag, frame, int, points},
};
use hoop_core::{
    ProjectId,
    library::{Change, Destination, Entry, Library},
};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Canvas {
    GetActivity,
    JumpToLatest,
    SetWorkingFrame,
    SetPlayingFrame,
    FollowAgent,
    SetCanvasUi,
    SetBreakpoints,
    SelectBreakpoint,
    DeleteFrame,
    ListVersions,
    RestoreVersion,
    DuplicateVersion,
}

pub(super) fn run(
    tool: Canvas,
    v: &Value,
    lib: &mut Library,
    save: &mut impl FnMut(Change),
    now: i64,
) -> Result<Output, String> {
    let project = || int(v, "project").map(ProjectId);
    let optional_frame = || {
        if v.get("frame") == Some(&Value::Null) {
            Ok(None)
        } else {
            frame(v).map(Some)
        }
    };
    let result = match tool {
        Canvas::SetPlayingFrame => {
            let id = project()?;
            if lib.tabs.active().project != Some(id) || lib.tabs.draft {
                return Err("Open the project and finish any draft before playing".into());
            }
            let requested = optional_frame()?;
            lib.entry_mut(id)
                .ok_or("Unknown project")?
                .play(requested)
                .ok_or("Unknown frame")?;
            json!({"playing":v["frame"]})
        }
        Canvas::SetWorkingFrame => {
            let f = optional_frame()?;
            lib.work(project()?, f, now).ok_or("Unknown frame")?;
            json!({"working":v["frame"],"reminder":"Send set_working_frame with frame:null in finally, including on failure."})
        }
        Canvas::FollowAgent | Canvas::SetCanvasUi => {
            let enabled = flag(v, "enabled")?;
            if tool == Canvas::SetCanvasUi && !enabled && lib.tabs.draft {
                return Err("Finish the current comment draft before hiding the canvas UI".into());
            }
            let e = lib.entry_mut(project()?).ok_or("Unknown project")?;
            if tool == Canvas::FollowAgent {
                e.follow(enabled)
            } else {
                e.activity.hidden = !enabled
            }
            json!({"enabled":enabled})
        }
        Canvas::GetActivity => {
            let e = lib.entry(project()?).ok_or("Unknown project")?;
            json!({
                "playing":e.activity.playing.map(|id|id.number),
                "working":e.activity.working.filter(|_|now<e.activity.expires).map(|id|id.number),
                "latest":e.latest().map(|id|id.number),
                "follow":e.activity.follow,
                "canvas_ui":!e.activity.hidden
            })
        }
        Canvas::JumpToLatest => {
            let id = lib
                .entry(project()?)
                .and_then(Entry::latest)
                .ok_or("No changes")?;
            return Ok(Output {
                focus: Some(Destination::Frame(id)),
                ..json!({"frame":id.number}).into()
            });
        }
        Canvas::ListVersions => {
            let id = frame(v)?;
            let e = lib.entry(id.project).ok_or("Unknown project")?;
            let versions = e
                .log
                .iter()
                .rev()
                .filter(|l| l.frame == id)
                .map(|l| {
                    json!({
                        "iteration":l.iteration, "message":l.message, "created":l.created,
                        "available":l.snapshot.is_some()
                    })
                })
                .collect::<Vec<_>>();
            json!({"versions":versions})
        }
        Canvas::DeleteFrame => {
            save(
                lib.delete_frame(frame(v)?)
                    .ok_or("Unknown frame or pending comment draft")?,
            );
            json!({"ok":true})
        }
        Canvas::SelectBreakpoint | Canvas::SetBreakpoints => {
            let width = v
                .get("width")
                .map(|_| {
                    int(v, "width")?
                        .try_into()
                        .map_err(|_| String::from("Bad width"))
                })
                .transpose()?;
            if tool == Canvas::SelectBreakpoint && width.is_none() {
                return Err("Select a width".into());
            }
            let bp = (tool == Canvas::SetBreakpoints)
                .then(|| points(&v["breakpoints"]))
                .transpose()?;
            save(
                lib.breakpoint(frame(v)?, bp, width)
                    .ok_or("Unknown frame or invalid settings")?,
            );
            json!({"ok":true})
        }
        Canvas::RestoreVersion | Canvas::DuplicateVersion => {
            let change = lib.use_version(
                frame(v)?,
                int(v, "iteration")?,
                tool == Canvas::DuplicateVersion,
                now,
            )?;
            let result = if let Change::Commit(rows) = &change {
                let row = rows.first().ok_or("Missing version")?;
                json!({"frame":row.frame.id.number,"iteration":row.meta.iteration})
            } else {
                json!({"ok":true})
            };
            save(change);
            result
        }
    };
    Ok(result.into())
}
