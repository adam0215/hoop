//! Every advertised schema has a typed handler. Dispatch never matches raw names.
mod workspace;

use crate::{
    tools::{Action, Query, Tab},
    workspace::{Discovery, Preparation},
};
use Route::{Direct, Prepare};
use hoop_core::library::{Appearance, Provider, ReviewPanel, Sort, ThreadRef};
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Direct(Action),
    Discover(Discovery),
    Prepare(Preparation),
}

static CATALOG: LazyLock<Vec<(Route, Value)>> = LazyLock::new(build);

pub(crate) fn list() -> Vec<&'static Value> {
    CATALOG.iter().map(|(_, schema)| schema).collect()
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn pixel_size() -> Value {
    json!({"type":"integer","minimum":1,"maximum":hoop_core::workspace::MAX_DIMENSION})
}

fn build() -> Vec<(Route, Value)> {
    let id = json!({"type":"integer","minimum":0});
    let px = pixel_size();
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
    let mut add =
        |name: &str, route: Route, description: &str, properties: Value, required: &[&str]| {
            let schema = json!({
                "name": name,
                "description": description,
                "inputSchema": object(properties,required)
            });
            tools.push((route, schema));
        };
    let project = json!({"project":id});
    let frame = json!({"project":id,"frame":id});
    let pair = &["project", "frame"];
    add(
        "list_projects",
        Direct(Action::Query(Query::ListProjects)),
        "List projects, thread links, registered user and appearance. Search names or thread IDs with query. Optional sort uses the desktop ordering. Timestamps are Unix seconds.",
        json!({"query":text,"sort":{"type":"string","enum":Sort::ALL.map(Sort::key)}}),
        &[],
    );
    add(
        "register_user",
        Direct(Action::RegisterUser),
        "Set the local profile once on first launch.",
        json!({"name":text}),
        &["name"],
    );
    add(
        "create_project",
        Direct(Action::CreateProject),
        "Create a project, optionally linked to an external thread. Omit thread for manual projects. Omit tab options to leave the window unchanged. open_in_new_tab true opens a new tab, false replaces the active one. replace_tab targets a specific tab ID.",
        json!({"name":text,"thread":thread,"open_in_new_tab":flag,"replace_tab":id}),
        &["name"],
    );
    add(
        "set_thread",
        Direct(Action::SetThread),
        "Link a project to an external conversation or pass null to disconnect it. Sends no message.",
        json!({"project":id,"thread":thread}),
        &["project", "thread"],
    );
    add(
        "open_project",
        Direct(Action::OpenProject),
        "Show a project, preferring an existing tab. open_in_new_tab true forces a new tab, false replaces the active one. replace_tab targets a tab ID.",
        json!({"project":id,"open_in_new_tab":flag,"replace_tab":id}),
        &["project"],
    );
    add(
        "list_tabs",
        Direct(Action::Query(Query::ListTabs)),
        "List tabs in order with stable IDs, active state and project names.",
        json!({}),
        &[],
    );
    add(
        "open_tab",
        Direct(Action::Tab(Tab::Open)),
        "Open a blank tab or a project in a new tab.",
        project.clone(),
        &[],
    );
    add(
        "select_tab",
        Direct(Action::Tab(Tab::Select)),
        "Activate an existing tab by ID or use 0 for Projects.",
        json!({"tab":id}),
        &["tab"],
    );
    add(
        "close_tab",
        Direct(Action::Tab(Tab::Close)),
        "Close a tab without deleting its project.",
        json!({"tab":id}),
        &["tab"],
    );
    add(
        "move_tab",
        Direct(Action::Tab(Tab::Move)),
        "Move a tab to a zero-based position.",
        json!({"tab":id,"position":id}),
        &["tab", "position"],
    );
    add(
        "reorder_tabs",
        Direct(Action::Tab(Tab::Reorder)),
        "Set the order using all open tab IDs exactly once.",
        json!({"tabs":{"type":"array","items":id,"uniqueItems":true}}),
        &["tabs"],
    );
    add(
        "set_appearance",
        Direct(Action::SetAppearance),
        "Update Hoop appearance.",
        json!({"appearance":{"type":"string","enum":Appearance::ALL.map(Appearance::key)}}),
        &["appearance"],
    );
    add(
        "set_camera",
        Direct(Action::SetCamera),
        "Set the origin and zoom for future views and the active tab if it shows this project.",
        json!({"project":id,"x":num,"y":num,"zoom":{"type":"number","minimum":hoop_core::Camera::MIN_ZOOM,"maximum":hoop_core::Camera::MAX_ZOOM}}),
        &["project", "x", "y", "zoom"],
    );
    add(
        "list_frames",
        Direct(Action::Query(Query::ListFrames)),
        "Get frame positions, sizes, metadata and selected_frame. The camera belongs to the active tab if it shows this project, otherwise it is the project's last saved view.",
        project.clone(),
        &["project"],
    );
    add(
        "get_frame",
        Direct(Action::Query(Query::GetFrame)),
        "Read a frame's source, bounds and metadata.",
        frame.clone(),
        pair,
    );
    add(
        "focus_frame",
        Direct(Action::FocusFrame),
        "Open and center a frame on the desktop.",
        frame.clone(),
        pair,
    );
    add(
        "select_frame",
        Direct(Action::SelectFrame),
        "Select a frame without moving the camera or switching tabs.",
        frame.clone(),
        pair,
    );
    add(
        "set_review_panel",
        Direct(Action::SetReviewPanel),
        "Show comments or history in the project window, or pass null to close the panel. History follows the selected frame.",
        json!({"project":id,"panel":{"enum":[ReviewPanel::Comments.key(),ReviewPanel::History.key(),null]}}),
        &["project", "panel"],
    );
    add(
        "clear_selection",
        Direct(Action::ClearSelection),
        "Deselect the project's selected frame without moving the camera.",
        project.clone(),
        &["project"],
    );
    add(
        "get_annotated_frame",
        Direct(Action::Query(Query::GetAnnotatedFrame)),
        "Return an inline PNG marked with numbered dots and area outlines, plus a matching numbered comments array. Coordinates are local pixels.",
        frame,
        pair,
    );
    add(
        "list_comments",
        Direct(Action::Query(Query::ListComments)),
        "Read comments, optionally filtering by frame and solved status.",
        json!({"project":id,"frame":id,"solved":flag}),
        &["project"],
    );
    add(
        "add_comment",
        Direct(Action::AddComment),
        "Add a comment as the local user at a frame-local point. Pass both width and height for an area with top-left at x,y. With iteration, use pixels from preview_version. Otherwise use current frame pixels. list_comments returns current pixels.",
        json!({"project":id,"frame":id,"iteration":id,"x":num,"y":num,"width":num,"height":num,"text":text}),
        &["project", "frame", "x", "y", "text"],
    );
    add(
        "solve_comment",
        Direct(Action::SolveComment),
        "Set solved to true to resolve or false to reopen. Use the comment ID, never its displayed number.",
        json!({"comment":id,"solved":flag}),
        &["comment", "solved"],
    );
    add(
        "delete_comment",
        Direct(Action::DeleteComment),
        "Permanently delete a comment by ID.",
        json!({"comment":id}),
        &["comment"],
    );
    add(
        "move_frame",
        Direct(Action::MoveFrame),
        "Move a frame's top-left corner without increasing its iteration.",
        json!({"project":id,"frame":id,"x":num,"y":num}),
        &["project", "frame", "x", "y"],
    );
    add(
        "set_favorite",
        Direct(Action::SetFavorite),
        "Set or clear a frame's favorite flag.",
        json!({"project":id,"frame":id,"favorite":flag}),
        &["project", "frame", "favorite"],
    );
    add(
        "list_changes",
        Direct(Action::Query(Query::ListChanges)),
        "List project commits with messages, frame IDs and iterations.",
        project,
        &["project"],
    );
    add(
        "commit_frames",
        Prepare(Preparation::CommitFrames),
        "Submit one atomic batch. Omit frame to create (requires x,y,width,height), supply frame to update. Geometry uses all four fields together. Optional name and content. Content is a TSX module (64 KiB max) with a default React component, Tailwind 4 and project imports. Once per affected frame, increase iteration and log message.",
        json!({"project":id,"message":text,"edits":{"type":"array","items":edit,"minItems":1,"maxItems":crate::arguments::MAX_EDITS}}),
        &["project", "message", "edits"],
    );
    workspace::register(&mut add);
    tools
}

// Fail closed on misspelled arguments, particularly a mistyped frame ID
// which would otherwise turn an update into creation.
pub(crate) fn resolve(params: &Value) -> Result<Route, String> {
    let (route, tool) = CATALOG
        .iter()
        .find(|(_, t)| t["name"] == params["name"])
        .ok_or("Unknown tool")?;
    let schema = &tool["inputSchema"];
    let args = &params["arguments"];
    check_object(args, schema)?;
    if let Some(edits) = args["edits"].as_array() {
        for edit in edits {
            check_object(edit, &schema["properties"]["edits"]["items"])?;
        }
    }
    Ok(*route)
}

fn check_object(v: &Value, schema: &Value) -> Result<(), String> {
    let obj = v.as_object().ok_or("Expected an object")?;
    if let Some(keys) = schema["required"].as_array() {
        for key in keys.iter().filter_map(Value::as_str) {
            if !obj.contains_key(key) {
                return Err(format!("Missing argument {key}"));
            }
        }
    }
    for key in obj.keys() {
        if schema["properties"].get(key).is_none() {
            return Err(format!("Unknown argument {key}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_required_argument_is_rejected_before_dispatch() {
        let request = json!({"name":"set_camera","arguments":{"project":1,"x":0,"y":0}});
        assert_eq!(resolve(&request), Err("Missing argument zoom".into()));
    }

    #[test]
    fn catalog_has_one_schema_per_route() -> Result<(), String> {
        for (i, (route, tool)) in CATALOG.iter().enumerate() {
            let name = &tool["name"];
            assert!(
                CATALOG[..i]
                    .iter()
                    .all(|(other, schema)| other != route && schema["name"] != *name),
                "duplicate {name}"
            );
            let schema = &tool["inputSchema"];
            let mut args = json!({});
            for key in schema["required"]
                .as_array()
                .ok_or("missing required list")?
            {
                let key = key.as_str().ok_or("required field must be a string")?;
                assert!(schema["properties"].get(key).is_some(), "{name}: {key}");
                args[key] = Value::Null;
            }
            assert_eq!(resolve(&json!({"name":name,"arguments":args}))?, *route);
        }
        Ok(())
    }
}
