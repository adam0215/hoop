use super::stage::{check_detach, edit_instance};
use super::*;
use crate::{Request, catalog};
use hoop_core::workspace::{EMPTY, MAX_ASSET_BYTES};
use hoop_runtime::Renderer;
use serde_json::{Map, json};
use std::cell::RefCell;

use hoop_core::library::Details;
use hoop_core::workspace::{MAX_PROJECT_BYTES, MAX_PROJECT_FILES};
use std::cell::Cell;

const TOKENS: &str = r#"
    import {tokens, modes} from "@hoop/sdk"
    export const palette = tokens({ink: "navy"})
    export const scheme = modes({light: palette, dark: {ink: "white"}})
"#;
const BUTTON: &str = r#"
    import {component} from "@hoop/sdk"
    import {scheme} from "../tokens/color"
    export const Button = component({label: "Order"}, ({label}) =>
        <button style={{color: scheme.light.ink}}>{label}</button>)
"#;
const APP: &str = r#"
    import {frame} from "@hoop/sdk"
    import {Button} from "@/components/Button"
    const App = frame(() => <Button instanceId="order" />)
    export default App
"#;

#[derive(Default)]
struct Workspace {
    lib: RefCell<Library>,
    saves: Cell<usize>,
    interrupt: Cell<bool>,
    renderer: Renderer,
}

impl Workspace {
    fn new() -> Result<Self, String> {
        let w = Self::default();
        w.call("create_project", json!({"name":"Store"}))?;
        w.call("commit_changes", json!({
            "message":"Catalog",
            "files":{"components/Button.tsx":BUTTON,"tokens/color.tsx":TOKENS,"DESIGN.md":"Use the shared palette."},
            "edits":[
                {"x":0,"y":0,"width":100,"height":60,"name":"Checkout","content":APP,"breakpoints":[120,100]},
                {"x":140,"y":0,"width":80,"height":60,"name":"Blank"}
            ]
        }))?;
        Ok(w)
    }

    fn request(&self, name: &str, mut args: Value) -> Result<Value, String> {
        if name != "create_project" {
            args["project"] = json!(1);
        }
        let apply = |req: Request| {
            let mut lib = self.lib.borrow_mut();
            if matches!(req.phase, Phase::Publish(_)) && self.interrupt.replace(false) {
                let id = lib.projects[0].project.scene().0[0].id;
                assert!(lib.breakpoint(id, None, Some(120)).is_some());
            }
            req.apply(
                &mut lib,
                |_| self.saves.set(self.saves.get() + 1),
                |name| Details {
                    name,
                    created: 1,
                    date: String::new(),
                    thread: None,
                },
            )
            .finish(|_| Ok(()));
        };
        super::super::call(
            json!({"name":name,"arguments":args}),
            &apply,
            &self.renderer,
        )
    }

    fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        Ok(self.request(name, args)?["structuredContent"].take())
    }

    fn frame(&self, n: u64) -> Result<Value, String> {
        self.call("get_frame", json!({"frame":n}))
    }
}

#[test]
fn discovery_preview_and_transitive_impact() -> Result<(), String> {
    let w = Workspace::new()?;
    let ctx = w.call("get_project_context", json!({}))?;
    assert_eq!(ctx["instructions"], "Use the shared palette.");
    assert_eq!(ctx["frames"][0]["path"], "frames/0.tsx");
    assert_eq!(ctx["frames"][0]["name"], "Checkout");
    assert_eq!(ctx["frames"][0]["breakpoints"], json!([100, 120]));
    assert_eq!(ctx["items"], w.call("list_modules", json!({}))?["items"]);
    let tokens = w.call("list_tokens", json!({}))?;
    assert_eq!(tokens["items"][0]["declaration"]["kind"], "tokens");
    assert_eq!(tokens["items"][1]["declaration"]["kind"], "modes");
    let components = w.call("list_components", json!({}))?;
    assert_eq!(components["items"][0]["declaration"]["name"], "Button");
    assert_eq!(components["items"][0]["usages"], json!(["frames/0.tsx"]));
    let button = w.call("get_component", json!({"path":"components/Button.tsx"}))?;
    assert_eq!(button["content"], BUTTON);
    let deps = w.call("get_dependencies", json!({"path":"frames/0.tsx"}))?;
    assert_eq!(deps["imports"], json!(["components/Button.tsx"]));
    assert_eq!(
        deps["dependencies"],
        json!(["components/Button.tsx", "tokens/color.tsx"])
    );
    let token_path = json!({"path":"tokens/color.tsx"});
    let uses = w.call("get_usages", token_path.clone())?;
    assert_eq!(
        uses["usages"],
        json!(["components/Button.tsx", "frames/0.tsx"])
    );

    let saves = w.saves.get();
    let red = TOKENS.replace("navy", "red");
    let mut batch = json!({"message":"Red","files":{"tokens/color.tsx":red}});
    let preview = w.request("preview_changes", batch.clone())?;
    let revisions = &preview["structuredContent"]["revisions"];
    assert_eq!(revisions[0]["frame"], 0);
    assert_eq!(revisions.as_array().map(Vec::len), Some(1));
    assert_eq!(preview["content"][1]["mimeType"], "image/png");
    assert_eq!(w.saves.get(), saves);
    assert_eq!(w.call("get_module", token_path.clone())?["content"], TOKENS);
    assert_eq!(w.frame(0)?["iteration"], 1);

    batch["edits"] = json!([{"frame":1,"name":"Cover"}]);
    let committed = w.call("commit_changes", batch)?;
    assert_eq!(committed["revisions"][0], revisions[0]);
    assert_eq!(committed["revisions"][1]["commit"], revisions[0]["commit"]);
    assert_eq!(w.saves.get(), saves + 1);
    assert_eq!(w.call("get_module", token_path)?["content"], red);
    let edited = w.call(
        "commit_changes",
        json!({"message":"Together",
        "files":{"tokens/color.tsx":TOKENS,"frames/0.tsx":APP},"edits":[{"frame":0,"name":"Buy"}]}),
    )?;
    assert_eq!(edited["revisions"].as_array().map(Vec::len), Some(1));
    assert_eq!(w.frame(0)?["iteration"], 3);
    assert_eq!(w.frame(1)?["iteration"], 2);
    Ok(())
}

#[test]
fn overrides_reset_and_detach_use_the_instance_graph() -> Result<(), String> {
    let w = Workspace::new()?;
    let instance = || -> Result<Value, String> {
        Ok(w.call("list_instances", json!({}))?["items"][0]["instance"].take())
    };
    assert_eq!(instance()?["id"], "order");
    let mut edit =
        json!({"frame":0,"instance":"order","action":"override","values":{"label":"Buy"}});
    w.call("edit_instance", edit.clone())?;
    assert_eq!(instance()?["overrides"], r#"{{"label":"Buy"}}"#);
    edit["action"] = json!("reset");
    w.call("edit_instance", edit.clone())?;
    assert!(instance()?["overrides"].is_null());
    edit["action"] = json!("detach");
    let detached = w.call("edit_instance", edit)?;
    let frozen = detached["changed_files"]
        .as_array()
        .ok_or("Missing files")?;
    assert_eq!(frozen.len(), 2);
    let deps = w.call("get_dependencies", json!({"path":"frames/0.tsx"}))?;
    for p in frozen {
        assert!(p.as_str().is_some_and(|s| s.starts_with("modules/frozen/")));
        assert!(
            deps["dependencies"]
                .as_array()
                .is_some_and(|d| d.contains(p))
        );
    }
    assert_ne!(instance()?["component"], "Button");
    assert_eq!(w.frame(0)?["iteration"], 4);
    Ok(())
}

#[test]
fn restored_and_duplicated_snapshots_survive_deleted_imports() -> Result<(), String> {
    let w = Workspace::new()?;
    let version = json!({"frame":0,"iteration":1});
    let preview = w.request("preview_version", version.clone())?;
    w.call(
        "commit_changes",
        json!({"message":"Remove button",
        "files":{"frames/0.tsx":EMPTY,"components/Button.tsx":null,"tokens/color.tsx":null}}),
    )?;
    w.call("restore_version", version.clone())?;
    let copy = w.call("duplicate_version", version.clone())?;
    assert_eq!(copy, json!({"frame":2,"iteration":1}));
    assert_eq!(w.frame(2)?["pinned_dependencies"], true);
    let ctx = w.call("get_project_context", json!({}))?;
    assert_eq!(ctx["frames"][0]["pinned_dependencies"], true);
    let deps = w.call("get_dependencies", json!({"path":"frames/0.tsx"}))?;
    assert_eq!(deps["imports"], json!(["components/Button.tsx"]));
    w.call(
        "commit_changes",
        json!({"message":"Layout only","edits":[
            {"frame":0,"name":"Restored","x":10,"y":0,"width":120,"height":60},
            {"frame":2,"name":"Copy"},{"frame":2,"breakpoints":[90]}
        ]}),
    )?;
    w.call(
        "edit_instance",
        json!({"frame":0,"instance":"order","action":"override","values":{"label":"Again"}}),
    )?;
    w.call(
        "commit_frames",
        json!({"message":"Other frame","edits":[{"frame":1,"name":"Other"}]}),
    )?;
    assert_eq!(w.frame(0)?["pinned_dependencies"], true);
    assert_eq!(w.frame(2)?["pinned_dependencies"], true);
    assert_eq!(w.frame(2)?["name"], "Copy");
    assert_eq!(w.frame(2)?["breakpoints"], json!([90]));
    let versions = w.call("list_versions", json!({"frame":0}))?;
    assert_eq!(versions["versions"][0]["iteration"], 5);
    assert_eq!(versions["versions"][2]["message"], "Restore v1");
    assert_eq!(preview, w.request("preview_version", version)?);

    let result = w.call(
        "commit_changes",
        json!({"message":"Reintroduce",
        "files":{"components/Button.tsx":BUTTON,"tokens/color.tsx":TOKENS.replace("navy","red")}}),
    )?;
    assert_eq!(result["revisions"], json!([]));
    let p = json!({"path":"components/Button.tsx"});
    assert_eq!(w.call("get_usages", p.clone())?["usages"], json!([]));
    w.call(
        "commit_changes",
        json!({"message":"Reconnect","files":{"frames/0.tsx":APP}}),
    )?;
    assert_eq!(w.frame(0)?["pinned_dependencies"], false);
    assert_eq!(w.call("get_usages", p)?["usages"], json!(["frames/0.tsx"]));
    assert_eq!(w.frame(2)?["iteration"], 2);
    Ok(())
}

#[test]
fn rejected_batches_and_stale_publish_leave_no_partial_commit() -> Result<(), String> {
    let w = Workspace::new()?;
    let saves = w.saves.get();
    let original = w.frame(0)?;
    let oversized = " ".repeat(65_537);
    let many: Map<_, _> = (0..=MAX_FILES)
        .map(|n| (format!("modules/{n}.tsx"), json!("export {}")))
        .collect();
    for batch in [
        json!({"files":many}),
        json!({"files":{"tokens/color.tsx":null}}),
        json!({"files":{"modules/a.tsx":"import './b'","modules/b.tsx":"import './a'"}}),
        json!({"files":{"modules/bad.tsx":"export const broken = <div>"}}),
        json!({"files":{"assets/logo.png":"https://invalid.invalid/"}}),
        json!({"files":{"legacy/old.tsx":"overwrite"}}),
        json!({"files":{"frames/0.tsx":oversized}}),
        json!({"files":{"frames/01.tsx":APP}}),
        json!({"edits":[{"frame":1,"breakpoints":[80,80]}]}),
        json!({"edits":[{"frame":0,"name":"Discard"},{"frame":999,"content":APP}]}),
        json!({"files":{"tokens/color.tsx":TOKENS.replace("navy","pink")},
            "edits":[{"frame":1,"content":"export default function Fail(): never { throw new Error('test') }"}]}),
    ] {
        let mut args = batch;
        args["message"] = json!("Reject");
        assert!(w.call("commit_changes", args).is_err());
    }
    assert!(
        w.call(
            "edit_instance",
            json!({"frame":0,"instance":"missing","action":"reset"})
        )
        .is_err()
    );
    assert_eq!(w.frame(0)?, original);

    w.interrupt.set(true);
    let stale = w.call(
        "commit_changes",
        json!({"message":"Stale","files":{"DESIGN.md":"Discard"},
        "edits":[{"frame":0,"name":"Discard"}]}),
    );
    assert!(stale.is_err_and(|e| e.contains("changed during validation")));
    let frame = w.frame(0)?;
    assert_eq!(frame["width"], 120.0);
    assert_eq!(frame["name"], original["name"]);
    assert_eq!(frame["iteration"], 1);
    assert_eq!(w.saves.get(), saves);
    let lib = w.lib.borrow();
    let e = &lib.projects[0];
    assert_eq!(e.log.len(), 2);
    assert_eq!(e.files["tokens/color.tsx"].as_ref(), TOKENS);
    assert_eq!(e.files["DESIGN.md"].as_ref(), "Use the shared palette.");
    Ok(())
}

#[test]
fn new_resolution_invalidates_only_frames_whose_closure_changed() -> Result<(), String> {
    let w = Workspace::new()?;
    w.call("commit_changes", json!({"message":"Index","files":{
        "modules/note/index.tsx":"export const note = 'index'",
        "frames/1.tsx":"import {note} from '@/modules/note'; export default () => <div>{note}</div>"
    }}))?;
    let path = json!({"path":"frames/1.tsx"});
    assert_eq!(
        w.call("get_dependencies", path.clone())?["imports"],
        json!(["modules/note/index.tsx"])
    );
    let batch = w.call(
        "commit_changes",
        json!({"message":"Shadow","files":{
            "modules/note.tsx":"export const note = 'top'"
        }}),
    )?;
    assert_eq!(batch["revisions"].as_array().map(Vec::len), Some(1));
    assert_eq!(batch["revisions"][0]["frame"], 1);
    assert_eq!(
        w.call("get_dependencies", path)?["imports"],
        json!(["modules/note.tsx"])
    );
    let unrelated = w.call(
        "commit_changes",
        json!({"message":"Old","files":{
            "modules/note/index.tsx":"export const note = 'unused'"
        }}),
    )?;
    assert_eq!(unrelated["revisions"], json!([]));
    assert_eq!(w.frame(0)?["iteration"], 1);
    assert_eq!(w.frame(1)?["iteration"], 3);
    Ok(())
}

#[test]
fn activity_and_breakpoints_follow_the_live_project() -> Result<(), String> {
    let w = Workspace::new()?;
    w.call("follow_agent", json!({"enabled":true}))?;
    w.call("set_canvas_ui", json!({"enabled":false}))?;
    w.call("set_working_frame", json!({"frame":0}))?;
    assert_eq!(
        w.call("get_activity", json!({}))?,
        json!({"playing":null,"working":0,"latest":1,"follow":true,"canvas_ui":false})
    );
    assert!(w.call("set_working_frame", json!({"frame":99})).is_err());
    assert_eq!(w.call("jump_to_latest", json!({}))?["frame"], 1);
    w.call("set_working_frame", json!({"frame":null}))?;
    assert!(w.call("get_activity", json!({}))?["working"].is_null());
    w.call(
        "set_breakpoints",
        json!({"frame":0,"breakpoints":[140,100]}),
    )?;
    w.call("select_breakpoint", json!({"frame":0,"width":140}))?;
    assert_eq!(w.frame(1)?["x"], 180.0);
    assert!(w.call("set_playing_frame", json!({"frame":1})).is_err());
    {
        let mut lib = w.lib.borrow_mut();
        lib.register("Alma");
        lib.apply_tab(hoop_core::tabs::Command::New(Some(ProjectId(1))))?;
    }
    w.call("set_playing_frame", json!({"frame":1}))?;
    assert_eq!(w.call("get_activity", json!({}))?["playing"], 1);
    w.call("delete_frame", json!({"frame":1}))?;
    assert!(w.call("get_activity", json!({}))?["playing"].is_null());
    assert_eq!(w.call("get_activity", json!({}))?["latest"], 0);
    assert!(
        w.call("get_module", json!({"path":"frames/1.tsx"}))
            .is_err()
    );
    Ok(())
}

#[test]
fn assets_and_reexports_are_part_of_the_graph() -> Result<(), String> {
    let w = Workspace::new()?;
    let dot = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    w.call("commit_changes", json!({"message":"Icon","files":{
        "assets/dot.png":dot,
        "modules/icon.tsx":"import {asset} from '@hoop/sdk'; import dot from '@/assets/dot.png'; export const icon = asset(dot)",
        "modules/index.tsx":"export {icon} from './icon'",
        "frames/1.tsx":"import {icon} from '@/modules/index'; export default () => <img src={icon} />"
    }}))?;
    let assets = w.call("list_assets", json!({}))?;
    assert_eq!(assets["items"][0]["path"], "assets/dot.png");
    assert_eq!(
        assets["items"][0]["usages"],
        json!(["modules/icon.tsx", "modules/index.tsx", "frames/1.tsx"])
    );
    assert_eq!(
        w.call("get_module", json!({"path":"assets/dot.png"}))?["content"],
        dot
    );
    Ok(())
}

#[test]
fn recovery_exposes_unsaved_discovery_without_a_write_channel() -> Result<(), String> {
    let w = Workspace::new()?;
    w.lib.borrow_mut().projects[0]
        .files
        .insert("legacy/0.txt".into(), "Archived".into());
    let generation = w.lib.borrow().projects[0].generation;
    let recover = |name: &str, mut args: Value| {
        args["project"] = json!(1);
        super::super::call(
            json!({"name":name,"arguments":args}),
            &|request| {
                request
                    .recover(&w.lib.borrow())
                    .finish(|_| Err("Unexpected navigation"));
            },
            &w.renderer,
        )
    };
    for name in [
        "get_project_context",
        "list_modules",
        "list_components",
        "list_instances",
        "list_tokens",
        "list_assets",
        "get_module",
        "get_component",
        "get_dependencies",
        "get_usages",
    ] {
        let args = if matches!(
            name,
            "get_module" | "get_component" | "get_dependencies" | "get_usages"
        ) {
            json!({"path":"components/Button.tsx"})
        } else {
            json!({})
        };
        let response = recover(name, args.clone())?;
        let mut expected = w.call(name, args)?;
        assert!(expected.get("saving_failed").is_none());
        expected["saving_failed"] = json!(true);
        assert_eq!(response["structuredContent"], expected);
        assert_eq!(response["content"][0]["text"], expected.to_string());
    }
    let ctx = recover("get_project_context", json!({}))?;
    assert_eq!(
        ctx["structuredContent"]["archives"],
        json!(["legacy/0.txt"])
    );
    let archive = recover("get_module", json!({"path":"legacy/0.txt"}))?;
    assert_eq!(archive["structuredContent"]["content"], "Archived");
    assert_eq!(archive["structuredContent"]["saving_failed"], true);
    assert!(recover("get_component", json!({"path":"legacy/0.txt"})).is_err());

    for (name, args) in [
        (
            "commit_frames",
            json!({"message":"Old","edits":[{"frame":0,"name":"Changed"}]}),
        ),
        (
            "commit_changes",
            json!({"message":"Edit","files":{"DESIGN.md":"Changed"}}),
        ),
        (
            "preview_changes",
            json!({"message":"Edit","files":{"DESIGN.md":"Changed"}}),
        ),
        (
            "edit_instance",
            json!({"frame":0,"action":"detach","instance":"order"}),
        ),
        ("restore_version", json!({"frame":0,"iteration":1})),
        ("set_canvas_ui", json!({"enabled":false})),
        ("jump_to_latest", json!({})),
    ] {
        assert!(
            recover(name, args).is_err_and(|e| e.starts_with("Saving stopped")),
            "{name}"
        );
    }
    assert!(
        recover(
            "get_module",
            json!({"path":"DESIGN.md","files":{"DESIGN.md":"Changed"}})
        )
        .is_err()
    );
    // The old single-phase path must not bypass workspace validation.
    let legacy = json!({"name":"commit_frames","arguments":{"project":1,
        "message":"Bypass","edits":[{"frame":0,"name":"Changed"}]}});
    assert_eq!(
        catalog::resolve(&legacy)?,
        catalog::Route::Prepare(Preparation::CommitFrames)
    );
    assert_eq!(w.lib.borrow().projects[0].generation, generation);
    assert_eq!(w.frame(0)?["name"], "Checkout");
    Ok(())
}

#[test]
fn saving_failure_between_snapshot_and_publish_cannot_commit() -> Result<(), String> {
    let w = Workspace::new()?;
    let result = super::super::call(
        json!({"name":"commit_changes","arguments":{
            "project":1,"message":"Discard","files":{"DESIGN.md":"Discard"}
        }}),
        &|request| {
            if matches!(request.phase, Phase::Read(_)) {
                request
                    .apply(
                        &mut w.lib.borrow_mut(),
                        |_| unreachable!(),
                        |_| unreachable!(),
                    )
                    .finish(|_| Ok(()));
            } else {
                request
                    .recover(&w.lib.borrow())
                    .finish(|_| Err("Unexpected navigation"));
            }
        },
        &w.renderer,
    );
    assert!(result.is_err_and(|e| e.starts_with("Saving stopped")));
    assert_eq!(
        w.lib.borrow().projects[0].files["DESIGN.md"].as_ref(),
        "Use the shared palette."
    );
    Ok(())
}

#[test]
fn a_comment_draft_prevents_hiding_the_canvas_ui() -> Result<(), String> {
    let w = Workspace::new()?;
    w.lib.borrow_mut().tabs.draft = true;
    assert!(
        w.call("set_canvas_ui", json!({"enabled":false}))
            .is_err_and(|e| e.contains("draft"))
    );
    assert_eq!(w.call("get_activity", json!({}))?["canvas_ui"], true);
    w.call("set_canvas_ui", json!({"enabled":true}))?;
    assert!(w.lib.borrow().tabs.draft);
    w.lib.borrow_mut().tabs.draft = false;
    w.call("set_canvas_ui", json!({"enabled":false}))?;
    assert_eq!(w.call("get_activity", json!({}))?["canvas_ui"], false);
    Ok(())
}

#[test]
fn detach_rejects_conflicting_frozen_modules_and_assets() -> Result<(), String> {
    let w = Workspace::new()?;
    let args = json!({"project":1,"frame":0,"instance":"order","action":"detach"});
    let generated = edit_instance(&args, &w.lib.borrow().projects[0], &w.renderer)?;
    let frozen = generated
        .as_object()
        .ok_or("Missing files")?
        .keys()
        .find(|p| p.starts_with("modules/frozen/"))
        .ok_or("Missing frozen module")?;
    w.lib.borrow_mut().projects[0]
        .files
        .insert(frozen.clone(), "export const custom = 1".into());
    let saves = w.saves.get();
    assert!(
        check_detach(&generated, &w.lib.borrow().projects[0].files)
            .is_err_and(|e| e.contains(frozen))
    );
    // A worker generating a fresh name on every call can avoid the collision.
    match w.call("edit_instance", args) {
        Ok(result) => {
            let paths = result["changed_files"].as_array().ok_or("Missing files")?;
            assert!(!paths.is_empty() && paths.iter().all(|p| p.as_str() != Some(frozen.as_str())));
        }
        Err(error) => {
            assert!(error.contains(frozen));
            assert_eq!(w.saves.get(), saves);
            assert_eq!(w.frame(0)?["content"], APP);
        }
    }
    assert_eq!(
        w.lib.borrow().projects[0].files[frozen].as_ref(),
        "export const custom = 1"
    );
    let asset = "assets/frozen/copy/assets/dot.png";
    let existing = Files::from([(asset.into(), "original".into())]);
    assert!(check_detach(&json!({(asset):"different"}), &existing).is_err());
    check_detach(&json!({(asset):"original"}), &existing)?;
    Ok(())
}

#[test]
fn mutation_limits_reject_growth_but_allow_cleanup_and_archives() -> Result<(), String> {
    let w = Workspace::new()?;
    let saves = w.saves.get();
    let large = format!("data:image/png;base64,{}", "A".repeat(MAX_ASSET_BYTES));
    let asset = json!({"message":"Large","files":{"assets/large.png":large}});
    for tool in ["preview_changes", "commit_changes"] {
        assert!(
            w.call(tool, asset.clone())
                .is_err_and(|e| e.contains("1 MiB") && e.contains("assets/large.png"))
        );
    }
    {
        let mut lib = w.lib.borrow_mut();
        let files = &mut lib.projects[0].files;
        let data: std::sync::Arc<str> = large.into();
        for n in 0..8 {
            files.insert(format!("assets/{n}.png"), data.clone());
        }
    }
    assert!(
        w.call(
            "commit_changes",
            json!({"message":"More","files":{"assets/extra.png":"data:image/png;base64,AAAA"}})
        )
        .is_err_and(|e| e.contains("8 MiB"))
    );
    {
        let mut lib = w.lib.borrow_mut();
        let files = &mut lib.projects[0].files;
        files.retain(|p, _| !p.starts_with("assets/"));
        files.insert("DESIGN.md".into(), "X".repeat(MAX_PROJECT_BYTES).into());
    }
    assert!(
        w.call(
            "commit_frames",
            json!({"message":"More","edits":[{"x":0,"y":0,"width":20,"height":20}]})
        )
        .is_err_and(|e| e.contains("16 MiB"))
    );
    assert!(
        w.call("duplicate_version", json!({"frame":0,"iteration":1}))
            .is_err_and(|e| e.contains("16 MiB"))
    );
    assert_eq!(w.saves.get(), saves);
    assert_eq!(
        w.lib.borrow().projects[0].files["DESIGN.md"].len(),
        MAX_PROJECT_BYTES
    );
    w.call(
        "commit_changes",
        json!({"message":"Shrink","files":{"DESIGN.md":"Smaller"}}),
    )?;
    {
        let mut lib = w.lib.borrow_mut();
        let files = &mut lib.projects[0].files;
        for n in files.len()..MAX_PROJECT_FILES {
            files.insert(format!("modules/{n}.tsx"), EMPTY.into());
        }
    }
    assert!(
        w.call(
            "commit_changes",
            json!({"message":"More","files":{"modules/extra.tsx":EMPTY}})
        )
        .is_err_and(|e| e.contains("1024"))
    );
    assert_eq!(w.saves.get(), saves + 1);
    Ok(())
}
