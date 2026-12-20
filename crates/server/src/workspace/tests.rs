mod components;
mod limits;
mod recovery;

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
        crate::call(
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
