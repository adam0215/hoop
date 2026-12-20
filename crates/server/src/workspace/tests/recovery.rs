use super::*;

#[test]
fn recovery_exposes_unsaved_discovery_without_a_write_channel() -> Result<(), String> {
    let w = Workspace::new()?;
    w.lib.borrow_mut().projects[0]
        .files
        .insert("legacy/0.txt".into(), "Archived".into());
    let generation = w.lib.borrow().projects[0].generation;
    let recover = |name: &str, mut args: Value| {
        args["project"] = json!(1);
        crate::call(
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
    let result = crate::call(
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
