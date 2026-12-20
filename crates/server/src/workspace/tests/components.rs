use super::*;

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
