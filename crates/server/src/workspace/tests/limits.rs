use super::*;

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
