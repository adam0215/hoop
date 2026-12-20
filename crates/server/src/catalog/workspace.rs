use super::Route::{self, Direct, Discover, Prepare};
use crate::{
    tools::{Action, Canvas},
    workspace::{Discovery, MAX_FILES, Module, Preparation, Project},
};
use serde_json::{Value, json};

pub(super) fn register(add: &mut impl FnMut(&str, Route, &str, Value, &[&str])) {
    let id = json!({"type":"integer","minimum":0});
    let px = json!({"type":"integer","minimum":1,"maximum":8192});
    let string = json!({"type":"string"});
    let flag = json!({"type":"boolean"});
    let widths = json!({"type":"array","maxItems":3,"uniqueItems":true,"items":{"type":"integer","minimum":1,"maximum":8192}});
    let project = json!({"project":id});
    let target = json!({"project":id,"frame":id});
    for (name, route, description) in [
        (
            "get_project_context",
            Discover(Discovery::Project(Project::GetProjectContext)),
            "Discover TSX frame paths, components, modes, tokens, files, usage and project instructions.",
        ),
        (
            "list_modules",
            Discover(Discovery::Project(Project::ListModules)),
            "List virtual paths, exports and direct imports.",
        ),
        (
            "list_components",
            Discover(Discovery::Project(Project::ListComponents)),
            "List main components, their default parameters and usages.",
        ),
        (
            "list_instances",
            Discover(Discovery::Project(Project::ListInstances)),
            "List component instance IDs and local overrides.",
        ),
        (
            "list_tokens",
            Discover(Discovery::Project(Project::ListTokens)),
            "List token collections and modes with definitions.",
        ),
        (
            "list_assets",
            Discover(Discovery::Project(Project::ListAssets)),
            "List local image and font assets.",
        ),
        (
            "get_activity",
            Direct(Action::Canvas(Canvas::GetActivity)),
            "Read current activity, follow and canvas UI state.",
        ),
        (
            "jump_to_latest",
            Direct(Action::Canvas(Canvas::JumpToLatest)),
            "Show the most recently changed frame.",
        ),
    ] {
        add(name, route, description, project.clone(), &["project"])
    }
    for (name, route, description) in [
        (
            "get_module",
            Discover(Discovery::Module(Module::Source)),
            "Read one TSX module, asset data URL, DESIGN.md or archived source.",
        ),
        (
            "get_component",
            Discover(Discovery::Module(Module::Component)),
            "Read a component module, its declarations and usages.",
        ),
        (
            "get_dependencies",
            Discover(Discovery::Module(Module::Dependencies)),
            "List direct imports and transitive dependencies for a virtual path.",
        ),
        (
            "get_usages",
            Discover(Discovery::Module(Module::Usages)),
            "List all transitive consumers of a virtual path.",
        ),
    ] {
        add(
            name,
            route,
            description,
            json!({"project":id,"path":string}),
            &["project", "path"],
        )
    }
    for (name, route) in [
        ("commit_changes", Prepare(Preparation::CommitChanges)),
        ("preview_changes", Prepare(Preparation::PreviewChanges)),
    ] {
        add(
            name,
            route,
            if route == Prepare(Preparation::CommitChanges) {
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
        Prepare(Preparation::EditInstance),
        "Change one literal instanceId. override replaces local overrides, reset removes all, detach forks its module closure.",
        json!({"project":id,"frame":id,"instance":string,"action":{"enum":["override","reset","detach"]},"values":{"type":"object"},"message":string}),
        &["project", "frame", "instance", "action"],
    );
    add(
        "set_working_frame",
        Direct(Action::Canvas(Canvas::SetWorkingFrame)),
        "Signal work on a frame. Renew every 90 seconds and ALWAYS send frame:null when finished or cancelled. Expires after 120 seconds.",
        json!({"project":id,"frame":{"type":["integer","null"]}}),
        &["project", "frame"],
    );
    add(
        "set_playing_frame",
        Direct(Action::Canvas(Canvas::SetPlayingFrame)),
        "Play a live React frame in the active project, or pass frame:null to stop.",
        json!({"project":id,"frame":{"type":["integer","null"]}}),
        &["project", "frame"],
    );
    for (name, route) in [
        ("follow_agent", Direct(Action::Canvas(Canvas::FollowAgent))),
        ("set_canvas_ui", Direct(Action::Canvas(Canvas::SetCanvasUi))),
    ] {
        add(
            name,
            route,
            "Set enabled for this project in the current window.",
            json!({"project":id,"enabled":flag}),
            &["project", "enabled"],
        )
    }
    add(
        "set_breakpoints",
        Direct(Action::Canvas(Canvas::SetBreakpoints)),
        "Define zero to three CSS viewport widths. Optionally select width.",
        json!({"project":id,"frame":id,"breakpoints":widths,"width":px}),
        &["project", "frame", "breakpoints"],
    );
    add(
        "select_breakpoint",
        Direct(Action::Canvas(Canvas::SelectBreakpoint)),
        "Switch to a declared width, maintaining surrounding frame gaps.",
        json!({"project":id,"frame":id,"width":px}),
        &["project", "frame", "width"],
    );
    add(
        "delete_frame",
        Direct(Action::Canvas(Canvas::DeleteFrame)),
        "Delete the frame, its comments and history.",
        target.clone(),
        &["project", "frame"],
    );
    add(
        "list_versions",
        Direct(Action::Canvas(Canvas::ListVersions)),
        "List versions of a single frame.",
        target,
        &["project", "frame"],
    );
    for (name, route) in [
        (
            "restore_version",
            Direct(Action::Canvas(Canvas::RestoreVersion)),
        ),
        (
            "duplicate_version",
            Direct(Action::Canvas(Canvas::DuplicateVersion)),
        ),
        ("preview_version", Prepare(Preparation::PreviewVersion)),
    ] {
        add(
            name,
            route,
            "Use the saved design and dependency versions. Restore appends a version. Duplicate starts at v1.",
            json!({"project":id,"frame":id,"iteration":id}),
            &["project", "frame", "iteration"],
        )
    }
}
