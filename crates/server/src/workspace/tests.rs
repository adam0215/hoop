use super::*;
use hoop_core::library::Details;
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
