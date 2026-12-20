//! Exercise the public protocol through the same desktop adapter as HTTP.
use super::apply;
use hoop_core::{
    Command, FrameId, ProjectId,
    library::{Change, Destination},
    tabs::Command as TabCommand,
};
use hoop_design::{
    board::Gesture,
    chrome::{Action, Controls},
    gestures::{FrameAction, Interaction},
    tabs::Action as Tab,
};
use hoop_runtime::Renderer;
use hoop_ui::desktop::Desktop;
use serde_json::{Value, json};
use std::cell::RefCell;

#[test]
fn desktop_operations_have_advertised_tools_and_agent_guidance() -> Result<(), &'static str> {
    let list = hoop_server::rpc(
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        &|_| {},
        &Renderer::default(),
    )
    .ok_or("no tool list")?;
    let tools = list["result"]["tools"]
        .as_array()
        .ok_or("invalid catalog")?;
    let skill = include_str!("../../../../.agents/skills/hoop/SKILL.md");
    for tool in tools {
        let name = tool["name"].as_str().ok_or("unnamed tool")?;
        assert!(
            skill.contains(&format!("`{name}`")),
            "teach the Hoop skill about {name}"
        );
    }

    // Exhaustive patterns force new variants to be classified even before
    // there's a fixture for the action. Every mapped name must be callable.
    macro_rules! covers {
        ($action:ty, $($pattern:pat => $name:literal,)+ $(@local: $local:pat)?) => {{
            let _classify = |action: $action| match action {
                $($pattern => Some($name),)+
                $($local => None,)?
            };
            $(assert!(tools.iter().any(|t| t["name"] == $name), "missing tool {}", $name);)+
        }};
    }

    covers!(Change,
        Change::Tabs(_) => "reorder_tabs",
        Change::Comment(_) => "add_comment",
        Change::Solve(..) => "solve_comment",
        Change::DeleteComment(_) => "delete_comment",
        Change::Favorite(..) => "set_favorite",
        Change::Move(..) => "move_frame",
        Change::Commit(_) | Change::FrameCreated(..) => "commit_frames",
        Change::Workspace(..) => "commit_changes",
        Change::Layout(..) => "set_breakpoints",
        Change::DeleteFrame(_) => "delete_frame",
        Change::Register(_) => "register_user",
        Change::Appearance(_) => "set_appearance",
        Change::Camera(..) => "set_camera",
        Change::Create(..) => "create_project",
        Change::Link(..) => "set_thread",
    );
    covers!(Command<'_>,
        Command::Create { .. } => "commit_frames",
        Command::Move(..) => "move_frame",
        Command::Select(_) => "select_frame",
    );
    covers!(Destination,
        Destination::Frame(_) => "focus_frame",
        Destination::Project(_) => "open_project",
        Destination::Review(..) => "set_review_panel",
    );
    covers!(Action,
        Action::Register => "register_user",
        Action::Open(_) => "open_project",
        Action::Appearance(_) => "set_appearance",
        Action::Sort(_) | Action::ClearSearch => "list_projects",
        Action::Create => "create_project",
        Action::Comments => "set_review_panel",
        Action::Choose(_) | Action::Unlink => "set_thread",
        // Navigation chrome and the human's private provider connection.
        @local: Action::Back | Action::Settings | Action::ToggleSort | Action::New |
        Action::CloseMenu | Action::Threads | Action::MoreThreads | Action::Lookup(_) |
        Action::Ask(..) | Action::DismissDelivery(..)
    );
    covers!(FrameAction,
        FrameAction::Width(_) => "select_breakpoint",
        FrameAction::Info => "get_frame",
        FrameAction::Favorite => "set_favorite",
        FrameAction::History => "set_review_panel",
        FrameAction::TogglePlay => "set_playing_frame",
        FrameAction::Delete => "delete_frame",
        @local: FrameAction::Menu(_)
    );
    covers!(Gesture,
        Gesture::Drag(..) | Gesture::Pan(..) | Gesture::Zoom(..) => "set_camera",
        @local: Gesture::Start
    );
    covers!(Tab,
        Tab::Home | Tab::Select(_) => "select_tab",
        Tab::Add => "open_tab",
        Tab::Move(..) => "move_tab",
        Tab::Close(_) => "close_tab",
        @local: Tab::Hover(..) | Tab::Overflow
    );
    covers!(TabCommand<'_>,
        TabCommand::New(_) => "open_tab",
        TabCommand::Replace(..) => "open_project",
        TabCommand::Select(_) => "select_tab",
        TabCommand::Close(_) => "close_tab",
        TabCommand::Move(..) => "move_tab",
        TabCommand::Order(_) => "reorder_tabs",
    );
    Ok(())
}

fn call(desktop: &mut Desktop, name: &str, args: Value) -> Result<Value, String> {
    let state = RefCell::new(desktop);
    let response = hoop_server::rpc(
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}),
        &|request| apply(request, &mut state.borrow_mut()),
        &Renderer::default(),
    ).ok_or("no response")?;
    let result = &response["result"];
    if result["isError"] == true || result.get("structuredContent").is_none() {
        return Err(format!("{name}: {response}"));
    }
    Ok(result["structuredContent"].clone())
}

#[test]
fn agent_selection_panels_and_search_use_desktop_state() -> Result<(), String> {
    let mut desktop = crate::demo::sample(false);
    let project = ProjectId(1);
    desktop.act(Action::Open(project));
    let before = desktop.library.tabs.active();
    let matches = call(
        &mut desktop,
        "list_projects",
        json!({"query":"THREAD-2","sort":"name"}),
    )?;
    assert_eq!(matches["projects"].as_array().map(Vec::len), Some(1));
    assert_eq!(matches["projects"][0]["project"], 2);
    let sorted = call(&mut desktop, "list_projects", json!({"sort":"name"}))?;
    assert_eq!(sorted["projects"][0]["name"], "A quiet place");
    assert!(call(&mut desktop, "list_projects", json!({"sort":"unknown"})).is_err());

    let target = json!({"project":1,"frame":1});
    call(&mut desktop, "select_frame", target.clone())?;
    assert!(
        call(
            &mut desktop,
            "select_frame",
            json!({"project":1,"frame":800})
        )
        .is_err()
    );
    let frames = call(&mut desktop, "list_frames", json!({"project":1}))?;
    assert_eq!(frames["selected_frame"], 1);
    assert_eq!(desktop.library.tabs.active(), before);

    call(
        &mut desktop,
        "set_review_panel",
        json!({"project":2,"panel":null}),
    )?;
    assert_eq!(desktop.library.tabs.active(), before);

    let panel = json!({"project":1,"panel":"history"});
    call(&mut desktop, "set_review_panel", panel.clone())?;
    call(&mut desktop, "set_review_panel", panel.clone())?;
    let mut rt = rune::Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (960., 740.),
        rune::Env::new(true, 1.),
    );
    rt.frame(0.);
    assert!(rt.find("history-panel").is_some());
    rt.click("close-history");
    rt.frame(0.016);
    assert!(rt.find("history-panel").is_none());
    call(
        &mut rt.state,
        "set_canvas_ui",
        json!({"project":1,"enabled":false}),
    )?;
    assert!(call(&mut rt.state, "set_review_panel", panel).is_err());
    call(&mut rt.state, "clear_selection", json!({"project":1}))?;
    assert_eq!(rt.state.library.projects[0].project.selected(), None);
    Ok(())
}

#[test]
fn desktop_and_agent_changes_survive_the_same_writer() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!(
        "hoop-parity-{}-{}",
        std::process::id(),
        crate::chrono_now()
    ));
    std::fs::create_dir(&dir)?;
    let path = dir.join("library.sqlite");
    let open = || {
        let db = path.clone();
        crate::local::launch(move || Ok(db), false, false)()
    };
    let mut desktop = open()?;
    call(&mut desktop, "register_user", json!({"name":"Alma"}))?;
    call(
        &mut desktop,
        "create_project",
        json!({"name":"Checks","open_in_new_tab":true}),
    )?;
    call(
        &mut desktop,
        "commit_frames",
        json!({"project":1,"message":"First","edits":[{"x":0,"y":0,"width":200,"height":120}]}),
    )?;
    call(
        &mut desktop,
        "commit_frames",
        json!({"project":1,"message":"Updated","edits":[{"frame":0,"name":"Cover","x":10,"y":20,"width":100,"height":240}]}),
    )?;
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    desktop.frame_action(id, FrameAction::Favorite);
    assert_eq!(
        call(&mut desktop, "get_frame", json!({"project":1,"frame":0}))?["favorite"],
        true
    );
    let mut note = json!({"project":1,"frame":0,"iteration":7,"x":160,"y":30,"width":40,"height":24,"text":"Align"});
    assert!(call(&mut desktop, "add_comment", note.clone()).is_err());
    note["iteration"] = json!(1);
    let mut outside = note.clone();
    outside["y"] = json!(130);
    assert!(call(&mut desktop, "add_comment", outside).is_err());
    call(&mut desktop, "add_comment", note)?;
    desktop.act(Action::Appearance(hoop_core::library::Appearance::Light));
    drop(desktop);

    let mut reopened = open()?;
    let frame = call(&mut reopened, "get_frame", json!({"project":1,"frame":0}))?;
    assert_eq!(frame["iteration"], 2);
    assert_eq!(frame["favorite"], true);
    let notes = call(&mut reopened, "list_comments", json!({"project":1}))?;
    assert_eq!(notes["comments"].as_array().map(Vec::len), Some(1));
    let saved = &notes["comments"][0];
    assert_eq!(saved["iteration"], 1);
    assert_eq!(saved["x"], 80.0);
    assert_eq!(saved["y"], 60.0);
    assert_eq!(saved["width"], 20.0);
    assert_eq!(saved["height"], 48.0);
    assert_eq!(
        call(&mut reopened, "list_projects", json!({}))?["appearance"],
        "light"
    );
    drop(reopened);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
