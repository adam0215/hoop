use crate::{
    Output,
    arguments::{flag, int},
};
use hoop_core::{ProjectId, TabId, library::Library, tabs::Command as TabCommand};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Open,
    Select,
    Close,
    Move,
    Reorder,
}

pub(super) fn open_target(lib: &Library, v: &Value) -> Result<Option<TabId>, String> {
    let new = v
        .get("open_in_new_tab")
        .map(|_| flag(v, "open_in_new_tab"))
        .transpose()?;
    let replace = v
        .get("replace_tab")
        .map(|_| int(v, "replace_tab").map(TabId))
        .transpose()?;
    hoop_mcp::open_target(lib, new, replace).map_err(String::from)
}

pub(super) fn tabs(lib: &Library) -> Value {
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

pub(super) fn run(tool: Tab, v: &Value, lib: &mut Library) -> Result<Output, String> {
    let tab = || int(v, "tab").map(TabId);
    let ids;
    let command = match tool {
        Tab::Open => {
            let p = v
                .get("project")
                .map(|_| int(v, "project").map(ProjectId))
                .transpose()?;
            TabCommand::New(p)
        }
        Tab::Select => TabCommand::Select(tab()?),
        Tab::Close => TabCommand::Close(tab()?),
        Tab::Move => TabCommand::Move(
            tab()?,
            usize::try_from(int(v, "position")?).map_err(|_| "Invalid position")?,
        ),
        Tab::Reorder => {
            ids = v["tabs"]
                .as_array()
                .ok_or("Expected tabs")?
                .iter()
                .map(|i| i.as_u64().map(TabId).ok_or("Expected tab ID"))
                .collect::<Result<Vec<_>, _>>()?;
            TabCommand::Order(&ids)
        }
    };
    hoop_mcp::tab(lib, command)?;

    Ok(tabs(lib).into())
}
